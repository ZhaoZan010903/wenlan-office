//! Editable, namespace-aware WordprocessingML tree. Keep original lexical events
//! until the corresponding element/attribute/text is actually changed.
use crate::opc::invalid;
use quick_xml::{
    NsReader, XmlVersion,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use std::{
    io::{self, Write},
    sync::Arc,
};

pub const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const WPD: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub const MATH: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
pub fn namespace(prefix: &str) -> &str {
    match prefix {
        "w" => WORD,
        "mc" => "http://schemas.openxmlformats.org/markup-compatibility/2006",
        "r" => REL,
        "wp" => WPD,
        "m" => MATH,
        "a" => "http://schemas.openxmlformats.org/drawingml/2006/main",
        "wps" => "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
        "pic" => "http://schemas.openxmlformats.org/drawingml/2006/picture",
        "xml" => "http://www.w3.org/XML/1998/namespace",
        _ => "",
    }
}
fn canonical(uri: &str) -> &str {
    match uri {
        "http://purl.oclc.org/ooxml/wordprocessingml/main" => WORD,
        "http://purl.oclc.org/ooxml/officeDocument/relationships" => REL,
        "http://purl.oclc.org/ooxml/officeDocument/math" => MATH,
        "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing" => WPD,
        "http://purl.oclc.org/ooxml/drawingml/main" => namespace("a"),
        "http://purl.oclc.org/ooxml/drawingml/picture" => namespace("pic"),
        _ => uri,
    }
}
fn split(q: &str) -> (&str, &str) {
    q.split_once(':').unwrap_or(("", q))
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Element(Element),
    /// XML text with its original entity/reference spelling.
    Text {
        value: String,
        lexical: String,
    },
    /// Comments or processing instructions.
    Markup(String),
}
impl Content {
    pub fn as_element(&self) -> Option<&Element> {
        if let Self::Element(e) = self {
            Some(e)
        } else {
            None
        }
    }
    pub fn as_element_mut(&mut self) -> Option<&mut Element> {
        if let Self::Element(e) = self {
            Some(e)
        } else {
            None
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Attribute {
    qname: String,
    uri: Arc<str>,
    value: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    name: String,
    uri: Arc<str>,
    attrs: Vec<Attribute>,
    open: Option<String>,
    close: Option<String>,
    pub children: Vec<Content>,
}
impl Element {
    pub fn new(qname: &str) -> Self {
        let (p, _) = split(qname);
        Self {
            name: qname.into(),
            uri: namespace(p).into(),
            attrs: vec![],
            open: None,
            close: None,
            children: vec![],
        }
    }
    pub fn word(local: &str) -> Self {
        Self::new(&format!("w:{local}"))
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn namespace_uri(&self) -> &str {
        &self.uri
    }
    pub(crate) fn bind_for_write(&mut self) -> io::Result<()> {
        let strict = self.uri.starts_with("http://purl.oclc.org/ooxml/");
        self.bind_in_scope(&std::collections::BTreeMap::new(), strict)
    }
    fn bind_in_scope(
        &mut self,
        outer: &std::collections::BTreeMap<String, String>,
        strict: bool,
    ) -> io::Result<()> {
        let mut scope = outer.clone();
        for a in &self.attrs {
            if a.qname == "xmlns" {
                scope.insert(String::new(), a.value.clone());
            } else if let Some(p) = a.qname.strip_prefix("xmlns:") {
                scope.insert(p.into(), a.value.clone());
            }
        }
        let mut required = vec![(split(&self.name).0.to_owned(), self.uri.to_string())];
        for a in &self.attrs {
            let (p, _) = split(&a.qname);
            if !p.is_empty() && p != "xmlns" && p != "xml" {
                required.push((p.into(), a.uri.to_string()));
            }
        }
        for (prefix, uri) in required {
            if scope
                .get(&prefix)
                .is_some_and(|s| canonical(s) == canonical(&uri))
                || (prefix.is_empty() && uri.is_empty() && !scope.contains_key(""))
            {
                continue;
            }
            let name = if prefix.is_empty() {
                "xmlns".into()
            } else {
                format!("xmlns:{prefix}")
            };
            if self.attr(&name).is_some() {
                return Err(invalid(
                    "namespace declaration conflicts with edited XML name",
                ));
            }
            let actual = if strict && uri.starts_with("http://schemas.openxmlformats.org/") {
                uri.replace(
                    "http://schemas.openxmlformats.org/",
                    "http://purl.oclc.org/ooxml/",
                )
                .replace("/2006/", "/")
            } else {
                uri
            };
            self.set_attr(&name, &actual);
            scope.insert(prefix, actual);
        }
        for child in self.elements_mut() {
            child.bind_in_scope(&scope, strict)?
        }
        Ok(())
    }
    /// Parse a standalone, namespace-declared XML element with Word's object/depth budget.
    pub fn from_xml(xml: &str) -> io::Result<Self> {
        if xml.len() > 64 * 1024 * 1024 {
            return Err(invalid("element exceeds authoring budget"));
        }
        Ok(parse(xml, 128, &mut 1_000_000)?.0)
    }
    /// Select the same supported markup-compatibility branch for rendering and editing.
    pub fn alternate_branch(&self) -> Option<&Self> {
        self.children.get(self.alternate_index()?)?.as_element()
    }
    pub(super) fn alternate_index(&self) -> Option<usize> {
        if !self.is("mc", "AlternateContent") {
            return None;
        }
        self.children
            .iter()
            .position(|n| {
                n.as_element().is_some_and(|c| {
                    c.is("mc", "Choice")
                        && c.attr("Requires").is_some_and(|r| {
                            !r.trim().is_empty()
                                && r.split_whitespace().all(|ns| {
                                    matches!(ns, "w" | "m" | "a" | "wps" | "wpg" | "w14" | "wp14")
                                })
                        })
                })
            })
            .or_else(|| {
                self.children
                    .iter()
                    .position(|n| n.as_element().is_some_and(|c| c.is("mc", "Fallback")))
            })
    }
    pub fn local(&self) -> &str {
        split(&self.name).1
    }
    pub fn is(&self, prefix: &str, local: &str) -> bool {
        self.local() == local && canonical(&self.uri) == namespace(prefix)
    }
    pub fn attr(&self, qname: &str) -> Option<&str> {
        let (p, l) = split(qname);
        self.attrs
            .iter()
            .find(|a| {
                if namespace(p).is_empty() {
                    a.qname == qname
                } else {
                    split(&a.qname).1 == l && canonical(&a.uri) == namespace(p)
                }
            })
            .map(|a| a.value.as_str())
    }
    pub fn attributes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.attrs
            .iter()
            .map(|a| (a.qname.as_str(), a.value.as_str()))
    }
    pub fn set_attr(&mut self, qname: &str, value: impl Into<String>) {
        let value = value.into();
        if self.attr(qname) == Some(value.as_str()) {
            return;
        }
        let (p, l) = split(qname);
        self.open = None;
        if let Some(a) = self.attrs.iter_mut().find(|a| {
            a.qname == qname
                || (!namespace(p).is_empty()
                    && split(&a.qname).1 == l
                    && canonical(&a.uri) == namespace(p))
        }) {
            a.value = value;
        } else {
            self.attrs.push(Attribute {
                qname: qname.into(),
                uri: namespace(p).into(),
                value,
            });
        }
    }
    pub fn remove_attr(&mut self, qname: &str) {
        if self.attr(qname).is_some() {
            let (p, l) = split(qname);
            self.attrs.retain(|a| {
                a.qname != qname
                    && (namespace(p).is_empty()
                        || split(&a.qname).1 != l
                        || canonical(&a.uri) != namespace(p))
            });
            self.open = None;
        }
    }
    pub fn with_attr(mut self, qname: &str, value: impl Into<String>) -> Self {
        self.set_attr(qname, value);
        self
    }
    pub fn push(&mut self, e: Element) {
        self.children.push(Content::Element(e));
    }
    pub fn with(mut self, e: Element) -> Self {
        self.push(e);
        self
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s);
        s
    }
    fn collect_text(&self, s: &mut String) {
        for c in &self.children {
            match c {
                Content::Text { value, .. } => s.push_str(value),
                Content::Element(e) => e.collect_text(s),
                _ => (),
            }
        }
    }
    pub fn set_text(&mut self, s: impl Into<String>) {
        let value = s.into();
        self.children = vec![Content::Text {
            lexical: quick_xml::escape::escape(&value).into_owned(),
            value,
        }];
    }
    pub fn with_text(mut self, s: impl Into<String>) -> Self {
        self.set_text(s);
        self
    }
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(Content::as_element)
    }
    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(Content::as_element_mut)
    }
    pub fn child(&self, p: &str, l: &str) -> Option<&Self> {
        self.elements().find(|e| e.is(p, l))
    }
    pub fn child_mut(&mut self, p: &str, l: &str) -> Option<&mut Self> {
        self.elements_mut().find(|e| e.is(p, l))
    }
    pub fn children_named<'a>(
        &'a self,
        p: &'a str,
        l: &'a str,
    ) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |e| e.is(p, l))
    }
    pub fn descendants<'a>(&'a self, p: &str, l: &str) -> Vec<&'a Self> {
        let mut v = Vec::new();
        self.visit(&mut |e| {
            if e.is(p, l) {
                v.push(e)
            }
        });
        v
    }
    pub fn visit<'a>(&'a self, f: &mut impl FnMut(&'a Element)) {
        f(self);
        for e in self.elements() {
            e.visit(f)
        }
    }
    pub fn rename_local(&mut self, l: &str) {
        let (p, _) = split(&self.name);
        self.name = if p.is_empty() {
            l.into()
        } else {
            format!("{p}:{l}")
        };
        self.open = None;
        self.close = None;
    }
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        if let Some(tag) = &self.open {
            if tag.ends_with("/>") {
                if self.children.is_empty() {
                    return w.write_all(tag.as_bytes());
                }
                w.write_all(tag[..tag.len() - 2].as_bytes())?;
                w.write_all(b">")?;
            } else {
                w.write_all(tag.as_bytes())?
            }
        } else {
            write!(w, "<{}", self.name)?;
            for a in &self.attrs {
                write!(
                    w,
                    " {}=\"{}\"",
                    a.qname,
                    quick_xml::escape::escape(&a.value)
                )?;
            }
            if self.children.is_empty() {
                return w.write_all(b"/>");
            }
            w.write_all(b">")?;
        }
        for c in &self.children {
            match c {
                Content::Element(e) => e.write(w)?,
                Content::Text { lexical, .. } | Content::Markup(lexical) => {
                    w.write_all(lexical.as_bytes())?
                }
            }
        }
        if let Some(end) = &self.close {
            w.write_all(end.as_bytes())
        } else {
            write!(w, "</{}>", self.name)
        }
    }
    pub fn xml(&self) -> String {
        let mut v = Vec::new();
        self.write(&mut v).expect("memory writer");
        String::from_utf8(v).expect("XML strings are UTF-8")
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Envelope {
    pub prefix: String,
    pub suffix: String,
}
pub(crate) fn parse(
    s: &str,
    max_depth: usize,
    remaining: &mut usize,
) -> io::Result<(Element, Envelope)> {
    let mut r = NsReader::from_str(s);
    let mut stack: Vec<Element> = vec![];
    let mut root = None;
    let mut prefix = String::new();
    let mut suffix = String::new();
    loop {
        let at = r.buffer_position() as usize;
        let e = r.read_event().map_err(invalid)?;
        let raw = &s[at..r.buffer_position() as usize];
        match e {
            Event::Start(ref b) | Event::Empty(ref b) => {
                if *remaining == 0 || stack.len() >= max_depth {
                    return Err(invalid("Word XML structure exceeds node/depth budget"));
                }
                *remaining -= 1;
                let mut el = start(b, &r)?;
                el.open = Some(raw.into());
                if matches!(e, Event::Start(_)) {
                    stack.push(el)
                } else {
                    attach(el, &mut stack, &mut root)?
                }
            }
            Event::End(_) => {
                let mut el = stack.pop().ok_or_else(|| invalid("unmatched XML close"))?;
                el.close = Some(raw.into());
                attach(el, &mut stack, &mut root)?;
            }
            Event::DocType(_) => return Err(invalid("DTD is forbidden")),
            Event::Eof => break,
            e => {
                if let Some(el) = stack.last_mut() {
                    let value = match e {
                        Event::Text(t) => Some(t.xml10_content().into_owned()),
                        Event::CData(t) => Some(t.xml10_content().into_owned()),
                        Event::GeneralRef(_) => Some(
                            quick_xml::escape::unescape(raw)
                                .map_err(invalid)?
                                .into_owned(),
                        ),
                        _ => None,
                    };
                    if let Some(value) = value {
                        el.children.push(Content::Text {
                            value,
                            lexical: raw.into(),
                        })
                    } else {
                        el.children.push(Content::Markup(raw.into()))
                    }
                } else if root.is_some() {
                    suffix.push_str(raw)
                } else {
                    prefix.push_str(raw)
                }
            }
        }
    }
    if !stack.is_empty() {
        return Err(invalid("truncated document XML"));
    }
    Ok((
        root.ok_or_else(|| invalid("missing XML root"))?,
        Envelope { prefix, suffix },
    ))
}
fn attach(el: Element, stack: &mut [Element], root: &mut Option<Element>) -> io::Result<()> {
    if let Some(parent) = stack.last_mut() {
        parent.push(el)
    } else if root.replace(el).is_some() {
        return Err(invalid("multiple document roots"));
    }
    Ok(())
}
fn uri(n: ResolveResult<'_>) -> io::Result<Arc<str>> {
    match n {
        ResolveResult::Bound(n) => Ok(n.0.into()),
        ResolveResult::Unbound => Ok("".into()),
        ResolveResult::Unknown(_) => Err(invalid("undeclared XML prefix")),
    }
}
fn start(e: &BytesStart<'_>, r: &NsReader<&[u8]>) -> io::Result<Element> {
    let mut node = Element::new(e.name().as_ref());
    node.uri = uri(r.resolver().resolve_element(e.name()).0)?;
    for a in e.attributes() {
        let a = a.map_err(invalid)?;
        let q = a.key.as_ref();
        let namespace = if q == "xmlns" || q.starts_with("xmlns:") {
            "".into()
        } else {
            uri(r.resolver().resolve_attribute(a.key).0)?
        };
        node.attrs.push(Attribute {
            qname: q.into(),
            uri: namespace,
            value: a
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(invalid)?
                .into_owned(),
        });
    }
    Ok(node)
}
