use super::{Limits, Package, Relation, invalid, path, xml};
use quick_xml::{Reader, events::Event};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read, Seek, Write},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

enum Body {
    Bytes(Vec<u8>),
    Spool(File),
}
impl Body {
    fn copy(&mut self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Bytes(b) => out.write_all(b),
            Self::Spool(f) => {
                f.rewind()?;
                io::copy(f, out)?;
                Ok(())
            }
        }
    }
}
/// A set of explicit new or changed parts. Large generated worksheets can be written
/// directly into a bounded temporary file using stream().
#[derive(Default)]
pub struct Parts {
    bodies: BTreeMap<String, Body>,
    removed: BTreeSet<String>,
    types: BTreeMap<String, String>,
    defaults: BTreeMap<String, String>,
    relations: BTreeMap<String, Vec<Relation>>,
    limits: Limits,
    staged_bytes: u64,
    memory_bytes: usize,
}
impl Parts {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_limits(limits: Limits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }
    pub fn contains(&self, name: &str) -> bool {
        self.bodies.contains_key(name)
    }
    /// Remove an existing part. The same transaction must fix its relationship
    /// and content-type records. Publication validates the resulting graph.
    pub fn remove(&mut self, name: &str) -> io::Result<()> {
        path::part_name(name)?;
        if self.contains(name) || !self.removed.insert(name.to_owned()) {
            return Err(invalid("duplicate change to an OPC part"));
        }
        Ok(())
    }
    pub fn put(&mut self, name: &str, bytes: Vec<u8>) -> io::Result<()> {
        let size = bytes.len();
        if size as u64 > self.limits.max_part_bytes {
            return Err(invalid("generated part exceeds budget"));
        }
        if size > 1024 * 1024 || self.memory_bytes.saturating_add(size) > 8 * 1024 * 1024 {
            return self.stream(name, |w| w.write_all(&bytes));
        }
        self.add(name, Body::Bytes(bytes), size as u64)?;
        self.memory_bytes += size;
        Ok(())
    }
    pub fn stream(
        &mut self,
        name: &str,
        write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        path::part_name(name)?;
        let mut f = tempfile::tempfile()?;
        let available = self.limits.max_part_bytes.min(
            self.limits
                .max_expanded_bytes
                .saturating_sub(self.staged_bytes),
        );
        write(&mut Limited {
            out: &mut f,
            remaining: available,
        })?;
        let length = f.stream_position()?;
        self.add(name, Body::Spool(f), length)
    }
    fn add(&mut self, name: &str, body: Body, size: u64) -> io::Result<()> {
        path::part_name(name)?;
        if self.bodies.contains_key(name)
            || self.removed.contains(name)
            || self.bodies.len() >= self.limits.max_parts
        {
            return Err(invalid(format!(
                "duplicate part or part count exceeded: {name}"
            )));
        }
        if size
            > self
                .limits
                .max_expanded_bytes
                .saturating_sub(self.staged_bytes)
        {
            return Err(invalid("generated package exceeds expanded byte budget"));
        }
        self.staged_bytes += size;
        self.bodies.insert(name.to_string(), body);
        Ok(())
    }
    pub fn default_content_type(&mut self, extension: &str, mime: &str) -> io::Result<()> {
        let ext = extension.to_ascii_lowercase();
        if ext.is_empty()
            || ext.contains(['.', '/', '\\', '#', '?'])
            || !mime.contains('/')
            || self.defaults.get(&ext).is_some_and(|old| old != mime)
        {
            return Err(invalid("invalid or conflicting default content type"));
        }
        self.defaults.insert(ext, mime.to_owned());
        Ok(())
    }
    pub fn content_type(&mut self, name: &str, mime: &str) -> io::Result<()> {
        path::part_name(name)?;
        if !mime.contains('/') || self.types.get(name).is_some_and(|t| t != mime) {
            return Err(invalid("conflicting content type"));
        }
        self.types.insert(name.into(), mime.into());
        Ok(())
    }
    pub fn rel(&mut self, source: &str, id: &str, kind: &str, target: &str) -> io::Result<()> {
        self.add_rel(source, id, kind, target, false)
    }
    pub fn external_rel(
        &mut self,
        source: &str,
        id: &str,
        kind: &str,
        target: &str,
    ) -> io::Result<()> {
        self.add_rel(source, id, kind, target, true)
    }
    fn add_rel(
        &mut self,
        src: &str,
        id: &str,
        kind: &str,
        target: &str,
        external: bool,
    ) -> io::Result<()> {
        if !src.is_empty() {
            path::part_name(src)?
        }
        let (target, fragment) = if external {
            (target, None)
        } else if let Some((part, f)) = target.split_once('#') {
            (if part.is_empty() { src } else { part }, Some(f.to_owned()))
        } else {
            (target, None)
        };
        if !external {
            path::part_name(target)?
        }
        if id.is_empty() || kind.is_empty() || target.is_empty() {
            return Err(invalid("empty OPC relation"));
        }
        let set = self.relations.entry(src.into()).or_default();
        if set.iter().any(|r| r.id == id) {
            return Err(invalid("duplicate relationship id"));
        }
        set.push(Relation {
            id: id.into(),
            kind: kind.into(),
            target: target.into(),
            fragment,
            external,
        });
        Ok(())
    }
    fn metadata<R: Read + Seek>(&mut self, mut base: Option<&mut Package<R>>) -> io::Result<()> {
        const REL_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";
        let explicit_manifest = self.contains("[Content_Types].xml");
        if !explicit_manifest
            && (base.is_none()
                || self.relations.keys().any(|src| {
                    base.as_deref()
                        .is_some_and(|p| p.content_type(&path::rel_name(src)).is_none())
                }))
        {
            self.default_content_type("rels", REL_TYPE)?;
        }
        let types = std::mem::take(&mut self.types);
        let defaults = std::mem::take(&mut self.defaults);
        if !types.is_empty() || !defaults.is_empty() {
            let mut items = String::new();
            for (ext, mime) in defaults {
                if let Some(existing) = base.as_deref().and_then(|p| p.types.defaults.get(&ext)) {
                    if *existing == mime {
                        continue;
                    }
                    return Err(invalid(
                        "replace content type manifest explicitly to change a default",
                    ));
                }
                let namespace = if base.is_some() {
                    format!(" xmlns=\"{}\"", xml::CT)
                } else {
                    String::new()
                };
                items.push_str(&format!(
                    "<Default{namespace} Extension=\"{}\" ContentType=\"{}\"/>",
                    xml::escape(&ext),
                    xml::escape(&mime)
                ));
            }
            for (name, mime) in types {
                if let Some(pkg) = base.as_deref()
                    && let Some(prior) = pkg.content_type(&name)
                    && prior == mime
                {
                    continue;
                }
                if base
                    .as_deref()
                    .is_some_and(|p| p.types.overrides.contains_key(&name.to_ascii_lowercase()))
                {
                    return Err(invalid(
                        "replace content type manifest explicitly to change an override",
                    ));
                }
                items.push_str(&format!(
                    "<Override xmlns=\"{}\" PartName=\"/{}\" ContentType=\"{}\"/>",
                    xml::CT,
                    xml::escape(&name),
                    xml::escape(&mime)
                ));
            }
            if !items.is_empty() {
                let name = "[Content_Types].xml";
                let src = if let Some(p) = base.as_deref_mut() {
                    Some(p.bytes(name)?)
                } else {
                    None
                };
                self.put(name, append(src, "Types", xml::CT, &items)?)?;
            }
        }
        for (src, relations) in std::mem::take(&mut self.relations) {
            let name = path::rel_name(&src);
            let mut items = String::new();
            for r in relations {
                if let Some(prior) = base
                    .as_deref()
                    .and_then(|p| p.relationships(&src).iter().find(|e| e.id == r.id))
                {
                    if prior == &r {
                        continue;
                    }
                    return Err(invalid(
                        "change existing relationship through an explicit part edit",
                    ));
                }
                let mut target = if r.external {
                    r.target
                } else {
                    path::relative(&src, &r.target)
                };
                if let Some(fragment) = r.fragment {
                    target.push('#');
                    target.push_str(&fragment);
                }
                items.push_str(&format!(
                    "<Relationship xmlns=\"{}\" Id=\"{}\" Type=\"{}\" Target=\"{}\"{}/>",
                    xml::REL,
                    xml::escape(&r.id),
                    xml::escape(&r.kind),
                    xml::escape(&target),
                    if r.external {
                        " TargetMode=\"External\""
                    } else {
                        ""
                    }
                ));
            }
            if !items.is_empty() {
                let original = match base.as_deref_mut() {
                    Some(p) if p.parts.contains_key(&name.to_ascii_lowercase()) => {
                        Some(p.bytes(&name)?)
                    }
                    _ => None,
                };
                self.put(&name, append(original, "Relationships", xml::REL, &items)?)?;
            }
        }
        Ok(())
    }
    pub fn finish(mut self, out: impl Write) -> io::Result<()> {
        if !self.removed.is_empty() {
            return Err(invalid("part removal needs an original package"));
        }
        self.metadata::<io::Cursor<Vec<u8>>>(None)?;
        self.publish::<io::Cursor<Vec<u8>>>(None, out)
    }
    pub(super) fn rewrite<R: Read + Seek>(
        mut self,
        base: &mut Package<R>,
        out: impl Write,
    ) -> io::Result<()> {
        if self.bodies.is_empty()
            && self.types.is_empty()
            && self.defaults.is_empty()
            && self.relations.is_empty()
            && self.removed.is_empty()
        {
            return base.copy_original(out);
        }
        if base.is_signed() {
            return Err(invalid("digitally signed package is read-only"));
        }
        self.limits = base.limits;
        if self
            .removed
            .iter()
            .any(|name| base.parts.get(&name.to_ascii_lowercase()) != Some(name))
        {
            return Err(invalid("cannot remove missing OPC part"));
        }
        self.metadata(Some(base))?;
        self.publish(Some(base), out)
    }
    fn publish<R: Read + Seek>(
        self,
        base: Option<&mut Package<R>>,
        out: impl Write,
    ) -> io::Result<()> {
        let mut spool = tempfile::tempfile()?;
        let mut zip = ZipWriter::new(&mut spool);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        if let Some(base) = base {
            let names: Vec<_> = base.names().map(str::to_owned).collect();
            for name in names {
                if self.bodies.contains_key(&name) || self.removed.contains(&name) {
                    continue;
                }
                zip.start_file(name.as_str(), options).map_err(invalid)?;
                io::copy(&mut base.part(&name)?, &mut zip)?;
            }
        }
        for (name, mut body) in self.bodies {
            zip.start_file(name, options).map_err(invalid)?;
            body.copy(&mut zip)?;
        }
        zip.finish().map_err(invalid)?;
        // A dangling relationship or invalid generated XML never reaches the caller's output.
        Package::open(spool, self.limits)?.copy_original(out)
    }
}
struct Limited<'a> {
    out: &'a mut File,
    remaining: u64,
}
impl Write for Limited<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.len() as u64 > self.remaining {
            return Err(invalid("generated part exceeds budget"));
        }
        let n = self.out.write(b)?;
        self.remaining -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
fn append(
    original: Option<Vec<u8>>,
    root: &str,
    namespace: &str,
    items: &str,
) -> io::Result<Vec<u8>> {
    let Some(mut bytes) = original else {
        return Ok(format!("<{root} xmlns=\"{namespace}\">{items}</{root}>").into_bytes());
    };
    let wide = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[b'<', 0]) {
        Some(true)
    } else if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0, b'<']) {
        Some(false)
    } else {
        None
    };
    if let Some(little) = wide {
        let bom = bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]);
        let raw = &bytes[if bom { 2 } else { 0 }..];
        if raw.len() % 2 != 0 {
            return Err(invalid("truncated UTF-16 metadata"));
        }
        let units = raw.chunks_exact(2).map(|p| {
            if little {
                u16::from_le_bytes([p[0], p[1]])
            } else {
                u16::from_be_bytes([p[0], p[1]])
            }
        });
        let text = char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(invalid)?;
        let edited = append(Some(text.into_bytes()), root, namespace, items)?;
        bytes.truncate(if bom { 2 } else { 0 });
        for unit in std::str::from_utf8(&edited)
            .map_err(invalid)?
            .encode_utf16()
        {
            let pair = if little {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            };
            bytes.extend_from_slice(&pair);
        }
        return Ok(bytes);
    }
    let mut r = Reader::from_reader(bytes.as_slice());
    let mut depth = 0;
    loop {
        let start = r.buffer_position() as usize;
        match r.read_event().map_err(invalid)? {
            Event::Start(_) => depth += 1,
            Event::Empty(e) if depth == 0 => {
                let end = r.buffer_position() as usize;
                let tag = e.name().as_ref().to_owned();
                bytes.splice(end - 2..end, format!(">{items}</{tag}>").bytes());
                return Ok(bytes);
            }
            Event::End(_) if depth == 1 => {
                bytes.splice(start..start, items.bytes());
                return Ok(bytes);
            }
            Event::End(_) => depth -= 1,
            Event::Eof => return Err(invalid("missing metadata root")),
            _ => (),
        }
    }
}
