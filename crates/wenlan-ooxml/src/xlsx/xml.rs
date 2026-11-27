//! A streaming cursor over SpreadsheetML. A caller may materialize a single
//! metadata subtree or cell while the rest of the worksheet stays on disk.
use super::*;
use quick_xml::{NsReader, XmlVersion, events::Event, name::ResolveResult};
use std::io::BufReader;

pub(crate) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(crate) const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const WL: &str = "urn:wenlan:workbook:identities:1";
pub(crate) const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
pub(crate) fn bad(msg: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}
pub(crate) fn esc(s: &str) -> String {
    quick_xml::escape::escape(s).into_owned()
}
pub(crate) fn val<T: std::str::FromStr>(s: &str) -> io::Result<T> {
    s.parse()
        .map_err(|_| bad(format!("invalid SpreadsheetML value {s:?}")))
}
pub(crate) fn yes(s: Option<&str>) -> bool {
    matches!(s, Some("true" | "1"))
}
pub(crate) fn address(row: u32, col: u32) -> io::Result<String> {
    Ok(wenlan_model::sheet::Address::new(row, col)
        .map_err(bad)?
        .to_string())
}
pub(crate) fn coord(s: &str) -> io::Result<(u32, u32)> {
    let a: wenlan_model::sheet::Address = s.parse().map_err(bad)?;
    Ok((a.row(), a.column()))
}
pub(crate) fn rect(s: &str) -> io::Result<Rect> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    let (t, l) = coord(a)?;
    let (b, r) = coord(b)?;
    Rect::new(t, l, b, r).map_err(bad)
}
pub(crate) fn reference(r: Rect) -> io::Result<String> {
    let a = address(r.top, r.left)?;
    if r.top == r.bottom && r.left == r.right {
        return Ok(a);
    }
    Ok(format!("{a}:{}", address(r.bottom, r.right)?))
}
#[derive(Debug, Default)]
pub(crate) struct Node {
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Node>,
    pub text: String,
}
impl Node {
    pub fn a(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }
    pub fn req(&self, k: &str) -> io::Result<&str> {
        self.a(k)
            .ok_or_else(|| bad(format!("{} missing attribute {k}", self.tag)))
    }
    pub fn child(&self, k: &str) -> Option<&Node> {
        self.children.iter().find(|n| n.tag == k)
    }
    pub fn all<'a>(&'a self, k: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |n| n.tag == k)
    }
    pub fn rich(&self) -> String {
        let mut result = String::new();
        for n in &self.children {
            match n.tag.as_str() {
                "t" => result.push_str(&n.text),
                "r" => {
                    if let Some(t) = n.child("t") {
                        result.push_str(&t.text)
                    }
                }
                _ => (),
            }
        }
        result
    }
}
pub(crate) enum Token {
    Start(Node),
    End(String),
    Text(String),
    Eof,
}
pub(crate) struct Cursor<R: Read> {
    r: NsReader<BufReader<R>>,
    buf: Vec<u8>,
    depth: usize,
    namespaces: &'static [&'static str],
}
impl<R: Read> Cursor<R> {
    pub fn new(read: R) -> Self {
        Self::with_namespaces(read, &[])
    }
    pub fn with_namespaces(read: R, namespaces: &'static [&'static str]) -> Self {
        let mut r = NsReader::from_reader(BufReader::new(read));
        r.config_mut().expand_empty_elements = true;
        Self {
            r,
            buf: Vec::new(),
            depth: 0,
            namespaces,
        }
    }
    pub fn next(&mut self) -> io::Result<Token> {
        loop {
            self.buf.clear();
            let (ns, e) = self
                .r
                .read_resolved_event_into(&mut self.buf)
                .map_err(bad)?;
            let recognized = matches!(ns,ResolveResult::Bound(n) if n.0==MAIN||n.0=="http://purl.oclc.org/ooxml/spreadsheetml/main"||self.namespaces.contains(&n.0));
            match e {
                Event::Start(e) => {
                    self.depth += 1;
                    if self.depth > 128 {
                        return Err(bad("SpreadsheetML nesting exceeds 128"));
                    }
                    let mut n = Node {
                        tag: if recognized {
                            e.local_name().as_ref().to_string()
                        } else {
                            String::new()
                        },
                        ..Node::default()
                    };
                    for a in e.attributes() {
                        let a = a.map_err(bad)?;
                        let (namespace, local) = self.r.resolver().resolve_attribute(a.key);
                        let k = match namespace {
                            ResolveResult::Bound(ns)
                                if ns.0 == REL
                                    || ns.0
                                        == "http://purl.oclc.org/ooxml/officeDocument/relationships" =>
                            {
                                format!("r:{}", local.as_ref())
                            }
                            ResolveResult::Bound(ns) if ns.0 == WL => {
                                format!("wl:{}", local.as_ref())
                            }
                            _ => a.key.0.to_string(),
                        };
                        n.attrs.insert(
                            k,
                            a.normalized_value(XmlVersion::Implicit1_0)
                                .map_err(bad)?
                                .into_owned(),
                        );
                    }
                    return Ok(Token::Start(n));
                }
                Event::End(e) => {
                    self.depth = self
                        .depth
                        .checked_sub(1)
                        .ok_or_else(|| bad("unexpected XML closing tag"))?;
                    return Ok(Token::End(if recognized {
                        e.local_name().as_ref().to_string()
                    } else {
                        String::new()
                    }));
                }
                Event::Text(t) => return Ok(Token::Text(t.xml10_content().into_owned())),
                Event::CData(t) => return Ok(Token::Text(t.xml10_content().into_owned())),
                Event::GeneralRef(t) => {
                    let s = t.xml10_content();
                    let text = if let Some(ch) = t.resolve_char_ref().map_err(bad)? {
                        ch.to_string()
                    } else {
                        match &*s {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "quot" => "\"",
                            "apos" => "'",
                            _ => return Err(bad("unsupported XML entity")),
                        }
                        .into()
                    };
                    return Ok(Token::Text(text));
                }
                Event::DocType(_) => return Err(bad("DTD is forbidden")),
                Event::Eof => {
                    if self.depth != 0 {
                        return Err(bad("truncated SpreadsheetML"));
                    }
                    return Ok(Token::Eof);
                }
                _ => (),
            }
        }
    }
    pub fn node(&mut self, mut n: Node) -> io::Result<Node> {
        loop {
            match self.next()? {
                Token::Start(c) => n.children.push(self.node(c)?),
                Token::Text(s) => n.text.push_str(&s),
                Token::End(_) => return Ok(n),
                Token::Eof => return Err(bad("truncated subtree")),
            }
        }
    }
    pub fn skip(&mut self) -> io::Result<()> {
        let depth = self.depth;
        while self.depth >= depth {
            if matches!(self.next()?, Token::Eof) {
                return Err(bad("truncated subtree"));
            }
        }
        Ok(())
    }
    pub fn root(&mut self, tag: &str) -> io::Result<Node> {
        loop {
            match self.next()? {
                Token::Start(n) if n.tag == tag => return Ok(n),
                Token::Text(t) if t.trim().is_empty() => continue,
                _ => return Err(bad(format!("expected SpreadsheetML {tag}"))),
            }
        }
    }
}
pub(crate) fn doc(read: impl Read, tag: &str) -> io::Result<Node> {
    let mut c = Cursor::new(read);
    let n = c.root(tag)?;
    c.node(n)
}
