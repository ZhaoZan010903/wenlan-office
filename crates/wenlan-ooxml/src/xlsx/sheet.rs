#[path = "scales.rs"]
mod scales;
use super::strings::Strings;
use super::*;
mod extras;
mod tables;
mod writing;
pub use extras::{SheetProtection, Sparkline, SparklineKind};
pub use tables::{SheetLink, SheetTable};
pub(super) use tables::{read_relations, write_relations};
use wenlan_calc::print::{Order, Paper, Scale};
use wenlan_model::sheet::{MAX_COLUMNS, MAX_ROWS};
pub(super) use writing::write;
pub(super) fn strings(read: impl Read) -> io::Result<Strings> {
    let mut cur = Cursor::new(read);
    cur.root("sst")?;
    let mut strings = Strings::default();
    loop {
        match cur.next()? {
            Token::Start(n) if n.tag == "si" => strings.push(cur.node(n)?.rich())?,
            Token::Start(_) => cur.skip()?,
            Token::End(_) => return Ok(strings),
            Token::Eof => return Err(bad("incomplete SST")),
            _ => (),
        }
    }
}
pub(super) type SharedCopies = Vec<((u32, u32), (u32, u32))>;
pub(super) fn read(
    read: impl Read,
    s: &mut Worksheet,
    strings: &mut Strings,
    xf_count: usize,
    palette: &styles::Palette,
) -> io::Result<SharedCopies> {
    let mut copies = vec![];
    let mut cur = Cursor::with_namespaces(read, &[extras::X14, extras::XM, extras::FILTER_NS]);
    cur.root("worksheet")?;
    let mut fit = false;
    loop {
        match cur.next()? {
            Token::Start(n) => match n.tag.as_str() {
                "sheetData" => data(&mut cur, s, strings, xf_count, &mut copies)?,
                "sheetProtection" => {
                    s.protection = extras::protection(&n);
                    cur.skip()?;
                }
                "extLst" => extras::read(&cur.node(n)?, s)?,
                "sheetPr" => {
                    let n = cur.node(n)?;
                    fit = n
                        .child("pageSetUpPr")
                        .is_some_and(|a| yes(a.a("fitToPage")))
                }
                "sheetViews" => {
                    let n = cur.node(n)?;
                    if let Some(p) = n
                        .child("sheetView")
                        .and_then(|v| v.child("pane"))
                        .filter(|p| matches!(p.a("state"), Some("frozen" | "frozenSplit")))
                    {
                        s.pane = Some(FrozenPane {
                            rows: val(p.a("ySplit").unwrap_or("0"))?,
                            columns: val(p.a("xSplit").unwrap_or("0"))?,
                            top_left: p.a("topLeftCell").map(String::from),
                        })
                    }
                }
                "sheetFormatPr" => {
                    s.default_row_height = n.a("defaultRowHeight").map(val).transpose()?;
                    s.default_column_width = n.a("defaultColWidth").map(val).transpose()?;
                    cur.skip()?
                }
                "cols" => {
                    let n = cur.node(n)?;
                    for c in n.all("col") {
                        let first: u32 = val(c.req("min")?)?;
                        let last: u32 = val(c.req("max")?)?;
                        if first == 0 || first > last || last > MAX_COLUMNS {
                            return Err(bad("invalid column span"));
                        }
                        s.columns.push(ColumnLayout {
                            first: first - 1,
                            last: last - 1,
                            width: c.a("width").map(val).transpose()?,
                            hidden: yes(c.a("hidden")),
                            style: c.a("style").map(val).transpose()?,
                        });
                    }
                }
                "hyperlinks" => {
                    for h in cur.node(n)?.all("hyperlink") {
                        if let Ok(pos) = coord(h.req("ref")?) {
                            s.hyperlinks.insert(
                                pos,
                                SheetLink {
                                    rid: h.a("r:id").map(String::from),
                                    target: String::new(),
                                    location: h.a("location").map(String::from),
                                },
                            );
                        }
                    }
                }
                "mergeCells" => {
                    let n = cur.node(n)?;
                    for m in n.all("mergeCell") {
                        s.merges.push(rect(m.req("ref")?)?)
                    }
                }
                "dataValidations" => {
                    let n = cur.node(n)?;
                    for v in n.all("dataValidation") {
                        let ranges = ranges(v.req("sqref")?)?;
                        let key = ranges
                            .iter()
                            .copied()
                            .map(reference)
                            .collect::<io::Result<Vec<_>>>()?
                            .join(" ");
                        if yes(v.a("showErrorMessage"))
                            && v.a("errorStyle").unwrap_or("stop") == "stop"
                        {
                            s.validation_stops.insert(key.clone());
                        }
                        if yes(v.a("showInputMessage"))
                            && let Some(prompt) = v.a("prompt")
                        {
                            s.validation_prompts.insert(key, prompt.to_owned());
                        }
                        s.validations.push(Validation {
                            ranges,
                            kind: v.a("type").unwrap_or("none").into(),
                            operator: v.a("operator").map(String::from),
                            allow_blank: yes(v.a("allowBlank")),
                            formula1: v.child("formula1").map(|n| n.text.clone()),
                            formula2: v.child("formula2").map(|n| n.text.clone()),
                        });
                    }
                }
                "conditionalFormatting" => {
                    let n = cur.node(n)?;
                    let areas = ranges(n.req("sqref")?)?;
                    for rule in n.all("cfRule") {
                        if let Some(scale) = rule
                            .child("colorScale")
                            .and_then(|n| scales::parse(n, palette))
                        {
                            s.color_scales.insert(val(rule.req("priority")?)?, scale);
                        }
                        s.conditions.push(Conditional {
                            ranges: areas.clone(),
                            kind: rule.req("type")?.into(),
                            operator: rule.a("operator").map(String::from),
                            priority: val(rule.req("priority")?)?,
                            dxf: rule.a("dxfId").map(val).transpose()?,
                            formulas: rule.all("formula").map(|f| f.text.clone()).collect(),
                            stop_if_true: yes(rule.a("stopIfTrue")),
                        });
                    }
                }
                "autoFilter" => {
                    let n = cur.node(n)?;
                    let mut f = Filter {
                        area: rect(n.req("ref")?)?,
                        values: BTreeMap::new(),
                        blanks: BTreeSet::new(),
                    };
                    for c in n.all("filterColumn") {
                        let col = val(c.req("colId")?)?;
                        if let Some(v) = c.child("filters") {
                            if yes(v.a("blank")) {
                                f.blanks.insert(col);
                            }
                            f.values.insert(
                                col,
                                v.all("filter")
                                    .filter_map(|a| a.a("val").map(String::from))
                                    .collect(),
                            );
                        }
                    }
                    s.filter = Some(f)
                }
                "pageMargins" => {
                    let m = &mut s.print.margins_inches;
                    for (k, p) in [
                        ("top", &mut m.top),
                        ("bottom", &mut m.bottom),
                        ("left", &mut m.left),
                        ("right", &mut m.right),
                        ("header", &mut s.header_margin),
                        ("footer", &mut s.footer_margin),
                    ] {
                        if let Some(a) = n.a(k) {
                            *p = val(a)?
                        }
                    }
                    cur.skip()?
                }
                "printOptions" => {
                    s.print.show_axis_headers = yes(n.a("headings"));
                    s.print_gridlines = yes(n.a("gridLines"));
                    s.print.horizontal_center = yes(n.a("horizontalCentered"));
                    s.print.vertical_center = yes(n.a("verticalCentered"));
                    cur.skip()?
                }
                "pageSetup" => {
                    s.print.paper = match n.a("paperSize") {
                        Some("1") => Paper::Letter,
                        Some("5") => Paper::Legal,
                        Some("8") => Paper::A3,
                        Some("11") => Paper::A5,
                        _ => Paper::A4,
                    };
                    s.print.landscape = n.a("orientation") == Some("landscape");
                    s.first_page = n.a("firstPageNumber").map(val).transpose()?;
                    s.print.order = if n.a("pageOrder") == Some("overThenDown") {
                        Order::AcrossThenDown
                    } else {
                        Order::DownThenAcross
                    };
                    s.print.scale = if fit {
                        let pages = |key| -> io::Result<Option<u32>> {
                            Ok(Some(val(n.a(key).unwrap_or("1"))?).filter(|v| *v != 0))
                        };
                        Scale::Fit {
                            wide: pages("fitToWidth")?,
                            tall: pages("fitToHeight")?,
                        }
                    } else {
                        Scale::Percent(val(n.a("scale").unwrap_or("100"))?)
                    };
                    cur.skip()?
                }
                "rowBreaks" | "colBreaks" => {
                    let n = cur.node(n)?;
                    let target = if n.tag == "rowBreaks" {
                        &mut s.print.row_breaks
                    } else {
                        &mut s.print.column_breaks
                    };
                    for b in n.all("brk") {
                        target.push(val(b.req("id")?)?)
                    }
                }
                _ => cur.skip()?,
            },
            Token::End(_) => return Ok(copies),
            Token::Eof => return Err(bad("truncated worksheet")),
            _ => (),
        }
    }
}
fn ranges(s: &str) -> io::Result<Vec<Rect>> {
    let rs = s
        .split_whitespace()
        .map(rect)
        .collect::<io::Result<Vec<_>>>()?;
    if rs.is_empty() {
        return Err(bad("empty cell range list"));
    }
    Ok(rs)
}
fn data<R: Read>(
    cur: &mut Cursor<R>,
    s: &mut Worksheet,
    strings: &mut Strings,
    xf_count: usize,
    copies: &mut SharedCopies,
) -> io::Result<()> {
    let mut next_row = 0;
    let mut dynamic_ranges = Vec::new();
    let mut shared: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    let mut followers = Vec::new();
    loop {
        match cur.next()? {
            Token::Start(n) if n.tag == "row" => {
                let row = match n.a("r") {
                    Some(v) => val::<u32>(v)?
                        .checked_sub(1)
                        .ok_or_else(|| bad("invalid row"))?,
                    None => next_row,
                };
                if row >= MAX_ROWS {
                    return Err(bad("row out of bounds"));
                }
                next_row = row + 1;
                let layout = RowLayout {
                    height: n.a("ht").map(val).transpose()?,
                    hidden: yes(n.a("hidden")),
                    style: n.a("s").map(val).transpose()?,
                };
                if layout != RowLayout::default() {
                    s.rows.insert(row, layout);
                }
                let mut next_col = 0;
                loop {
                    match cur.next()? {
                        Token::Start(n) if n.tag == "c" => {
                            let n = cur.node(n)?;
                            let (r, c) = if let Some(a) = n.a("r") {
                                coord(a)?
                            } else {
                                (row, next_col)
                            };
                            if r != row || c >= MAX_COLUMNS {
                                return Err(bad("cell outside enclosing row"));
                            }
                            next_col = c + 1;
                            let style = val(n.a("s").unwrap_or("0"))?;
                            if style >= xf_count {
                                return Err(bad("invalid cell style index"));
                            }
                            let mut formula = None;
                            if let Some(f) = n.child("f") {
                                if f.a("t") == Some("array")
                                    && n.a("cm").is_some()
                                    && let Some(range) = f.a("ref")
                                    && super::book::dynamic::formula(&f.text).is_some()
                                {
                                    let a = rect(range)?;
                                    if (a.top, a.left) != (r, c) {
                                        return Err(bad("dynamic array master outside origin"));
                                    }
                                    dynamic_ranges.push(a);
                                }
                                if f.a("t") == Some("shared") {
                                    let i = val::<u32>(f.req("si")?)?;
                                    if f.text.is_empty() {
                                        followers.push((i, (r, c)));
                                    } else {
                                        let src = format!("={}", f.text);
                                        if shared.insert(i, (r, c)).is_some() {
                                            return Err(bad("duplicate shared formula master"));
                                        }
                                        formula = Some(src)
                                    }
                                } else {
                                    formula = Some(format!("={}", f.text));
                                }
                            }
                            let v = n.child("v").map(|x| x.text.as_str());
                            let value = match n.a("t").unwrap_or("n") {
                                "inlineStr" => {
                                    Scalar::Text(n.child("is").map(Node::rich).unwrap_or_default())
                                }
                                "s" => Scalar::Text(strings.get(val::<usize>(
                                    v.ok_or_else(|| bad("missing SST index"))?,
                                )?)?),
                                "str" | "d" => v.map_or(Scalar::Blank, |v| Scalar::Text(v.into())),
                                "b" => match v {
                                    Some("1" | "true") => Scalar::Boolean(true),
                                    Some("0" | "false") => Scalar::Boolean(false),
                                    None => Scalar::Blank,
                                    _ => return Err(bad("bad boolean cell")),
                                },
                                "e" => match v {
                                    None => Scalar::Blank,
                                    Some(l) => Scalar::Error(
                                        FormulaError::ALL
                                            .into_iter()
                                            .find(|x| x.label() == l)
                                            .ok_or_else(|| {
                                                bad(format!("unknown spreadsheet error {l}"))
                                            })?,
                                    ),
                                },
                                "n" => match v {
                                    Some(t) if !t.is_empty() => {
                                        let n: f64 = val(t)?;
                                        if !n.is_finite() {
                                            return Err(bad("non-finite number"));
                                        }
                                        Scalar::Number(n)
                                    }
                                    _ => Scalar::Blank,
                                },
                                t => return Err(bad(format!("unknown cell type {t}"))),
                            };
                            if s.cells
                                .insert(
                                    (r, c),
                                    Cell {
                                        value,
                                        formula,
                                        style,
                                    },
                                )
                                .is_some()
                            {
                                return Err(bad("duplicate cell coordinate"));
                            }
                        }
                        Token::Start(_) => cur.skip()?,
                        Token::End(_) => break,
                        Token::Eof => return Err(bad("truncated row")),
                        _ => (),
                    }
                }
            }
            Token::Start(_) => cur.skip()?,
            Token::End(_) => {
                if !dynamic_ranges.is_empty() {
                    super::book::dynamic::remove_cached_inputs(s, &dynamic_ranges)?;
                }
                for (id, target) in followers {
                    copies.push((
                        *shared
                            .get(&id)
                            .ok_or_else(|| bad("missing shared formula master"))?,
                        target,
                    ));
                }
                return Ok(());
            }
            Token::Eof => return Err(bad("truncated sheet data")),
            _ => (),
        }
    }
}
