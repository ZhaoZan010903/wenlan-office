//! Plan and apply lexical span edits in the same BOM-less UTF-8 coordinate space.
use super::{invalid, wire};
use quick_xml::{NsReader, XmlVersion, events::Event, name::ResolveResult};
use std::{
    collections::BTreeMap,
    io::{self, BufReader, Read},
    ops::Range,
};

pub(super) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";
pub(crate) fn relation_kind(s: &str, local: &str) -> bool {
    s.strip_prefix("http://schemas.openxmlformats.org/officeDocument/2006/relationships/")
        .or_else(|| s.strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships/"))
        == Some(local)
}
pub(super) struct Node {
    pub raw: String,
    pub start: usize,
    pub opened: usize,
    pub end_start: usize,
    pub end: usize,
    pub name: String,
    pub local: String,
    pub main: bool,
    pub empty: bool,
    pub attrs: BTreeMap<String, String>,
    pub rid: Option<String>,
}
impl Node {
    pub fn is(&self, s: &str) -> bool {
        self.main && self.local == s
    }
    pub fn attr(&self, s: &str) -> Option<&str> {
        self.attrs.get(s).map(String::as_str)
    }
    pub fn qualify(&self, s: &str) -> String {
        self.name
            .rsplit_once(':')
            .map_or_else(|| s.to_owned(), |(p, _)| format!("{p}:{s}"))
    }
}
pub(super) fn visit(
    bytes: impl Read,
    mut f: impl FnMut(bool, &[Node]) -> io::Result<()>,
) -> io::Result<()> {
    let (_, decoded) = wire::decoded(bytes)?;
    let mut r = NsReader::from_reader(BufReader::new(decoded));
    let mut stack = Vec::<Node>::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let start = r.buffer_position() as usize;
        let e = r.read_event_into(&mut buf).map_err(io::Error::other)?;
        let end = r.buffer_position() as usize;
        let empty = matches!(e, Event::Empty(_));
        match e {
            Event::Start(tag) | Event::Empty(tag) => {
                if stack.len() >= 256 {
                    return Err(invalid("XML nesting limit"));
                }
                let (resolved, local) = r.resolver().resolve_element(tag.name());
                let mut attrs = BTreeMap::new();
                let mut rid = None;
                for a in tag.attributes() {
                    let a = a.map_err(io::Error::other)?;
                    let value = a
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_err(io::Error::other)?
                        .into_owned();
                    let (ar, al) = r.resolver().resolve_attribute(a.key);
                    if let ResolveResult::Bound(n) = ar
                        && al.as_ref() == "id"
                        && (n.0
                            == "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                            || n.0 == "http://purl.oclc.org/ooxml/officeDocument/relationships")
                    {
                        if rid.replace(value.clone()).is_some() {
                            return Err(invalid("duplicate relationship id"));
                        }
                    }
                    attrs.insert(a.key.0.to_owned(), value);
                }
                stack.push(Node {
                    raw: format!("<{}{}", tag.as_ref(), if empty { "/>" } else { ">" }),
                    start,
                    opened: end,
                    end_start: end,
                    end,
                    name: tag.name().0.to_owned(),
                    local: local.as_ref().to_owned(),
                    main: matches!(resolved,ResolveResult::Bound(n) if n.0==MAIN||n.0==STRICT),
                    empty,
                    attrs,
                    rid,
                });
                f(true, &stack)?;
                if empty {
                    f(false, &stack)?;
                    stack.pop();
                }
            }
            Event::End(_) => {
                let node = stack
                    .last_mut()
                    .ok_or_else(|| invalid("unexpected closing tag"))?;
                node.end = end;
                node.end_start = start;
                f(false, &stack)?;
                stack.pop();
            }
            Event::DocType(_) => return Err(invalid("DTD forbidden in OPC")),
            Event::Eof => break,
            _ => (),
        }
    }
    if !stack.is_empty() {
        return Err(invalid("truncated spreadsheet XML"));
    }
    Ok(())
}
#[derive(Clone)]
pub(crate) struct Edit {
    pub range: Range<usize>,
    pub data: String,
}
pub(crate) fn emit(
    changes: Vec<Edit>,
    source: impl Read,
    writer: &mut dyn io::Write,
) -> io::Result<()> {
    let (wire, decoded) = wire::decoded(source)?;
    wire.encode(writer, |out| emit_utf8(changes, decoded, out))
}
fn emit_utf8(
    mut changes: Vec<Edit>,
    source: impl Read,
    writer: &mut dyn io::Write,
) -> io::Result<()> {
    changes.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let mut at = 0;
    let mut source = BufReader::new(source);
    for edit in changes {
        if edit.range.start < at || edit.range.end < edit.range.start {
            return Err(invalid("overlapping XML patches"));
        }
        let copy = (edit.range.start - at) as u64;
        let drop = edit.range.len() as u64;
        if io::copy(&mut source.by_ref().take(copy), writer)? != copy
            || io::copy(&mut source.by_ref().take(drop), &mut io::sink())? != drop
        {
            return Err(invalid("truncated XML during preservation write"));
        }
        writer.write_all(edit.data.as_bytes())?;
        at = edit.range.end;
    }
    io::copy(&mut source, writer).map(|_| ())
}
pub(super) fn insert(edits: &mut Vec<Edit>, at: usize, s: String) {
    edits.push(Edit {
        range: at..at,
        data: s,
    })
}
pub(crate) fn tag_edit(raw: &[u8], changes: &[(&str, Option<&str>)]) -> io::Result<String> {
    let src = std::str::from_utf8(raw)
        .map_err(|_| invalid("UTF-8 element required for preservation edit"))?;
    let mut out = String::new();
    let mut at = 1;
    while at < raw.len() && !raw[at].is_ascii_whitespace() && !matches!(raw[at], b'/' | b'>') {
        at += 1
    }
    out.push_str(&src[..at]);
    let mut done = vec![false; changes.len()];
    loop {
        let begin = at;
        while at < raw.len() && raw[at].is_ascii_whitespace() {
            at += 1
        }
        if at >= raw.len() {
            return Err(invalid("invalid start tag"));
        }
        if matches!(raw[at], b'/' | b'>') {
            for (i, (k, v)) in changes.iter().enumerate() {
                if !done[i]
                    && let Some(v) = v
                {
                    out.push_str(&format!(" {k}=\"{v}\""));
                }
            }
            out.push_str(&src[begin..]);
            return Ok(out);
        }
        let k = at;
        while at < raw.len() && !raw[at].is_ascii_whitespace() && raw[at] != b'=' {
            at += 1
        }
        let key = &src[k..at];
        while at < raw.len() && raw[at].is_ascii_whitespace() {
            at += 1
        }
        if raw.get(at) != Some(&b'=') {
            return Err(invalid("invalid attribute"));
        }
        at += 1;
        while at < raw.len() && raw[at].is_ascii_whitespace() {
            at += 1
        }
        let quote = *raw.get(at).ok_or_else(|| invalid("missing quote"))?;
        if !matches!(quote, b'\'' | b'"') {
            return Err(invalid("unquoted attribute"));
        }
        at += 1;
        let start = at;
        while at < raw.len() && raw[at] != quote {
            at += 1
        }
        if at >= raw.len() {
            return Err(invalid("missing closing quote"));
        }
        at += 1;
        if let Some((i, (_, v))) = changes.iter().enumerate().find(|(_, pair)| pair.0 == key) {
            done[i] = true;
            if let Some(v) = v {
                out.push_str(&src[begin..start]);
                out.push_str(v);
                out.push(quote as char);
            }
        } else {
            out.push_str(&src[begin..at]);
        }
    }
}
