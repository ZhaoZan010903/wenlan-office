//! Native DrawingML charts, worksheet-backed PivotTables and Office 2010 slicers.
mod chart;
mod pivot;
mod read;
mod slicer;

use crate::opc::{Package, Parts};
use crate::xlsx::{
    Cell, Worksheet,
    xml::{Cursor, HEADER, MAIN, Node, REL, Token, bad, esc, rect, reference, val},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Seek},
};
use wenlan_calc::{
    GridRead, Rect, Scalar,
    pivot::{Layout, Member, Pivot, PivotReport, Slicer, Summary},
};
use wenlan_model::{id::SheetId, sheet::Address};

const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
const SHAPE: &str = "http://schemas.microsoft.com/office/drawing/2010/slicer";
const MSREL: &str = "http://schemas.microsoft.com/office/2007/relationships";
const KNOWN: &[&str] = &[
    MAIN,
    DRAW,
    CHART,
    XDR,
    X14,
    SHAPE,
    "http://schemas.openxmlformats.org/markup-compatibility/2006",
];
const SS_MIME: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const MAX_CACHE_VALUES: u64 = 16_777_216;
const MAX_METADATA_NODES: usize = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    pub col: u32,
    pub col_offset: u32,
    pub row: u32,
    pub row_offset: u32,
}
impl Marker {
    pub fn cell(row: u32, col: u32) -> Self {
        Self {
            col,
            row,
            col_offset: 0,
            row_offset: 0,
        }
    }
    fn xml(self, tag: &str) -> String {
        format!(
            "<xdr:{tag}><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:{tag}>",
            self.col, self.col_offset, self.row, self.row_offset
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TwoCell {
        from: Marker,
        to: Marker,
    },
    OneCell {
        from: Marker,
        width: u64,
        height: u64,
    },
    Absolute {
        x: i64,
        y: i64,
        width: u64,
        height: u64,
    },
}
impl Default for Anchor {
    fn default() -> Self {
        Self::TwoCell {
            from: Marker::cell(1, 5),
            to: Marker::cell(16, 14),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    Column,
    Bar,
    Line,
    Pie,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ChartSeries {
    pub title: String,
    pub title_ref: Option<String>,
    pub category_ref: String,
    pub value_ref: String,
    pub color: Option<[u8; 3]>,
    pub categories: BTreeMap<u32, String>,
    pub values: BTreeMap<u32, f64>,
    pub point_count: u32,
}
#[derive(Clone, Debug)]
pub struct Chart {
    pub sheet: SheetId,
    pub kind: ChartKind,
    pub title: String,
    pub anchor: Anchor,
    pub series: Vec<ChartSeries>,
}
#[derive(Clone, Debug)]
pub struct SlicerView {
    pub field: u32,
    pub name: String,
    pub cache_name: String,
    pub caption: String,
    pub columns: u32,
    pub row_height: u32,
    pub style: Option<String>,
    pub anchor: Anchor,
}
#[derive(Clone, Debug)]
pub struct PivotTable {
    pub sheet: SheetId,
    pub name: String,
    pub range: Rect,
    pub definition: Pivot,
    pub slicer_views: Vec<SlicerView>,
    /// Actual records in an imported cache. Newly constructed tables recalculate this when written.
    pub cached_records: u32,
}
#[derive(Clone, Default, Debug)]
pub struct Objects {
    pub charts: Vec<Chart>,
    pub pivots: Vec<PivotTable>,
    pub unsupported: Vec<String>,
}
#[derive(Debug, Default)]
pub struct ObjectMarkup {
    pub workbook: String,
    pub defined_names: String,
    pub sheets: BTreeMap<String, String>,
    pub sheet_extensions: BTreeMap<String, String>,
}

fn required_sheet(sheets: &[Worksheet], id: SheetId) -> io::Result<&Worksheet> {
    sheets
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| bad("object references a missing sheet"))
}
struct Values<'a>(&'a Worksheet);
impl GridRead for Values<'_> {
    fn cell(&self, id: SheetId, r: u32, c: u32) -> Scalar {
        if id != self.0.id {
            return Scalar::Blank;
        }
        self.0
            .cells
            .get(&(r, c))
            .map(|v| v.value.clone())
            .unwrap_or(Scalar::Blank)
    }
    fn visit(&self, id: SheetId, area: Rect, visitor: &mut dyn FnMut(u32, u32, Scalar)) {
        if id != self.0.id {
            return;
        }
        for (&(r, c), cell) in self.0.cells.range((area.top, 0)..=(area.bottom, u32::MAX)) {
            if area.contains(r, c) {
                visitor(r, c, cell.value.clone())
            }
        }
    }
}

impl Objects {
    /// A pivot's source must remain available for Excel and local cache refresh.
    pub fn check_remove_sheet(&self, id: SheetId) -> io::Result<()> {
        if self
            .pivots
            .iter()
            .any(|p| p.definition.source_sheet == id && p.sheet != id)
        {
            return Err(bad("worksheet is used as a pivot data source"));
        }
        Ok(())
    }
    /// Merge native objects after sheets are assigned fresh local identities and names.
    pub fn append(
        &mut self,
        mut other: Self,
        ids: &BTreeMap<SheetId, SheetId>,
        names: &BTreeMap<String, String>,
    ) -> io::Result<()> {
        if !other.unsupported.is_empty() {
            return Err(bad(
                "unsupported imported drawing or pivot requires original package",
            ));
        }
        let remap = |id: SheetId| {
            ids.get(&id)
                .copied()
                .ok_or_else(|| bad("object refers to an unimported sheet"))
        };
        let rename = |reference: &mut String| -> io::Result<()> {
            let (sheet, area) = reference
                .rsplit_once('!')
                .ok_or_else(|| bad("unsupported non-worksheet chart reference"))?;
            let sheet = sheet
                .strip_prefix('\'')
                .and_then(|v| v.strip_suffix('\''))
                .unwrap_or(sheet)
                .replace("''", "'");
            if let Some(new) = names
                .iter()
                .find(|(old, _)| old.eq_ignore_ascii_case(&sheet))
                .map(|(_, n)| n)
            {
                *reference = format!("'{}'!{area}", new.replace('\'', "''"))
            }
            Ok(())
        };
        for c in &mut other.charts {
            c.sheet = remap(c.sheet)?;
            for s in &mut c.series {
                rename(&mut s.category_ref)?;
                rename(&mut s.value_ref)?;
                if let Some(f) = &mut s.title_ref {
                    rename(f)?
                }
            }
        }
        let mut pivot_names = self
            .pivots
            .iter()
            .map(|p| p.name.to_lowercase())
            .collect::<BTreeSet<_>>();
        let mut view_names = self
            .pivots
            .iter()
            .flat_map(|p| {
                p.slicer_views
                    .iter()
                    .flat_map(|v| [v.name.to_lowercase(), v.cache_name.to_lowercase()])
            })
            .collect::<BTreeSet<_>>();
        fn unique(name: &mut String, seen: &mut BTreeSet<String>) {
            let base = name.clone();
            let mut n = 1;
            while !seen.insert(name.to_lowercase()) {
                n += 1;
                *name = format!("{base}_{n}")
            }
        }
        for t in &mut other.pivots {
            t.sheet = remap(t.sheet)?;
            t.definition.source_sheet = remap(t.definition.source_sheet)?;
            t.definition.binding = None;
            unique(&mut t.name, &mut pivot_names);
            for v in &mut t.slicer_views {
                unique(&mut v.name, &mut view_names);
                unique(&mut v.cache_name, &mut view_names)
            }
        }
        self.charts.append(&mut other.charts);
        self.pivots.append(&mut other.pivots);
        Ok(())
    }
    pub fn read<R: Read + Seek>(
        pkg: &mut Package<R>,
        book_part: &str,
        sheets: &[Worksheet],
    ) -> io::Result<Self> {
        read::objects(pkg, book_part, sheets)
    }
    pub fn write(
        &self,
        parts: &mut Parts,
        book_part: &str,
        sheets: &[Worksheet],
    ) -> io::Result<ObjectMarkup> {
        if !self.unsupported.is_empty() {
            return Err(bad(
                "unsupported native objects require preserved-package output",
            ));
        }
        let mut out = ObjectMarkup::default();
        let mut drawings: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut caches = String::new();
        let mut slicer_links = String::new();
        let mut reports = BTreeSet::new();
        let mut slicer_names = BTreeSet::new();
        let mut slicer_lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (index, p) in self.pivots.iter().enumerate() {
            let n = index + 1;
            if p.name.is_empty() || !reports.insert(p.name.to_lowercase()) {
                return Err(bad("duplicate or empty pivot name"));
            }
            let dest = required_sheet(sheets, p.sheet)?;
            let ord = sheets.iter().position(|s| s.id == p.sheet).unwrap_or(0) + 1;
            let source = required_sheet(sheets, p.definition.source_sheet)?;
            let written = pivot::write(parts, book_part, source, dest, p, n)?;
            caches.push_str(&format!(
                r#"<pivotCache cacheId="{n}" r:id="rIdPivotCache{n}"/>"#
            ));
            for (i, s) in written.slicers.iter().enumerate() {
                let view = p
                    .slicer_views
                    .iter()
                    .find(|v| v.field == s.field)
                    .cloned()
                    .unwrap_or_else(|| {
                        SlicerView::new(s.field, n, i, &written.headers[s.field as usize])
                    });
                if !slicer_names.insert(view.name.to_lowercase())
                    || !slicer_names.insert(view.cache_name.to_lowercase())
                {
                    return Err(bad("duplicate slicer or cache name"));
                }
                slicer::write(
                    parts,
                    book_part,
                    p,
                    ord,
                    n,
                    i,
                    &view,
                    s,
                    &written.members[s.field as usize],
                    &written.headers[s.field as usize],
                )?;
                out.defined_names.push_str(&format!(
                    r##"<definedName name="{}">#N/A</definedName>"##,
                    esc(&view.cache_name)
                ));
                slicer_links.push_str(&format!(
                    r#"<x14:slicerCache r:id="rIdSlicerCache{n}_{}"/>"#,
                    i + 1
                ));
                slicer_lists
                    .entry(dest.part.clone())
                    .or_default()
                    .push(view.xml());
                let shapes = drawings.entry(dest.part.clone()).or_default();
                shapes.push(view.shape(shapes.len() + 1));
            }
        }
        if !caches.is_empty() {
            out.workbook = format!("<pivotCaches>{caches}</pivotCaches>")
        }
        if !slicer_links.is_empty() {
            out.workbook.push_str(&slicer::extension(
                "{BBE1A952-AA13-448e-AADC-164F8A28A991}",
                "slicerCaches",
                &slicer_links,
            ))
        }
        for (i, (sheet, slicers)) in slicer_lists.iter().enumerate() {
            let path = format!("xl/slicers/slicer{}.xml", i + 1);
            write_part(
                parts,
                &path,
                "application/vnd.ms-excel.slicer+xml",
                format!(
                    r#"{HEADER}<slicers xmlns="{X14}">{}</slicers>"#,
                    slicers.join("")
                ),
            )?;
            parts.rel(sheet, "rIdSlicerList", &format!("{MSREL}/slicer"), &path)?;
            out.sheet_extensions.insert(
                sheet.clone(),
                slicer::extension(
                    "{A8765BA9-456A-4dab-B4F3-ACF838C121DE}",
                    "slicerList",
                    r#"<x14:slicer r:id="rIdSlicerList"/>"#,
                ),
            );
        }
        for (i, c) in self.charts.iter().enumerate() {
            let ws = required_sheet(sheets, c.sheet)?;
            let draw = draw_path(sheets, c.sheet)?;
            let shapes = drawings.entry(ws.part.clone()).or_default();
            let n = i + 1;
            let part = format!("xl/charts/chart{n}.xml");
            let mut chart = c.clone();
            chart.refresh(sheets)?;
            parts.content_type(
                &part,
                "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
            )?;
            parts.stream(&part, |out| chart.write_xml(out))?;
            parts.rel(
                &draw,
                &format!("rIdChart{n}"),
                &format!("{REL}/chart"),
                &part,
            )?;
            shapes.push(c.shape(n, shapes.len() + 1));
        }
        for (sheet, shapes) in drawings {
            let id = sheets
                .iter()
                .find(|s| s.part == sheet)
                .ok_or_else(|| bad("missing drawing owner"))?
                .id;
            let draw = draw_path(sheets, id)?;
            write_part(
                parts,
                &draw,
                "application/vnd.openxmlformats-officedocument.drawing+xml",
                format!(
                    r#"{HEADER}<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{DRAW}" xmlns:r="{REL}">{}</xdr:wsDr>"#,
                    shapes.join("")
                ),
            )?;
            parts.rel(&sheet, "rIdDrawing", &format!("{REL}/drawing"), &draw)?;
            out.sheets
                .insert(sheet, r#"<drawing r:id="rIdDrawing"/>"#.into());
        }
        Ok(out)
    }
}
fn draw_path(sheets: &[Worksheet], sheet: SheetId) -> io::Result<String> {
    let i = sheets
        .iter()
        .position(|s| s.id == sheet)
        .ok_or_else(|| bad("unbound drawing"))?;
    Ok(format!("xl/drawings/drawing{}.xml", i + 1))
}
fn write_part(parts: &mut Parts, path: &str, mime: &str, xml: String) -> io::Result<()> {
    parts.content_type(path, mime)?;
    parts.put(path, xml.into_bytes())
}
fn graphic(id: usize, name: &str, uri: &str, content: &str) -> String {
    format!(
        r#"<xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="{id}" name="{}"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="{uri}">{content}</a:graphicData></a:graphic></xdr:graphicFrame>"#,
        esc(name)
    )
}
fn anchor_xml(anchor: Anchor, content: &str) -> String {
    match anchor {
        Anchor::TwoCell { from, to } => format!(
            r#"<xdr:twoCellAnchor editAs="oneCell">{}{}{content}<xdr:clientData/></xdr:twoCellAnchor>"#,
            from.xml("from"),
            to.xml("to")
        ),
        Anchor::OneCell {
            from,
            width,
            height,
        } => format!(
            r#"<xdr:oneCellAnchor>{}<xdr:ext cx="{width}" cy="{height}"/>{content}<xdr:clientData/></xdr:oneCellAnchor>"#,
            from.xml("from")
        ),
        Anchor::Absolute {
            x,
            y,
            width,
            height,
        } => format!(
            r#"<xdr:absoluteAnchor><xdr:pos x="{x}" y="{y}"/><xdr:ext cx="{width}" cy="{height}"/>{content}<xdr:clientData/></xdr:absoluteAnchor>"#
        ),
    }
}
fn descendants<'a>(n: &'a Node, tag: &str) -> Vec<&'a Node> {
    let mut out = Vec::new();
    let mut stack = vec![n];
    while let Some(el) = stack.pop() {
        if el.tag == tag {
            out.push(el)
        }
        stack.extend(el.children.iter().rev())
    }
    out
}
fn doc<R: Read>(r: R, tag: &str) -> io::Result<Node> {
    let mut c = Cursor::with_namespaces(r, KNOWN);
    let root = c.root(tag)?;
    let mut nodes = vec![root];
    let mut count = 1;
    loop {
        match c.next()? {
            Token::Start(n) => {
                count += 1;
                if count > MAX_METADATA_NODES {
                    return Err(bad("object metadata exceeds node limit"));
                }
                nodes.push(n)
            }
            Token::Text(t) => nodes
                .last_mut()
                .ok_or_else(|| bad("unbalanced metadata"))?
                .text
                .push_str(&t),
            Token::End(_) => {
                let n = nodes.pop().ok_or_else(|| bad("unbalanced metadata"))?;
                if let Some(p) = nodes.last_mut() {
                    p.children.push(n)
                } else {
                    return Ok(n);
                }
            }
            Token::Eof => return Err(bad("truncated object metadata")),
        }
    }
}
