//! WordprocessingML package adapter. Existing parts retain their source envelope,
//! encoding, relationship identifiers and unknown XML. Geometry stays integral.
mod layout;
mod markdown;
mod objects;
mod review;
mod tree;
mod wave3;
use crate::{
    opc::{Package, Parts, invalid},
    preserve::wire,
};
pub use layout::*;
pub use markdown::markdown_to_docx;
pub use objects::*;
pub use review::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Seek, Write},
    sync::Arc,
};
pub use tree::{Content, Element, MATH, REL, WORD, WPD};
pub use wave3::*;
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

/// Declarative rich text run specification for incremental Word authoring and editing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RunSpec {
    pub text: String,
    pub family: Option<String>,
    pub size_half_points: Option<u16>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<String>,
    pub highlight: Option<String>,
}

impl RunSpec {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Default::default()
        }
    }
    pub fn to_element(&self) -> Element {
        let mut r = Element::word("r");
        let mut rpr = Element::word("rPr");
        let mut has_pr = false;
        if let Some(fam) = &self.family {
            rpr.push(
                Element::word("rFonts")
                    .with_attr("w:ascii", fam)
                    .with_attr("w:hAnsi", fam)
                    .with_attr("w:eastAsia", fam),
            );
            has_pr = true;
        }
        if self.bold {
            rpr.push(Element::word("b"));
            has_pr = true;
        }
        if self.italic {
            rpr.push(Element::word("i"));
            has_pr = true;
        }
        if self.underline {
            rpr.push(Element::word("u").with_attr("w:val", "single"));
            has_pr = true;
        }
        if self.strike {
            rpr.push(Element::word("strike"));
            has_pr = true;
        }
        if let Some(sz) = self.size_half_points {
            let v = sz.clamp(2, 1600).to_string();
            rpr.push(Element::word("sz").with_attr("w:val", &v));
            rpr.push(Element::word("szCs").with_attr("w:val", &v));
            has_pr = true;
        }
        if let Some(col) = &self.color {
            let hex = col.trim_start_matches('#').to_ascii_uppercase();
            if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                rpr.push(Element::word("color").with_attr("w:val", &hex));
                has_pr = true;
            }
        }
        if let Some(hl) = &self.highlight {
            let trimmed = hl.trim_start_matches('#');
            if trimmed.len() == 6 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                rpr.push(
                    Element::word("shd")
                        .with_attr("w:val", "clear")
                        .with_attr("w:color", "auto")
                        .with_attr("w:fill", trimmed.to_ascii_uppercase()),
                );
            } else if !trimmed.is_empty() {
                rpr.push(Element::word("highlight").with_attr("w:val", trimmed));
            }
            has_pr = true;
        }
        if has_pr {
            r.push(rpr);
        }
        let mut first = true;
        for part in self.text.split('\n') {
            if !first {
                r.push(Element::word("br"));
            }
            first = false;
            r.push(
                Element::word("t")
                    .with_attr("xml:space", "preserve")
                    .with_text(part),
            );
        }
        r
    }
}

/// Build a Word `w:p` element from styled runs, optional alignment (`left`/`center`/`right`/`both`),
/// and optional heading level (`1..=6`).
pub fn build_paragraph(
    runs: &[RunSpec],
    alignment: Option<&str>,
    heading_level: Option<u8>,
) -> Element {
    let mut p = Element::word("p");
    let mut ppr = Element::word("pPr");
    let mut has_ppr = false;
    if let Some(level) = heading_level.filter(|l| (1..=6).contains(l)) {
        ppr.push(Element::word("pStyle").with_attr("w:val", format!("Heading{level}")));
        ppr.push(
            Element::word("spacing")
                .with_attr("w:before", "200")
                .with_attr("w:after", "100"),
        );
        has_ppr = true;
    }
    if let Some(jc) = alignment {
        let val = match jc {
            "justify" | "both" => "both",
            other => other,
        };
        ppr.push(Element::word("jc").with_attr("w:val", val));
        has_ppr = true;
    }
    if has_ppr {
        p.push(ppr);
    }
    for spec in runs {
        p.push(spec.to_element());
    }
    p
}

/// Build a clean bordered `w:tbl` element from rows of cell strings and optional column widths in twips.
pub fn build_table(
    rows: &[Vec<String>],
    column_widths_twips: Option<&[i64]>,
    header_fill_hex: Option<&str>,
) -> Element {
    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let default_w = (9000 / max_cols as i64).max(720);
    let widths: Vec<i64> = (0..max_cols)
        .map(|i| {
            column_widths_twips
                .and_then(|w| w.get(i).copied())
                .filter(|&w| w > 0)
                .unwrap_or(default_w)
        })
        .collect();
    let mut tbl = Element::word("tbl");
    let border = |side: &str| {
        Element::word(side)
            .with_attr("w:val", "single")
            .with_attr("w:sz", "4")
            .with_attr("w:space", "0")
            .with_attr("w:color", "CBD5E1")
    };
    tbl.push(
        Element::word("tblPr").with(
            Element::word("tblBorders")
                .with(border("top"))
                .with(border("left"))
                .with(border("bottom"))
                .with(border("right"))
                .with(border("insideH"))
                .with(border("insideV")),
        ),
    );
    let mut grid = Element::word("tblGrid");
    for &w in &widths {
        grid.push(Element::word("gridCol").with_attr("w:w", w.to_string()));
    }
    tbl.push(grid);
    for (r_idx, row) in rows.iter().enumerate() {
        let mut tr = Element::word("tr");
        if r_idx == 0 && header_fill_hex.is_some() {
            tr.push(Element::word("trPr").with(Element::word("tblHeader")));
        }
        for c_idx in 0..max_cols {
            let cell_text = row.get(c_idx).map(String::as_str).unwrap_or("");
            let mut tc_pr = Element::word("tcPr").with(
                Element::word("tcW")
                    .with_attr("w:w", widths[c_idx].to_string())
                    .with_attr("w:type", "dxa"),
            );
            if r_idx == 0 {
                if let Some(fill) = header_fill_hex {
                    tc_pr.push(
                        Element::word("shd")
                            .with_attr("w:val", "clear")
                            .with_attr("w:color", "auto")
                            .with_attr("w:fill", fill.trim_start_matches('#')),
                    );
                }
            }
            let spec = RunSpec {
                text: cell_text.into(),
                bold: r_idx == 0 && header_fill_hex.is_some(),
                ..Default::default()
            };
            let tc = Element::word("tc")
                .with(tc_pr)
                .with(build_paragraph(&[spec], None, None));
            tr.push(tc);
        }
        tbl.push(tr);
    }
    tbl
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

    /// Count top-level content blocks (`w:p`, `w:tbl`, etc.) excluding the final `w:sectPr`.
    pub fn body_block_count(&self) -> usize {
        self.body()
            .elements()
            .filter(|e| !e.is("w", "sectPr"))
            .count()
    }

    fn body_child_index(&self, block_index: usize) -> io::Result<usize> {
        let mut seen = 0usize;
        for (i, c) in self.body().children.iter().enumerate() {
            if c.as_element().is_some_and(|e| !e.is("w", "sectPr")) {
                if seen == block_index {
                    return Ok(i);
                }
                seen += 1;
            }
        }
        Err(invalid("Word block index out of range"))
    }

    /// Insert a block before `block_index` (or before final `w:sectPr` when `block_index >= count`).
    pub fn insert_block_at(&mut self, block_index: usize, block: Element) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let pos = match self.body_child_index(block_index) {
            Ok(i) => i,
            Err(_) => self
                .body()
                .children
                .iter()
                .position(|c| c.as_element().is_some_and(|e| e.is("w", "sectPr")))
                .unwrap_or(self.body().children.len()),
        };
        self.body_mut()
            .children
            .insert(pos, Content::Element(block));
        Ok(())
    }

    /// Delete the top-level body block at `block_index`. Keeps at least one empty paragraph.
    pub fn delete_block(&mut self, block_index: usize) -> io::Result<()> {
        self.check_editable()?;
        let pos = self.body_child_index(block_index)?;
        self.body_mut().children.remove(pos);
        if self.body_block_count() == 0 {
            self.insert_block(Element::word("p"))?;
        }
        Ok(())
    }

    /// Replace the runs (and optional alignment) of an existing paragraph block while
    /// preserving its existing `w:pPr` style, spacing, indentation, and list properties.
    pub fn replace_paragraph_runs(
        &mut self,
        block_index: usize,
        runs: &[RunSpec],
        alignment: Option<&str>,
    ) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let pos = self.body_child_index(block_index)?;
        let Some(p) = self.body_mut().children[pos].as_element_mut() else {
            return Err(invalid("expected Word paragraph element"));
        };
        if !p.is("w", "p") {
            return Err(invalid("target block is not a Word paragraph"));
        }
        let mut ppr = p.child("w", "pPr").cloned();
        if let Some(jc) = alignment {
            let val = match jc {
                "justify" | "both" => "both",
                other => other,
            };
            let props = ppr.get_or_insert_with(|| Element::word("pPr"));
            props
                .children
                .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "jc")));
            let jc_el = Content::Element(Element::word("jc").with_attr("w:val", val));
            if let Some(rpr_pos) = props
                .children
                .iter()
                .position(|c| c.as_element().is_some_and(|e| e.is("w", "rPr")))
            {
                props.children.insert(rpr_pos, jc_el);
            } else {
                props.children.push(jc_el);
            }
        }
        p.children.clear();
        if let Some(props) = ppr {
            p.push(props);
        }
        for spec in runs {
            p.push(spec.to_element());
        }
        Ok(())
    }

    /// Update a table cell's plain text in place, preserving `w:tcPr` width, merge, shading, and borders.
    pub fn update_table_cell_text(
        &mut self,
        block_index: usize,
        row_index: usize,
        col_index: usize,
        text: &str,
    ) -> io::Result<()> {
        self.update_table_cell_runs(
            block_index,
            row_index,
            col_index,
            &[RunSpec::plain(text)],
            None,
        )
    }

    /// Update a table cell with styled runs and optional alignment, preserving `w:tcPr` and `w:pPr`.
    pub fn update_table_cell_runs(
        &mut self,
        block_index: usize,
        row_index: usize,
        col_index: usize,
        runs: &[RunSpec],
        alignment: Option<&str>,
    ) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let pos = self.body_child_index(block_index)?;
        let Some(tbl) = self.body_mut().children[pos].as_element_mut() else {
            return Err(invalid("expected Word table element"));
        };
        if !tbl.is("w", "tbl") {
            return Err(invalid("target block is not a Word table"));
        }
        let mut r_seen = 0usize;
        let mut target_tr = None;
        for c in &mut tbl.children {
            if c.as_element().is_some_and(|e| e.is("w", "tr")) {
                if r_seen == row_index {
                    target_tr = c.as_element_mut();
                    break;
                }
                r_seen += 1;
            }
        }
        let tr = target_tr.ok_or_else(|| invalid("table row index out of range"))?;
        let mut c_seen = 0usize;
        let mut target_tc = None;
        for c in &mut tr.children {
            if c.as_element().is_some_and(|e| e.is("w", "tc")) {
                if c_seen == col_index {
                    target_tc = c.as_element_mut();
                    break;
                }
                c_seen += 1;
            }
        }
        let tc = target_tc.ok_or_else(|| invalid("table column index out of range"))?;
        let tc_pr = tc.child("w", "tcPr").cloned();
        let mut existing_ppr = tc
            .child("w", "p")
            .and_then(|p| p.child("w", "pPr"))
            .cloned();
        if let Some(jc) = alignment {
            let val = match jc {
                "justify" | "both" => "both",
                other => other,
            };
            let props = existing_ppr.get_or_insert_with(|| Element::word("pPr"));
            props
                .children
                .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "jc")));
            props.push(Element::word("jc").with_attr("w:val", val));
        }
        let mut new_p = Element::word("p");
        if let Some(ppr) = existing_ppr {
            new_p.push(ppr);
        }
        for spec in runs {
            new_p.push(spec.to_element());
        }
        tc.children.clear();
        if let Some(pr) = tc_pr {
            tc.push(pr);
        }
        tc.push(new_p);
        Ok(())
    }

    /// Insert a styled paragraph at `at_block` (or end of body).
    pub fn insert_paragraph(
        &mut self,
        at_block: Option<usize>,
        runs: &[RunSpec],
        alignment: Option<&str>,
        heading_level: Option<u8>,
    ) -> io::Result<()> {
        let p = build_paragraph(runs, alignment, heading_level);
        match at_block {
            Some(i) => self.insert_block_at(i, p),
            None => self.insert_block(p),
        }
    }

    /// Insert a manual page break paragraph at `at_block` (or end of body).
    pub fn insert_page_break(&mut self, at_block: Option<usize>) -> io::Result<()> {
        let br = Element::word("p")
            .with(Element::word("r").with(Element::word("br").with_attr("w:type", "page")));
        match at_block {
            Some(i) => self.insert_block_at(i, br),
            None => self.insert_block(br),
        }
    }

    /// Insert a bordered table at `at_block` (or end of body).
    pub fn insert_table(
        &mut self,
        at_block: Option<usize>,
        rows: &[Vec<String>],
        column_widths_twips: Option<&[i64]>,
    ) -> io::Result<()> {
        let tbl = build_table(rows, column_widths_twips, Some("EEF2F6"));
        match at_block {
            Some(i) => self.insert_block_at(i, tbl),
            None => self.insert_block(tbl),
        }
    }

    /// Insert a display paragraph containing an OMath `<m:oMath>` or `<m:oMathPara>` fragment.
    pub fn insert_omath(&mut self, at_block: Option<usize>, omath_xml: &str) -> io::Result<()> {
        let wrapped = format!("<w:p xmlns:w=\"{WORD}\" xmlns:m=\"{MATH}\">{omath_xml}</w:p>");
        let mut budget = 10_000usize;
        let (p, _) = tree::parse(&wrapped, 64, &mut budget)?;
        match at_block {
            Some(i) => self.insert_block_at(i, p),
            None => self.insert_block(p),
        }
    }

    /// Embed a PNG/JPEG image part and insert an inline DrawingML picture paragraph.
    pub fn insert_inline_picture(
        &mut self,
        at_block: Option<usize>,
        path: &str,
        mime: &str,
        bytes: Vec<u8>,
        width_emu: i64,
        height_emu: i64,
    ) -> io::Result<String> {
        let rid = self.add_image(path, mime, bytes)?;
        let cx = width_emu.max(91_440);
        let cy = height_emu.max(91_440);
        let doc_id = (self.additions.len() + 1) as u32;
        let xml = format!(
            "<w:p xmlns:w=\"{WORD}\" xmlns:r=\"{REL}\" xmlns:wp=\"{WPD}\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{doc_id}\" name=\"Picture {doc_id}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{doc_id}\" name=\"Picture {doc_id}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
        );
        let mut budget = 10_000usize;
        let (p, _) = tree::parse(&xml, 64, &mut budget)?;
        match at_block {
            Some(i) => self.insert_block_at(i, p)?,
            None => self.insert_block(p)?,
        }
        Ok(rid)
    }

    /// Update final section page margins (`[top, right, bottom, left]` in twips) and/or orientation.
    pub fn set_page_layout(
        &mut self,
        margins_twips: Option<[i64; 4]>,
        landscape: Option<bool>,
    ) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let current = self
            .body()
            .child("w", "sectPr")
            .map(Section::read)
            .transpose()?
            .unwrap_or_default();
        let mut sec = current;
        if let Some([t, r, b, l]) = margins_twips {
            sec.set_authoring_margins([Twips(t), Twips(r), Twips(b), Twips(l)]);
        }
        if let Some(is_land) = landscape {
            let w = sec.width.map(|v| v.0).unwrap_or(11906);
            let h = sec.height.map(|v| v.0).unwrap_or(16838);
            let (short, long) = (w.min(h), w.max(h));
            if is_land {
                sec.width = Some(Twips(long));
                sec.height = Some(Twips(short));
                sec.orientation = Some("landscape".into());
            } else {
                sec.width = Some(Twips(short));
                sec.height = Some(Twips(long));
                sec.orientation = None;
            }
        }
        let updated = sec.element();
        let body = self.body_mut();
        if let Some(pos) = body
            .children
            .iter()
            .position(|c| c.as_element().is_some_and(|e| e.is("w", "sectPr")))
        {
            body.children[pos] = Content::Element(updated);
        } else {
            body.children.push(Content::Element(updated));
        }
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

#[cfg(test)]
mod edit_tests {
    use super::*;
    use crate::opc::Limits;
    use std::io::Cursor;

    #[test]
    fn incremental_word_editing_runs_tables_media_omath_and_page_layout() -> io::Result<()> {
        let mut doc = Document::new();
        doc.replace_paragraph_runs(
            0,
            &[
                RunSpec::plain("前缀 "),
                RunSpec {
                    text: "加粗红字".into(),
                    bold: true,
                    underline: true,
                    color: Some("#C83E37".into()),
                    size_half_points: Some(28),
                    ..Default::default()
                },
            ],
            Some("center"),
        )?;
        doc.insert_table(
            None,
            &[
                vec!["名称".into(), "数值".into()],
                vec!["收入".into(), "100".into()],
            ],
            Some(&[3000, 3000]),
        )?;
        doc.update_table_cell_text(1, 1, 1, "200")?;
        doc.insert_page_break(None)?;
        doc.insert_omath(None, "<m:oMath><m:r><m:t>x+1</m:t></m:r></m:oMath>")?;
        doc.set_page_layout(Some([1440, 1440, 1440, 1440]), Some(true))?;
        assert_eq!(doc.body_block_count(), 4);

        let mut bytes = Vec::new();
        doc.write_new(&mut bytes)?;
        let mut pkg = Package::open(Cursor::new(bytes), Limits::default())?;
        let reopened = Document::read(&mut pkg)?;
        let tbl = reopened
            .body()
            .children_named("w", "tbl")
            .next()
            .expect("table persisted");
        let parsed = reopened.parse_table(tbl)?;
        assert_eq!(parsed.rows[1].cells[1].text, "200");
        let secs = reopened.sections()?;
        assert_eq!(secs[0].orientation.as_deref(), Some("landscape"));
        Ok(())
    }
}
