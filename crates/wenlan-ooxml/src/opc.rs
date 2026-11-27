//! Streaming OPC reader and preservation writer. Each opened source is snapshotted to a
//! private temporary file, so verification and subsequent writes see the same bytes.
mod directory;
mod parts;
mod path;
mod xml;
pub use parts::Parts;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::File,
    io::{self, BufReader, Read, Seek, Write},
    marker::PhantomData,
};
use zip::ZipArchive;
pub(crate) fn invalid(error: impl fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_archive_bytes: u64,
    pub max_directory_bytes: u64,
    pub max_part_bytes: u64,
    pub max_expanded_bytes: u64,
    pub max_parts: usize,
    pub max_expansion_ratio: u64,
    pub max_xml_depth: usize,
    pub max_xml_references: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 2 << 30,
            max_directory_bytes: 16 << 20,
            max_part_bytes: 256 << 20,
            max_expanded_bytes: 2 << 30,
            max_parts: 32768,
            max_expansion_ratio: 2048,
            max_xml_depth: 128,
            max_xml_references: 65536,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Relation {
    pub id: String,
    pub kind: String,
    pub target: String,
    /// Fragment of an internal target. External targets retain their complete URI in target.
    pub fragment: Option<String>,
    pub external: bool,
}
pub type Relationships = Vec<Relation>;
pub struct Package<R> {
    source: File,
    archive: ZipArchive<File>,
    hash: [u8; 32],
    limits: Limits,
    parts: BTreeMap<String, String>,
    types: xml::Types,
    graph: BTreeMap<String, Relationships>,
    signed: bool,
    reader: PhantomData<fn() -> R>,
}
impl<R: Read + Seek> Package<R> {
    pub fn open(mut input: R, limits: Limits) -> io::Result<Self> {
        let length = input.seek(std::io::SeekFrom::End(0))?;
        if length > limits.max_archive_bytes {
            return Err(invalid("archive exceeds input budget"));
        }
        input.rewind()?;
        let mut source = tempfile::tempfile()?;
        let mut hash = Sha256::new();
        let mut buf = [0; 32768];
        let mut copied = 0u64;
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            copied += n as u64;
            if copied > length {
                return Err(invalid("source length changed during snapshot"));
            }
            source.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
        }
        if copied != length {
            return Err(invalid("source truncated during snapshot"));
        }
        let count = directory::preflight(&mut source, length, limits)?;
        let mut archive = ZipArchive::new(source.try_clone()?).map_err(invalid)?;
        if archive.len() != count {
            return Err(invalid("duplicate ZIP directory member"));
        }
        let mut parts = BTreeMap::new();
        let mut total = 0u64;
        let directory_start = archive.central_directory_start();
        let mut extents = Vec::with_capacity(count);
        for i in 0..archive.len() {
            let f = archive.by_index(i).map_err(invalid)?;
            let end = f
                .data_start()
                .checked_add(f.compressed_size())
                .filter(|end| *end <= directory_start)
                .ok_or_else(|| invalid("ZIP member extends into the central directory"))?;
            extents.push((f.header_start(), end));
            if f.is_dir() {
                path::part_name(f.name().trim_end_matches('/'))?;
                if f.size() != 0 {
                    return Err(invalid("directory entry contains data"));
                }
                continue;
            }
            path::part_name(f.name())?;
            if f.encrypted() || f.unix_mode().is_some_and(|v| v & 0o170000 == 0o120000) {
                return Err(invalid("encrypted or linked OPC part"));
            }
            let size = f.size();
            total = total
                .checked_add(size)
                .ok_or_else(|| invalid("ZIP size overflow"))?;
            if size > limits.max_part_bytes
                || total > limits.max_expanded_bytes
                || size
                    > f.compressed_size()
                        .max(1)
                        .saturating_mul(limits.max_expansion_ratio)
            {
                return Err(invalid("expanded part exceeds budget"));
            }
            if parts
                .insert(f.name().to_ascii_lowercase(), f.name().to_string())
                .is_some()
            {
                return Err(invalid("duplicate case-insensitive part name"));
            }
        }
        extents.sort_unstable();
        if extents.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(invalid("overlapping OPC members"));
        }
        let mut package = Self {
            hash: hash.finalize().into(),
            source,
            archive,
            limits,
            parts,
            types: xml::Types::default(),
            graph: BTreeMap::new(),
            signed: false,
            reader: PhantomData,
        };
        package.validate()?;
        Ok(package)
    }
    fn validate(&mut self) -> io::Result<()> {
        let limits = self.limits;
        let ct = "[Content_Types].xml";
        let ct_scan = xml::scan(
            BufReader::new(self.part(ct)?),
            ct,
            limits.max_xml_depth,
            limits.max_xml_references,
        )?;
        self.types = ct_scan.types;
        for name in self.types.overrides.keys() {
            if !self.parts.contains_key(name) {
                return Err(invalid(format!(
                    "content type references absent part: {name}"
                )));
            }
        }
        let mut references = BTreeMap::new();
        let names: Vec<_> = self.names().map(str::to_owned).collect();
        if !self.parts.contains_key("_rels/.rels") {
            return Err(invalid("missing package relationships"));
        }
        for name in &names {
            if name == ct {
                continue;
            }
            let mime = self
                .content_type(name)
                .ok_or_else(|| invalid(format!("missing content type: {name}")))?;
            let rel_source = path::rel_source(name);
            if rel_source.is_some()
                && mime != "application/vnd.openxmlformats-package.relationships+xml"
            {
                return Err(invalid("incorrect relationship part content type"));
            }
            let is_xml = mime.ends_with("+xml")
                || mime.ends_with("/xml")
                || name.to_ascii_lowercase().ends_with(".xml")
                || rel_source.is_some();
            let signed = name.to_ascii_lowercase().starts_with("_xmlsignatures/")
                || mime.contains("digital-signature");
            self.signed |= signed;
            if is_xml {
                let scan = xml::scan(
                    BufReader::new(self.part(name)?),
                    name,
                    limits.max_xml_depth,
                    limits.max_xml_references,
                )
                .map_err(|e| invalid(format!("{name}: {e}")))?;
                if !scan.references.is_empty() {
                    references.insert(name.clone(), scan.references);
                }
                if let Some(src) = rel_source {
                    if !src.is_empty()
                        && (!self.parts.contains_key(&src.to_ascii_lowercase())
                            || path::rel_source(&src).is_some())
                    {
                        return Err(invalid(
                            "relationship source is absent or itself a relationship",
                        ));
                    }
                    let mut rels = scan.relations;
                    for r in &mut rels {
                        self.signed |= r.kind.contains("/digital-signature/");
                        if !r.external {
                            r.target = self
                                .parts
                                .get(&r.target.to_ascii_lowercase())
                                .cloned()
                                .ok_or_else(|| {
                                    invalid(format!(
                                        "dangling relationship: {name} {} -> {}",
                                        r.id, r.target
                                    ))
                                })?;
                            if r.target == ct || path::rel_source(&r.target).is_some() {
                                return Err(invalid("illegal OPC relationship target"));
                            }
                        }
                    }
                    self.graph.insert(src.to_ascii_lowercase(), rels);
                }
            } else {
                io::copy(&mut self.part(name)?, &mut io::sink())?;
            }
        }
        for (src, refs) in references {
            let ids: BTreeSet<_> = self
                .relationships(&src)
                .iter()
                .map(|r| r.id.as_str())
                .collect();
            if let Some(missing) = refs.iter().find(|id| !ids.contains(id.as_str())) {
                return Err(invalid(format!("missing XML relationship {src}#{missing}")));
            }
        }
        Ok(())
    }
    pub fn digest(&self) -> [u8; 32] {
        self.hash
    }
    pub fn limits(&self) -> Limits {
        self.limits
    }
    pub fn is_signed(&self) -> bool {
        self.signed
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.values().map(String::as_str)
    }
    pub fn content_type(&self, name: &str) -> Option<&str> {
        self.types.mime(name)
    }
    pub fn default_content_types(&self) -> impl Iterator<Item = (&str, &str)> {
        self.types
            .defaults
            .iter()
            .map(|(ext, mime)| (ext.as_str(), mime.as_str()))
    }
    pub fn content_type_overrides(&self) -> impl Iterator<Item = (&str, &str)> {
        self.types
            .overrides
            .iter()
            .map(|(name, mime)| (self.parts[name].as_str(), mime.as_str()))
    }
    pub fn relationships(&self, source: &str) -> &[Relation] {
        self.graph
            .get(&source.to_ascii_lowercase())
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn part(&mut self, name: &str) -> io::Result<impl Read + '_> {
        let actual = self.parts.get(&name.to_ascii_lowercase()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("absent OPC part {name}"))
        })?;
        let f = self.archive.by_name(actual).map_err(invalid)?;
        Ok(CheckedRead {
            remaining: f.size(),
            inner: f,
        })
    }
    /// Decode an XML part as UTF-8 for semantic reading. Raw byte patches use part().
    pub fn xml_part(&mut self, name: &str) -> io::Result<impl std::io::BufRead + '_> {
        Ok(quick_xml::encoding::DecodingReader::new(BufReader::new(
            self.part(name)?,
        )))
    }
    pub fn bytes(&mut self, name: &str) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        self.part(name)?.read_to_end(&mut out)?;
        Ok(out)
    }
    pub fn copy_original(&mut self, mut out: impl Write) -> io::Result<()> {
        self.source.rewind()?;
        io::copy(&mut self.source, &mut out)?;
        Ok(())
    }
    pub fn rewrite(&mut self, edits: Parts, out: impl Write) -> io::Result<()> {
        edits.rewrite(self, out)
    }
}
struct CheckedRead<T> {
    inner: T,
    remaining: u64,
}
impl<T: Read> Read for CheckedRead<T> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            if self.inner.read(&mut [0])? != 0 {
                return Err(invalid("expanded data exceeds declared length"));
            }
            return Ok(0);
        }
        let cap = self.remaining.min(out.len() as u64) as usize;
        let n = self.inner.read(&mut out[..cap])?;
        if n == 0 {
            return Err(invalid("part shorter than declared length"));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}
/// Verify the set of unchanged part names and compare their actual decompressed bytes.
pub fn verify_unchanged<R: Read + Seek, S: Read + Seek>(
    old: &mut Package<R>,
    new: &mut Package<S>,
    touched: &BTreeSet<String>,
) -> io::Result<()> {
    let names: BTreeSet<_> = old
        .names()
        .chain(new.names())
        .filter(|n| !touched.contains(*n))
        .map(str::to_owned)
        .collect();
    let mut left = [0; 16384];
    let mut right = [0; 16384];
    for name in names {
        let mut a = old.part(&name)?;
        let mut b = new.part(&name)?;
        loop {
            let n = a.read(&mut left)?;
            if n == 0 {
                if b.read(&mut right[..1])? != 0 {
                    return Err(invalid(format!("extra data in {name}")));
                }
                break;
            }
            b.read_exact(&mut right[..n])?;
            if left[..n] != right[..n] {
                return Err(invalid(format!("preserved part differs: {name}")));
            }
        }
    }
    Ok(())
}
