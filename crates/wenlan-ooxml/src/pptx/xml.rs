//! Namespace-aware XML positions for surgical edits. Input is already OPC-validated.
use super::*;
use quick_xml::{XmlVersion, events::Event, name::ResolveResult, reader::NsReader};
use std::ops::Range;

pub(super) const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
pub(super) const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(super) const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(super) const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const STRICT: &str = "http://purl.oclc.org/ooxml/";
pub(super) fn esc(s: &str) -> String {
    quick_xml::escape::escape(s).into_owned()
}
pub(super) fn is_rel(uri: &str, kind: &str) -> bool {
    uri.strip_prefix(R)
        .or_else(|| uri.strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships"))
        .and_then(|v| v.strip_prefix('/'))
        == Some(kind)
}
pub(super) fn ns(ns: &str) -> &str {
    match ns.strip_prefix(STRICT) {
        Some("presentationml/main") => P,
        Some("drawingml/main") => A,
        Some("officeDocument/relationships") => R,
        Some("drawingml/chart") => C,
        _ => ns,
    }
}
#[derive(Debug)]
pub(super) struct Node {
    pub name: String,
    pub namespace: String,
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub full: Range<usize>,
    pub inside: Range<usize>,
    pub children: Vec<usize>,
}
impl Node {
    pub fn is(&self, space: &str, tag: &str) -> bool {
        self.namespace == space && self.name == tag
    }
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }
    pub fn num<T: std::str::FromStr>(&self, key: &str) -> io::Result<T> {
        self.attr(key)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| invalid(format!("invalid {}@{key}", self.name)))
    }
}
pub(super) struct Tree {
    pub xml: String,
    pub nodes: Vec<Node>,
    strict: bool,
}
impl Tree {
    pub fn parse(xml: String) -> io::Result<Self> {
        let mut r = NsReader::from_str(&xml);
        let mut nodes: Vec<Node> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut strict = false;
        loop {
            let start = r.buffer_position() as usize;
            let event = r.read_event().map_err(invalid)?;
            let end = r.buffer_position() as usize;
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    if nodes.len() >= 300_000 || stack.len() >= 128 {
                        return Err(invalid("presentation XML node budget exceeded"));
                    }
                    let (space, local) = r.resolver().resolve_element(e.name());
                    let space = match space {
                        ResolveResult::Bound(s) => s.0,
                        _ => "",
                    };
                    if nodes.is_empty() {
                        strict = space.starts_with(STRICT)
                    }
                    let mut attrs = BTreeMap::new();
                    for a in e.attributes() {
                        let a = a.map_err(invalid)?;
                        if a.key.as_ref() == "xmlns" || a.key.as_ref().starts_with("xmlns:") {
                            continue;
                        }
                        let (namespace, l) = r.resolver().resolve_attribute(a.key);
                        let key = match namespace {
                            ResolveResult::Unbound => l.as_ref().to_owned(),
                            ResolveResult::Bound(s) if ns(s.0) == R => format!("r:{}", l.as_ref()),
                            ResolveResult::Bound(s) => format!("{{{}}}{}", s.0, l.as_ref()),
                            _ => return Err(invalid("unbound DrawingML attribute")),
                        };
                        attrs.insert(
                            key,
                            a.normalized_value(XmlVersion::Implicit1_0)
                                .map_err(invalid)?
                                .into_owned(),
                        );
                    }
                    let id = nodes.len();
                    if let Some(&p) = stack.last() {
                        nodes[p].children.push(id)
                    }
                    nodes.push(Node {
                        name: local.as_ref().to_owned(),
                        namespace: ns(space).to_owned(),
                        tag: e.name().as_ref().to_owned(),
                        attrs,
                        full: start..end,
                        inside: end..end,
                        children: vec![],
                    });
                    if !empty {
                        stack.push(id)
                    }
                }
                Event::End(_) => {
                    let id = stack.pop().ok_or_else(|| invalid("unexpected XML end"))?;
                    nodes[id].inside.end = start;
                    nodes[id].full.end = end;
                }
                Event::Eof => break,
                _ => (),
            }
        }
        if nodes.is_empty() || !stack.is_empty() {
            return Err(invalid("incomplete presentation XML"));
        }
        Ok(Self { xml, nodes, strict })
    }
    pub fn dialect(&self, fragment: String) -> String {
        if self.strict {
            fragment
                .replace(
                    &format!("xmlns:p=\"{P}\""),
                    "xmlns:p=\"http://purl.oclc.org/ooxml/presentationml/main\"",
                )
                .replace(
                    &format!("xmlns:a=\"{A}\""),
                    "xmlns:a=\"http://purl.oclc.org/ooxml/drawingml/main\"",
                )
                .replace(
                    &format!("xmlns:r=\"{R}\""),
                    "xmlns:r=\"http://purl.oclc.org/ooxml/officeDocument/relationships\"",
                )
        } else {
            fragment
        }
    }
    pub fn direct(&self, id: usize, space: &str, tag: &str) -> Option<usize> {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .find(|i| self.nodes[*i].is(space, tag))
    }
    pub fn all(&self, id: usize, space: &str, tag: &str) -> Vec<usize> {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|i| self.nodes[*i].is(space, tag))
            .collect()
    }
    pub fn down(&self, id: usize, path: &[(&str, &str)]) -> Option<usize> {
        path.iter().try_fold(id, |i, (s, t)| self.direct(i, s, t))
    }
    pub fn descendants(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.nodes[id].full.end;
        (id + 1..self.nodes.len()).take_while(move |i| self.nodes[*i].full.start < end)
    }
    pub fn under(&self, id: usize, space: &str, tag: &str) -> Option<usize> {
        self.descendants(id).find(|i| self.nodes[*i].is(space, tag))
    }
    pub fn raw(&self, id: usize) -> &str {
        &self.xml[self.nodes[id].full.clone()]
    }
    pub fn text(&self, id: usize) -> io::Result<String> {
        let s = &self.xml[self.nodes[id].inside.clone()];
        if !s.contains('<') {
            return Ok(quick_xml::escape::unescape(s)
                .map_err(invalid)?
                .into_owned());
        }
        let mut reader = quick_xml::Reader::from_str(s);
        let mut out = String::new();
        loop {
            match reader.read_event().map_err(invalid)? {
                Event::Text(e) => out.push_str(e.as_ref()),
                Event::CData(e) => out.push_str(e.as_ref()),
                Event::GeneralRef(e) => {
                    out.push_str(
                        &quick_xml::escape::unescape(&format!("&{};", e.as_ref()))
                            .map_err(invalid)?,
                    );
                }
                Event::Comment(_) => (),
                Event::Eof => break,
                _ => return Err(invalid("complex markup in drawing text")),
            }
        }
        Ok(out)
    }
    pub fn replace_content(&self, id: usize, value: &str) -> String {
        let n = &self.nodes[id];
        let mut s = self.xml.clone();
        if self.raw(id).ends_with("/>") {
            s.replace_range(n.full.end - 2..n.full.end, &format!(">{value}</{}>", n.tag))
        } else {
            s.replace_range(n.inside.clone(), value)
        }
        s
    }
    pub fn attr_edit(
        &self,
        id: usize,
        key: &str,
        value: &str,
    ) -> io::Result<(Range<usize>, String)> {
        let node = &self.nodes[id];
        let begin = node.full.start;
        let text = &self.xml[begin..node.inside.start];
        let bytes = text.as_bytes();
        let mut i = 1 + node.tag.len();
        loop {
            while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1
            }
            if matches!(bytes.get(i), Some(b'>') | Some(b'/')) {
                return Ok((begin + i..begin + i, format!(" {key}=\"{}\"", esc(value))));
            }
            let k = i;
            while bytes
                .get(i)
                .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'=')
            {
                i += 1
            }
            let matches = text.get(k..i) == Some(key);
            while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1
            }
            if bytes.get(i) != Some(&b'=') {
                return Err(invalid("malformed drawing attribute"));
            }
            i += 1;
            while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1
            }
            let quote = *bytes
                .get(i)
                .ok_or_else(|| invalid("unterminated attribute"))?;
            i += 1;
            let a = i;
            while bytes.get(i).is_some_and(|b| *b != quote) {
                i += 1
            }
            if bytes.get(i) != Some(&quote) {
                return Err(invalid("unterminated attribute"));
            }
            if matches {
                return Ok((begin + a..begin + i, esc(value)));
            }
            i += 1;
        }
    }
}
pub(super) fn apply(mut s: String, mut edits: Vec<(Range<usize>, String)>) -> io::Result<String> {
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    let mut last = s.len();
    for (r, v) in edits.into_iter().rev() {
        if r.end > last {
            return Err(invalid("overlapping presentation edits"));
        }
        last = r.start;
        s.replace_range(r, &v)
    }
    Ok(s)
}
