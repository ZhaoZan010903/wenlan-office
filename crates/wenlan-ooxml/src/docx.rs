//! WordprocessingML package adapter. Existing parts retain their source envelope,
//! encoding, relationship identifiers and unknown XML. Geometry stays integral.
mod layout;
mod objects;
mod review;
mod tree;
use crate::{
    opc::{Package, Parts, invalid},
    preserve::wire,
};
pub use layout::*;
pub use objects::*;
pub use review::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Seek, Write},
    sync::Arc,
};
pub use tree::{Content, Element, MATH, REL, WORD, WPD};
const MAIN_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const ALLOWED_MAIN_TYPES: &[&str] = &[
    MAIN_TYPE,
    "application/vnd.ms-word.document.macroEnabled.main+xml",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml",
    "application/vnd.ms-word.template.macroEnabled.main+xml",
];
const DEFAULT_MAIN: &str = "word/document.xml";
const XML_HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
#[derive(Clone)]
struct SourcePart {
    envelope: tree::Envelope,
    original: [u8; 32],
    wire: Arc<wire::Wire>,
}
#[derive(Clone, Eq, PartialEq)]
struct NewPart {
    name: String,
    kind: String,
    mime: String,
    id: String,
    external: bool,
    binary: Option<Vec<u8>>,
}
#[derive(Clone)]
pub struct Document {
    pub main_name: String,
    pub main: Element,
    /// Supported XML relationships keyed by actual resolved package path.
    pub parts: BTreeMap<String, Element>,
    original: Option<[u8; 32]>,
    signed: bool,
    protected: bool,
    sources: BTreeMap<String, SourcePart>,
    additions: Vec<NewPart>,
    names: BTreeSet<String>,
    relationship_ids: BTreeSet<String>,
    known_relationships: Vec<crate::opc::Relation>,
}
pub fn run(text: &str) -> Element {
    Element::word("r").with(
        Element::word("t")
            .with_attr("xml:space", "preserve")
            .with_text(text),
    )
}
pub fn paragraph(text: &str) -> Element {
    Element::word("p").with(run(text))
}
fn read_xml<R: Read + Seek>(
    pkg: &mut Package<R>,
    name: &str,
    nodes: &mut usize,
) -> io::Result<(Element, SourcePart)> {
    let depth = pkg.limits().max_xml_depth;
    let (wire, mut r) = wire::decoded(pkg.part(name)?)?;
    let mut s = String::new();
    r.read_to_string(&mut s)?;
    let (root, envelope) = tree::parse(&s, depth, nodes)?;
    Ok((
        root,
        SourcePart {
            original: Sha256::digest(s.as_bytes()).into(),
            wire: Arc::new(wire),
            envelope,
        },
    ))
}
impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}
impl Document {
    pub(crate) fn shares_resources(&self, other: &Self) -> bool {
        self.original == other.original
            && self.additions == other.additions
            && self.known_relationships == other.known_relationships
    }
    pub fn new() -> Self {
        let mut main = Element::word("document");
        for p in ["w", "r", "wp", "a", "pic", "m", "wps"] {
            main.set_attr(&format!("xmlns:{p}"), tree::namespace(p));
        }
        main.push(
            Element::word("body")
                .with(Element::word("p"))
                .with(Section::default().element()),
        );
        let mut d = Self {
            main,
            main_name: DEFAULT_MAIN.into(),
            parts: BTreeMap::new(),
            original: None,
            signed: false,
            protected: false,
            sources: BTreeMap::new(),
            additions: vec![],
            names: BTreeSet::from([DEFAULT_MAIN.into()]),
            relationship_ids: BTreeSet::new(),
            known_relationships: vec![],
        };
        let styles = Element::word("styles")
            .with(
                Element::word("docDefaults")
                    .with(Element::word("rPrDefault").with(default_run_style()))
                    .with(Element::word("pPrDefault").with(Element::word("pPr"))),
            )
            .with(
                Element::word("style")
                    .with_attr("w:type", "paragraph")
                    .with_attr("w:default", "1")
                    .with_attr("w:styleId", "Normal")
                    .with(Element::word("name").with_attr("w:val", "Normal")),
            );
        for (kind, node) in [
            ("styles", styles),
            ("numbering", Element::word("numbering")),
            ("settings", Element::word("settings")),
        ] {
            d.add_xml(kind, &format!("word/{kind}.xml"), node)
                .expect("distinct built-in part");
        }
        d
    }
    pub fn read<R: Read + Seek>(pkg: &mut Package<R>) -> io::Result<Self> {
        let main_name = pkg
            .relationships("")
            .iter()
            .find(|r| !r.external && r.kind.ends_with("/officeDocument"))
            .ok_or_else(|| invalid("missing office document"))?
            .target
            .clone();
        let main_type_ok = pkg.content_type(&main_name).is_some_and(|ct| {
            ALLOWED_MAIN_TYPES
                .iter()
                .any(|allowed| ct.eq_ignore_ascii_case(allowed))
        });
        if !main_type_ok {
            return Err(invalid("expected DOCX/DOCM/DOTX document content type"));
        }
        let mut nodes = 1_000_000;
        let (main, source) = read_xml(pkg, &main_name, &mut nodes)?;
        if !main.is("w", "document") || main.children_named("w", "body").count() != 1 {
            return Err(invalid("invalid WordprocessingML body"));
        }
        let known_relationships = pkg.relationships(&main_name).to_vec();
        let mut parts = BTreeMap::new();
        let mut sources = BTreeMap::from([(main_name.clone(), source)]);
        for rel in &known_relationships {
            let kind = rel.kind.rsplit('/').next().unwrap_or("");
            if !rel.external
                && matches!(
                    kind,
                    "styles"
                        | "numbering"
                        | "settings"
                        | "header"
                        | "footer"
                        | "comments"
                        | "footnotes"
                        | "endnotes"
                )
                && !parts.contains_key(&rel.target)
            {
                let (part, source) = read_xml(pkg, &rel.target, &mut nodes)?;
                parts.insert(rel.target.clone(), part);
                sources.insert(rel.target.clone(), source);
            }
        }
        let protected = parts.values().any(|p| {
            p.is("w", "settings")
                && p.descendants("w", "documentProtection")
                    .iter()
                    .any(|n| matches!(n.attr("w:enforcement"), Some("1" | "true" | "on")))
        });
        Ok(Self {
            main_name,
            main,
            parts,
            original: Some(pkg.digest()),
            signed: pkg.is_signed(),
            protected,
            sources,
            additions: vec![],
            names: pkg.names().map(str::to_string).collect(),
            relationship_ids: known_relationships.iter().map(|r| r.id.clone()).collect(),
            known_relationships,
        })
    }
    pub fn check_editable(&self) -> io::Result<()> {
        if self.signed {
            return Err(invalid("digitally signed document is read-only"));
        }
        if self.protected
            || self.parts.values().any(|p| {
                p.is("w", "settings")
                    && p.descendants("w", "documentProtection")
                        .iter()
                        .any(|n| matches!(n.attr("w:enforcement"), Some("1" | "true" | "on")))
            })
        {
            return Err(invalid("enforced document protection"));
        }
        Ok(())
    }
    pub fn ensure_word_prefix(&mut self) -> io::Result<()> {
        let ns = self.main.namespace_uri().to_string();
        if self.main.attr("xmlns:w").is_some_and(|v| v != ns) {
            return Err(invalid("Word prefix conflicts with a foreign namespace"));
        }
        self.main.set_attr("xmlns:w", ns);
        Ok(())
    }
    pub fn try_body(&self) -> io::Result<&Element> {
        self.main
            .child("w", "body")
            .ok_or_else(|| invalid("missing Word body"))
    }
    pub fn body(&self) -> &Element {
        self.main.child("w", "body").expect("validated Word body")
    }
    pub fn body_mut(&mut self) -> &mut Element {
        self.main
            .child_mut("w", "body")
            .expect("validated Word body")
    }
    pub fn insert_block(&mut self, block: Element) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let body = self.body_mut();
        let at = body
            .children
            .iter()
            .position(|c| c.as_element().is_some_and(|e| e.is("w", "sectPr")))
            .unwrap_or(body.children.len());
        body.children.insert(at, Content::Element(block));
        Ok(())
    }
    pub fn relation(&self, id: &str) -> Option<&crate::opc::Relation> {
        self.known_relationships.iter().find(|r| r.id == id)
    }
    fn add_part(
        &mut self,
        kind: &str,
        name: &str,
        mime: &str,
        external: bool,
        binary: Option<Vec<u8>>,
    ) -> io::Result<String> {
        self.check_editable()?;
        if !external && self.names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return Err(invalid("part name already present"));
        }
        let mut index = self.relationship_ids.len() + 1;
        let id = loop {
            let s = format!("rId{index}");
            if !self.relationship_ids.contains(&s) {
                break s;
            }
            index += 1;
        };
        self.relationship_ids.insert(id.clone());
        if !external {
            self.names.insert(name.into());
        }
        self.known_relationships.push(crate::opc::Relation {
            id: id.clone(),
            kind: format!("{REL}/{kind}"),
            target: name.into(),
            fragment: None,
            external,
        });
        self.additions.push(NewPart {
            name: name.into(),
            kind: kind.into(),
            mime: mime.into(),
            id: id.clone(),
            external,
            binary,
        });
        Ok(id)
    }
    pub fn add_xml(&mut self, kind: &str, path: &str, mut root: Element) -> io::Result<String> {
        let t = match kind {
            "styles" | "numbering" | "settings" | "header" | "footer" | "footnotes"
            | "endnotes" | "comments" => kind,
            _ => return Err(invalid("unsupported Word part kind")),
        };
        for p in ["w", "r", "m", "wp", "a", "pic", "wps"] {
            root.set_attr(&format!("xmlns:{p}"), tree::namespace(p));
        }
        let mime =
            format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{t}+xml");
        let id = self.add_part(kind, path, &mime, false, None)?;
        self.parts.insert(path.into(), root);
        Ok(id)
    }
    pub fn add_image(&mut self, path: &str, mime: &str, bytes: Vec<u8>) -> io::Result<String> {
        if !mime.starts_with("image/") || bytes.is_empty() {
            return Err(invalid("invalid image"));
        }
        self.add_part("image", path, mime, false, Some(bytes))
    }
    pub fn add_hyperlink(&mut self, target: &str) -> io::Result<String> {
        if target.trim().is_empty() {
            return Err(invalid("empty hyperlink"));
        }
        self.add_part("hyperlink", target, "", true, None)
    }
    fn apply(&self, parts: &mut Parts) -> io::Result<()> {
        let mut changed = !self.additions.is_empty();
        if !self.main.is("w", "document") || self.main.children_named("w", "body").count() != 1 {
            return Err(invalid("invalid Word body"));
        }
        for (name, el) in std::iter::once((&self.main_name, &self.main)).chain(self.parts.iter()) {
            if let Some(old) = self.sources.get(name) {
                let mut hash = Sha256::new();
                hash.update(old.envelope.prefix.as_bytes());
                el.write(&mut hash)?;
                hash.update(old.envelope.suffix.as_bytes());
                let current: [u8; 32] = hash.finalize().into();
                if current == old.original {
                    continue;
                }
                changed = true;
                self.check_editable()?;
                let mut el = el.clone();
                el.bind_for_write()?;
                parts.stream(name, |out| {
                    old.wire.encode(out, |mut out| {
                        out.write_all(old.envelope.prefix.as_bytes())?;
                        el.write(&mut out)?;
                        out.write_all(old.envelope.suffix.as_bytes())
                    })
                })?;
            } else {
                changed = true;
                let mut el = el.clone();
                el.bind_for_write()?;
                parts.stream(name, |mut out| {
                    out.write_all(XML_HEADER.as_bytes())?;
                    el.write(&mut out)
                })?;
            }
        }
        if self
            .sources
            .keys()
            .any(|k| k != &self.main_name && !self.parts.contains_key(k))
        {
            return Err(invalid(
                "removing a related Word part requires a relationship edit",
            ));
        }
        if changed {
            for story in std::iter::once(&self.main).chain(self.parts.values().filter(|part| {
                ["hdr", "ftr", "comments", "footnotes", "endnotes"]
                    .iter()
                    .any(|n| part.is("w", n))
            })) {
                review::validate_story_fields(story, false)?;
            }
        }
        for part in &self.additions {
            let kind = format!("{REL}/{}", part.kind);
            if part.external {
                parts.external_rel(&self.main_name, &part.id, &kind, &part.name)?;
                continue;
            }
            parts.rel(&self.main_name, &part.id, &kind, &part.name)?;
            parts.content_type(&part.name, &part.mime)?;
            if let Some(data) = &part.binary {
                parts.stream(&part.name, |w| w.write_all(data))?;
            }
        }
        Ok(())
    }
    pub fn save<R: Read + Seek>(&self, pkg: &mut Package<R>, out: impl Write) -> io::Result<()> {
        if self.original != Some(pkg.digest()) {
            return Err(invalid(
                "document source SHA-256 mismatch or missing binding",
            ));
        }
        let mut parts = Parts::with_limits(pkg.limits());
        self.apply(&mut parts)?;
        pkg.rewrite(parts, out)
    }
    pub fn write_new(&self, out: impl Write) -> io::Result<()> {
        if self.original.is_some() {
            return Err(invalid("imported document requires its source package"));
        }
        let mut parts = Parts::new();
        parts.content_type(&self.main_name, MAIN_TYPE)?;
        parts.rel(
            "",
            "rId1",
            &format!("{REL}/officeDocument"),
            &self.main_name,
        )?;
        self.apply(&mut parts)?;
        parts.finish(out)
    }
}
fn default_run_style() -> Element {
    Element::word("rPr")
        .with(
            Element::word("rFonts")
                .with_attr("w:ascii", "宋体")
                .with_attr("w:hAnsi", "宋体")
                .with_attr("w:eastAsia", "宋体"),
        )
        .with(Element::word("sz").with_attr("w:val", "21"))
        .with(Element::word("szCs").with_attr("w:val", "21"))
}
