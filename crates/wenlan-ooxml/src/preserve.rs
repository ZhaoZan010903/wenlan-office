//! Worksheet constant patches anchored to a digest of the immutable original package.
use crate::{
    opc::{Package, Parts},
    vba::Project,
};
use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, Write},
};
pub(crate) mod wire;
pub(crate) mod worksheet;
pub(crate) mod xml;
use worksheet::{Point, Region};
use xml::{Edit, insert, relation_kind, tag_edit, visit};

fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Blank,
    Number(f64),
    Bool(bool),
    Text(String),
}
#[derive(Debug, Clone, PartialEq)]
pub struct CellEdit {
    pub sheet: String,
    pub address: String,
    pub value: Constant,
}
fn workbook<R: Read + Seek>(pkg: &Package<R>) -> io::Result<String> {
    let mut iter = pkg
        .relationships("")
        .iter()
        .filter(|r| !r.external && relation_kind(&r.kind, "officeDocument"));
    let s = &iter
        .next()
        .ok_or_else(|| invalid("missing original workbook"))?
        .target;
    if iter.next().is_some() {
        return Err(invalid("ambiguous workbook relationship"));
    }
    Ok(s.clone())
}
pub fn vba_project<R: Read + Seek>(pkg: &mut Package<R>) -> io::Result<Option<Project>> {
    let book = workbook(pkg)?;
    let mut iter = pkg
        .relationships(&book)
        .iter()
        .filter(|r| r.kind == "http://schemas.microsoft.com/office/2006/relationships/vbaProject");
    let Some(rel) = iter.next() else {
        return Ok(None);
    };
    if rel.external || iter.next().is_some() {
        return Err(invalid("invalid VBA project relationship"));
    }
    let p = rel.target.clone();
    let mut file = tempfile::tempfile()?;
    if io::copy(
        &mut pkg.part(&p)?.take(crate::vba::PROJECT_LIMIT + 1),
        &mut file,
    )? > crate::vba::PROJECT_LIMIT
    {
        return Err(invalid("oversize VBA project"));
    }
    Project::read(file).map(Some)
}
fn workbook_parts(
    links: &BTreeMap<String, Option<String>>,
    source: impl Read,
) -> io::Result<(BTreeMap<String, String>, Vec<Edit>)> {
    let mut sheets = BTreeMap::new();
    let mut recalc = None;
    let mut before = None;
    let mut root_end = None;
    let mut root_name = String::new();
    visit(source, |open, path| {
        let n = path.last().ok_or_else(|| invalid("missing XML element"))?;
        if path.len() == 1 {
            if !n.is("workbook") || n.empty {
                return Err(invalid("expected a spreadsheet workbook"));
            }
            root_name = n.qualify("calcPr");
            if !open {
                root_end = Some(n.end_start);
            }
        }
        if open && path.len() == 3 && path[1].is("sheets") && n.is("sheet") {
            let name = n
                .attr("name")
                .ok_or_else(|| invalid("missing sheet name"))?
                .to_lowercase();
            let id = n
                .rid
                .as_deref()
                .ok_or_else(|| invalid("missing worksheet relationship id"))?;
            let part = links
                .get(id)
                .ok_or_else(|| invalid("missing sheet relationship"))?;
            if let Some(part) = part
                && sheets.insert(name, part.clone()).is_some()
            {
                return Err(invalid("ambiguous sheet name for original-package edit"));
            }
        }
        if open && path.len() == 2 && n.main {
            if n.is("calcPr") {
                if recalc.is_some() {
                    return Err(invalid("duplicate calcPr"));
                }
                let data = tag_edit(
                    n.raw.as_bytes(),
                    &[
                        ("fullCalcOnLoad", Some("1")),
                        ("forceFullCalc", Some("1")),
                        ("calcCompleted", Some("0")),
                    ],
                )?;
                recalc = Some(Edit {
                    range: n.start..n.opened,
                    data,
                });
            }
            if matches!(
                n.local.as_str(),
                "oleSize"
                    | "customWorkbookViews"
                    | "pivotCaches"
                    | "smartTagPr"
                    | "smartTagTypes"
                    | "webPublishing"
                    | "fileRecoveryPr"
                    | "webPublishObjects"
                    | "extLst"
            ) {
                before.get_or_insert(n.start);
            }
        }
        Ok(())
    })?;
    let mut edits = Vec::new();
    if let Some(e) = recalc {
        edits.push(e)
    } else {
        let at = before
            .or(root_end)
            .ok_or_else(|| invalid("unclosed workbook"))?;
        insert(
            &mut edits,
            at,
            format!("<{root_name} fullCalcOnLoad=\"1\" forceFullCalc=\"1\" calcCompleted=\"0\"/>"),
        );
    }
    Ok((sheets, edits))
}
pub(crate) fn reserved<R: Read + Seek>(
    pkg: &mut Package<R>,
    part: &str,
) -> io::Result<Vec<Region>> {
    let parts = pkg
        .relationships(part)
        .iter()
        .filter_map(|r| {
            let pivot = relation_kind(&r.kind, "pivotTable");
            (pivot || relation_kind(&r.kind, "table"))
                .then(|| (r.target.to_owned(), r.external, pivot))
        })
        .collect::<Vec<_>>();
    let mut areas = Vec::new();
    for (target, external, pivot) in parts {
        if external {
            return Err(invalid("external pivot or table definition"));
        }
        let mut location = false;
        let mut table = None;
        let mut column_count = 0;
        visit(pkg.part(&target)?, |open, path| {
            let n = path.last().ok_or_else(|| invalid("missing XML element"))?;
            if !open {
                return Ok(());
            }
            if pivot && path.len() == 2 && path[0].is("pivotTableDefinition") && n.is("location") {
                areas.push(Region::parse(
                    n.attr("ref")
                        .ok_or_else(|| invalid("missing pivot range"))?,
                )?);
                location = true;
            } else if !pivot && path.len() == 1 && n.is("table") {
                let area = Region::parse(
                    n.attr("ref")
                        .ok_or_else(|| invalid("missing table range"))?,
                )?;
                let headers = n
                    .attr("headerRowCount")
                    .unwrap_or("1")
                    .parse::<u32>()
                    .map_err(|_| invalid("invalid table headers"))?;
                let totals = n
                    .attr("totalsRowCount")
                    .unwrap_or("0")
                    .parse::<u32>()
                    .map_err(|_| invalid("invalid table totals"))?;
                if headers.saturating_add(totals) > area.last.0 - area.first.0 + 1 {
                    return Err(invalid("table header/total exceeds referenced rows"));
                }
                if headers > 0 {
                    areas.push(Region {
                        last: Point(area.first.0 + headers - 1, area.last.1),
                        ..area
                    });
                }
                if totals > 0 {
                    areas.push(Region {
                        first: Point(area.last.0 + 1 - totals, area.first.1),
                        ..area
                    });
                }
                table = Some(area);
                location = true;
            } else if let Some(area) = table {
                if path.len() == 3 && path[1].is("tableColumns") && n.is("tableColumn") {
                    column_count += 1;
                    if column_count > area.last.1 - area.first.1 + 1 {
                        return Err(invalid("table column count exceeds range"));
                    }
                }
                if path.len() == 4
                    && path[1].is("tableColumns")
                    && path[2].is("tableColumn")
                    && n.is("calculatedColumnFormula")
                {
                    let col = area.first.1 + column_count - 1;
                    areas.push(Region {
                        first: Point(area.first.0, col),
                        last: Point(area.last.0, col),
                    });
                }
            }
            Ok(())
        })?;
        if !location {
            return Err(invalid("missing table or pivot result area"));
        }
    }
    Ok(areas)
}
/// Write a validated new package. The caller supplies the SHA-256 recorded when
/// the file was bound. Formula calculation is invalidated at workbook scope.
pub fn patch_constants<R: Read + Seek, W: Write>(
    pkg: &mut Package<R>,
    expected_sha256: [u8; 32],
    changes: &[CellEdit],
    out: W,
) -> io::Result<()> {
    if pkg.digest() != expected_sha256 {
        return Err(invalid("original workbook SHA-256 mismatch"));
    }
    if changes.is_empty() {
        return pkg.copy_original(out);
    }
    if pkg.is_signed() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "signed workbook is read-only",
        ));
    }
    let book = workbook(pkg)?;
    let links = pkg
        .relationships(&book)
        .iter()
        .map(|r| {
            (
                r.id.clone(),
                (!r.external && relation_kind(&r.kind, "worksheet")).then(|| r.target.clone()),
            )
        })
        .collect();
    let (sheets, wb_changes) = workbook_parts(&links, pkg.part(&book)?)?;
    let mut grouped = BTreeMap::<String, BTreeMap<Point, &Constant>>::new();
    for change in changes {
        let part = sheets
            .get(&change.sheet.to_lowercase())
            .ok_or_else(|| invalid("sheet missing from original workbook"))?;
        let cell = Point::parse(&change.address)?;
        change.value.validate()?;
        if grouped
            .entry(part.clone())
            .or_default()
            .insert(cell, &change.value)
            .is_some()
        {
            return Err(invalid("duplicate cell edit"));
        }
    }
    let mut parts = Parts::default();
    for (part, changes) in grouped {
        let reserved = reserved(pkg, &part)?;
        let delta = worksheet::patch(pkg.part(&part)?, changes, reserved)?;
        parts.stream(&part, |w| xml::emit(delta, pkg.part(&part)?, w))?;
    }
    parts.stream(&book, |w| xml::emit(wb_changes, pkg.part(&book)?, w))?;
    pkg.rewrite(parts, out)
}
impl Constant {
    fn validate(&self) -> io::Result<()> {
        match self {
            Self::Number(x) if !x.is_finite() => Err(invalid("non-finite worksheet constant")),
            Self::Text(s)
                if s.encode_utf16().count() > 32767
                    || s.chars().any(|c| {
                        c < ' ' && !matches!(c, '\n' | '\r' | '\t')
                            || matches!(c, '\u{fffe}' | '\u{ffff}')
                    }) =>
            {
                Err(invalid("invalid worksheet text"))
            }
            _ => Ok(()),
        }
    }
    fn ty(&self) -> Option<&'static str> {
        match self {
            Self::Bool(_) => Some("b"),
            Self::Text(_) => Some("inlineStr"),
            _ => None,
        }
    }
    fn body(&self, n: &xml::Node) -> String {
        let tag = n.qualify("v");
        match self {
            Self::Number(v) => format!("<{tag}>{v}</{tag}>"),
            Self::Bool(b) => format!("<{tag}>{}</{tag}>", u8::from(*b)),
            Self::Blank => String::new(),
            Self::Text(text) => {
                let tag = n.qualify("is");
                let t = n.qualify("t");
                let escaped = quick_xml::escape::escape(text).replace('\r', "&#13;");
                format!("<{tag}><{t} xml:space=\"preserve\">{escaped}</{t}></{tag}>")
            }
        }
    }
}
