use super::*;

pub(super) const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
pub(super) const XM: &str = "http://schemas.microsoft.com/office/excel/2006/main";
pub(super) const FILTER_NS: &str = "urn:wenlan:spreadsheet:manual-filter-rows:1";
const SPARK_EXT: &str = "{05C60535-1F16-4fd2-B633-F4F36F0B64E0}";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SparklineKind {
    Line,
    Column,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sparkline {
    pub kind: SparklineKind,
    /// Source formula including the (possibly quoted) sheet name.
    pub source: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SheetProtection {
    #[default]
    Off,
    Simple,
    /// Preserve all imported policy and credential attributes.
    External(BTreeMap<String, String>),
}
pub(super) fn protection(n: &Node) -> SheetProtection {
    if n.attrs.len() == 1 && yes(n.a("sheet")) {
        SheetProtection::Simple
    } else {
        SheetProtection::External(n.attrs.clone())
    }
}
impl SheetProtection {
    pub(super) fn write(&self, w: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Off => Ok(()),
            Self::Simple => write!(w, r#"<sheetProtection sheet="1"/>"#),
            Self::External(attrs) => {
                write!(w, "<sheetProtection")?;
                for (k, v) in attrs {
                    write!(w, r#" {k}="{}""#, esc(v))?;
                }
                write!(w, "/>")
            }
        }
    }
}
pub(super) fn read(node: &Node, sheet: &mut Worksheet) -> io::Result<()> {
    for rows in node
        .all("ext")
        .filter(|e| e.a("uri") == Some(FILTER_NS))
        .filter_map(|e| e.child("manualFilterRows"))
    {
        for row in rows.all("row") {
            let rank: u32 = val(row.req("r")?)?;
            if !(1..=MAX_ROWS).contains(&rank) {
                return Err(bad("invalid manually hidden row"));
            }
            sheet.filter_manual_rows.insert(rank - 1);
        }
    }
    for ext in node.all("ext").filter(|e| {
        e.a("uri")
            .is_some_and(|v| v.eq_ignore_ascii_case(SPARK_EXT))
    }) {
        for g in ext
            .child("sparklineGroups")
            .into_iter()
            .flat_map(|n| n.all("sparklineGroup"))
        {
            let kind = match g.a("type") {
                None | Some("line") => SparklineKind::Line,
                Some("column") => SparklineKind::Column,
                _ => continue,
            };
            for child in g
                .child("sparklines")
                .into_iter()
                .flat_map(|n| n.all("sparkline"))
            {
                if let (Some(f), Some(position)) = (child.child("f"), child.child("sqref")) {
                    sheet.sparklines.insert(
                        coord(position.text.trim())?,
                        Sparkline {
                            kind,
                            source: f.text.clone(),
                        },
                    );
                }
            }
        }
    }
    Ok(())
}
pub(super) fn write(w: &mut dyn Write, s: &Worksheet, extensions: &str) -> io::Result<()> {
    if s.sparklines.is_empty() && s.filter_manual_rows.is_empty() {
        return w.write_all(extensions.as_bytes());
    }
    if extensions.is_empty() {
        write!(w, "<extLst>")?
    } else {
        write!(
            w,
            "{}",
            extensions
                .strip_suffix("</extLst>")
                .ok_or_else(|| bad("malformed worksheet extensions"))?
        )?;
    }
    if !s.filter_manual_rows.is_empty() {
        write!(
            w,
            r#"<ext uri="{FILTER_NS}" xmlns:wl="{FILTER_NS}"><wl:manualFilterRows>"#
        )?;
        for &row in &s.filter_manual_rows {
            write!(w, r#"<wl:row r="{}"/>"#, row + 1)?;
        }
        write!(w, "</wl:manualFilterRows></ext>")?;
    }
    if s.sparklines.is_empty() {
        return write!(w, "</extLst>");
    }
    write!(
        w,
        r#"<ext uri="{SPARK_EXT}" xmlns:x14="{X14}" xmlns:xm="{XM}"><x14:sparklineGroups>"#
    )?;
    for (&(r, c), spark) in &s.sparklines {
        let kind = match spark.kind {
            SparklineKind::Line => "line",
            SparklineKind::Column => "column",
        };
        write!(
            w,
            r#"<x14:sparklineGroup type="{kind}" displayEmptyCellsAs="gap"><x14:colorSeries theme="4"/><x14:sparklines><x14:sparkline><xm:f>{}</xm:f><xm:sqref>{}</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup>"#,
            esc(&spark.source),
            address(r, c)?
        )?;
    }
    write!(w, "</x14:sparklineGroups></ext></extLst>")
}
