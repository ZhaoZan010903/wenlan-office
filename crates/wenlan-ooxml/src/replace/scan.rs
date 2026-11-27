use crate::{opc::invalid, preserve::wire};
use quick_xml::{NsReader, XmlVersion, events::Event, name::ResolveResult};
use std::{
    collections::BTreeMap,
    io::{self, BufReader, Read},
    ops::Range,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ns {
    Word,
    Drawing,
    Sheet,
    Presentation,
    Other,
}
impl Ns {
    fn parse(uri: ResolveResult) -> Self {
        let ResolveResult::Bound(ns) = uri else {
            return Self::Other;
        };
        match ns.0 {
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            | "http://purl.oclc.org/ooxml/wordprocessingml/main" => Self::Word,
            "http://schemas.openxmlformats.org/drawingml/2006/main"
            | "http://purl.oclc.org/ooxml/drawingml/main" => Self::Drawing,
            "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
            | "http://purl.oclc.org/ooxml/spreadsheetml/main" => Self::Sheet,
            "http://schemas.openxmlformats.org/presentationml/2006/main"
            | "http://purl.oclc.org/ooxml/presentationml/main" => Self::Presentation,
            _ => Self::Other,
        }
    }
}
pub(super) struct Tag {
    pub ns: Ns,
    pub local: String,
    pub raw: String,
    pub head: Range<usize>,
    pub close: usize,
    pub end: usize,
    pub text: String,
    pub empty: bool,
    pub opaque: bool,
    attrs: BTreeMap<String, String>,
}
impl Tag {
    pub fn is(&self, ns: Ns, name: &str) -> bool {
        self.ns == ns && self.local == name
    }
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }
}
pub(super) fn walk(
    source: impl Read,
    mut visit: impl FnMut(bool, &[Tag]) -> io::Result<()>,
) -> io::Result<()> {
    let (_, decoded) = wire::decoded(source)?;
    let mut reader = NsReader::from_reader(BufReader::new(decoded));
    let mut stack = Vec::<Tag>::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let start = reader.buffer_position() as usize;
        let event = reader.read_event_into(&mut buf).map_err(invalid)?;
        let end = reader.buffer_position() as usize;
        let empty = matches!(event, Event::Empty(_));
        let leaf = stack
            .last_mut()
            .filter(|p| matches!(p.local.as_str(), "t" | "v"));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if let Some(parent) = leaf {
                    parent.opaque = true;
                }
                let (ns, local) = reader.resolver().resolve_element(e.name());
                let mut attrs = BTreeMap::new();
                for attr in e.attributes() {
                    let attr = attr.map_err(invalid)?;
                    let (ns, k) = reader.resolver().resolve_attribute(attr.key);
                    let key = match ns {
                        ResolveResult::Unbound => Some(k.as_ref().to_owned()),
                        ResolveResult::Bound(n)
                            if Ns::parse(ResolveResult::Bound(n)) == Ns::Word =>
                        {
                            Some(format!("w:{}", k.as_ref()))
                        }
                        ResolveResult::Bound(n)
                            if n.0 == "http://www.w3.org/XML/1998/namespace" =>
                        {
                            Some(format!("xml:{}", k.as_ref()))
                        }
                        _ => None,
                    };
                    if let Some(k) = key {
                        attrs.insert(
                            k,
                            attr.normalized_value(XmlVersion::Implicit1_0)
                                .map_err(invalid)?
                                .into_owned(),
                        );
                    }
                }
                stack.push(Tag {
                    ns: Ns::parse(ns),
                    local: local.as_ref().to_owned(),
                    raw: format!("<{}{}", e.as_ref(), if empty { "/>" } else { ">" }),
                    head: start..end,
                    close: end,
                    end,
                    text: String::new(),
                    empty,
                    opaque: false,
                    attrs,
                });
                visit(true, &stack)?;
                if empty {
                    visit(false, &stack)?;
                    stack.pop();
                }
            }
            Event::End(_) => {
                let tag = stack
                    .last_mut()
                    .ok_or_else(|| invalid("unexpected closing tag"))?;
                tag.close = start;
                tag.end = end;
                visit(false, &stack)?;
                stack.pop();
            }
            Event::Text(e) => {
                if let Some(t) = leaf {
                    t.text.push_str(&e.xml10_content())
                }
            }
            Event::CData(e) => {
                if let Some(t) = leaf {
                    t.text.push_str(&e.xml10_content())
                }
            }
            Event::GeneralRef(e) => {
                if let Some(t) = leaf {
                    if let Some(ch) = e.resolve_char_ref().map_err(invalid)? {
                        t.text.push(ch)
                    } else {
                        t.text.push(match e.as_ref() {
                            "amp" => '&',
                            "apos" => '\'',
                            "quot" => '"',
                            "lt" => '<',
                            "gt" => '>',
                            _ => return Err(invalid("unknown XML entity")),
                        });
                    }
                }
            }
            Event::Comment(_) | Event::PI(_) => {
                if let Some(t) = leaf {
                    t.opaque = true
                }
            }
            Event::DocType(_) => return Err(invalid("unexpected DTD in text part")),
            Event::Eof => break,
            _ => (),
        }
    }
    Ok(())
}
