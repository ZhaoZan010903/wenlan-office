use super::*;
use std::collections::BTreeSet;
use wenlan_calc::{
    FormulaBook, FormulaError, GridRead, Rect as Area, Scalar,
    axis::AxisIndex,
    print::{self, Band, Scale},
    style::{CellStyle, NumberFormat},
};
use wenlan_doc::{
    display::{self, PrintCell},
    shaping::{Shaper, TextStyle},
};
use wenlan_model::drawing::{CellAnchor, DrawItem, PaintedPath, Rect, Stroke};
use wenlan_ooxml::{
    opc::Package,
    xlsx::{Cell, Spreadsheet, Worksheet, Xf},
};

pub(super) fn column_name(mut rank: u32) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push((b'A' + (rank % 26) as u8) as char);
        if rank < 26 {
            break;
        }
        rank = rank / 26 - 1;
    }
    letters.into_iter().rev().collect()
}
struct Entry {
    rank: u32,
    origin: f64,
    extent: f64,
}
fn entries(axis: &AxisIndex, band: Band, mut origin: f64, scale: f64) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for (first, last) in band.repeated.into_iter().chain([(band.first, band.last)]) {
        let mut rank = first;
        while rank <= last {
            let start = axis
                .pixel_at(rank)
                .ok_or_else(|| invalid("工作表坐标超出范围"))?;
            let end = axis
                .pixel_at(rank + 1)
                .ok_or_else(|| invalid("工作表行列尺寸无效"))?;
            if end == start {
                let Some(next) = axis.rank_at_pixel(start) else {
                    break;
                };
                rank = next.max(rank + 1);
                continue;
            }
            let extent = (end - start) as f64 * 0.75 * scale;
            out.push(Entry {
                rank,
                origin,
                extent,
            });
            origin += extent;
            rank += 1;
        }
    }
    Ok(out)
}
pub(super) fn update_formula_values(sheets: &mut [Worksheet], grid: &FormulaBook) {
    for sheet in sheets {
        for (&(row, col), cell) in &mut sheet.cells {
            if cell.formula.is_none() {
                continue;
            }
            let value = grid.cell(sheet.id, row, col);
            // Imported UDFs and out-of-budget expressions may have a valid Excel cache.
            if matches!(
                value,
                Scalar::Error(FormulaError::Name | FormulaError::Limit)
            ) && !matches!(cell.value, Scalar::Blank | Scalar::Error(_))
            {
                continue;
            }
            cell.value = value;
        }
    }
}

/// Fixed-decimal formats authored by the desktop controls, including their unit.
pub(super) fn decimal_format(xf: &Xf, value: &Scalar) -> Option<(NumberFormat, usize)> {
    use NumberFormat::*;
    if let Some(code) = &xf.format_code {
        let (fmt, pattern) = if let Some(rest) = code.strip_prefix("\"¥\"") {
            (Currency, rest)
        } else if let Some(rest) = code.strip_suffix('%') {
            (Percent, rest)
        } else {
            (Number, code.as_str())
        };
        let (integer, decimals) = pattern.split_once('.').unwrap_or((pattern, ""));
        return (matches!(integer, "0" | "#,##0") && decimals.bytes().all(|b| b == b'0'))
            .then_some((
                if integer == "#,##0" && fmt == Number {
                    GroupedDecimal
                } else {
                    fmt
                },
                decimals.len().min(15),
            ));
    }
    Some(match xf.style.number.unwrap_or(General) {
        Currency => (
            Currency,
            if matches!(xf.num_fmt, 5 | 6 | 37 | 38) {
                0
            } else {
                2
            },
        ),
        Percent => (Percent, 2),
        PercentWhole => (Percent, 0),
        Number => (Number, if xf.num_fmt == 1 { 0 } else { 2 }),
        GroupedDecimal => (GroupedDecimal, if xf.num_fmt == 3 { 0 } else { 2 }),
        General => (
            Number,
            value
                .to_string()
                .split_once('.')
                .map_or(0, |(_, f)| f.len().min(15)),
        ),
        _ => return None,
    })
}

pub(super) fn formatted(
    cell: &Cell,
    xf: Option<&Xf>,
    epoch: bool,
) -> wenlan_calc::number_format::Formatted {
    let mut value = wenlan_calc::number_format::format_cell(
        &cell.value,
        xf.map_or(0, |x| x.num_fmt),
        xf.and_then(|x| x.format_code.as_deref()),
        epoch,
    );
    if matches!(cell.value, Scalar::Blank) {
        value.text = cell.formula.clone().unwrap_or_default()
    }
    value
}
#[cfg(test)]
pub(super) fn cell_value(cell: &Cell, xf: Option<&Xf>) -> String {
    formatted(cell, xf, false).text
}
fn sheet_page(
    sh: &mut Shaper,
    book: &Spreadsheet,
    epoch: bool,
    grid: &FormulaBook,
    sheet: &Worksheet,
    p: print::Page,
    paper: Rect,
    preview: bool,
) -> io::Result<DisplayList> {
    let m = sheet.print.margins_inches;
    let x = m.left * 72.;
    let y = m.top * 72.;
    let headings = preview || sheet.print.show_axis_headers;
    let lines = preview || sheet.print_gridlines;
    let head_x = if headings { 34. * p.scale } else { 0. };
    let head_y = if headings { 15. * p.scale } else { 0. };
    let rows = entries(
        grid.rows(sheet.id).ok_or_else(|| invalid("缺少行索引"))?,
        p.rows,
        y + head_y,
        p.scale,
    )?;
    let cols = entries(
        grid.columns(sheet.id)
            .ok_or_else(|| invalid("缺少列索引"))?,
        p.columns,
        x + head_x,
        p.scale,
    )?;
    let mut list = DisplayList {
        page: paper,
        items: vec![],
    };
    let header = TextStyle {
        size_pt: (9. * p.scale).max(1.),
        paint: Paint::Theme(T::SecondaryText),
        ..Default::default()
    };
    for col in cols.iter().filter(|_| headings) {
        display::shaped_text(
            &mut list,
            sh,
            &column_name(col.rank),
            &header,
            Rect {
                x: col.origin + 2.,
                y,
                width: col.extent,
                height: head_y,
            },
            None,
        )?;
    }
    let default_style = CellStyle::default();
    let mut cells = Vec::new();
    for row in &rows {
        if headings {
            display::shaped_text(
                &mut list,
                sh,
                &(row.rank + 1).to_string(),
                &header,
                Rect {
                    x,
                    y: row.origin,
                    width: head_x,
                    height: row.extent,
                },
                None,
            )?;
        }
        for col in &cols {
            let mut bounds = Rect {
                x: col.origin,
                y: row.origin,
                width: col.extent,
                height: row.extent,
            };
            if let Some(merge) = sheet.merges.iter().find(|m| m.contains(row.rank, col.rank)) {
                if (row.rank, col.rank) != (merge.top, merge.left) {
                    continue;
                }
                bounds.width = cols
                    .iter()
                    .filter(|c| (merge.left..=merge.right).contains(&c.rank))
                    .map(|c| c.extent)
                    .sum();
                bounds.height = rows
                    .iter()
                    .filter(|r| (merge.top..=merge.bottom).contains(&r.rank))
                    .map(|r| r.extent)
                    .sum();
            }
            let child = grid.spill_owner(sheet.id, row.rank, col.rank).map(|owner| {
                let mut c = Cell::new(grid.cell(sheet.id, row.rank, col.rank));
                c.style = sheet.cells.get(&owner).map_or(0, |v| v.style);
                c
            });
            let Some(cell) = child
                .as_ref()
                .or_else(|| sheet.cells.get(&(row.rank, col.rank)))
            else {
                if lines {
                    list.items.push(DrawItem {
                        command: DrawCommand::Path(PaintedPath {
                            path: display::rect_path(bounds),
                            fill: None,
                            stroke: Some(Stroke {
                                width: 0.5,
                                paint: Paint::Theme(T::Border),
                            }),
                        }),
                        anchor: None,
                    });
                }
                continue;
            };
            let (rid, cid) = grid
                .ids_at(sheet.id, row.rank, col.rank)
                .ok_or_else(|| invalid("缺少单元格标识"))?;
            let xf = book.styles.get(cell.style);
            let s = xf.map(|xf| &xf.style).unwrap_or(&default_style);
            let mut style = TextStyle {
                size_pt: s.size.unwrap_or(11.).clamp(1., 409.) * p.scale,
                bold: s.bold.unwrap_or(false),
                italic: s.italic.unwrap_or(false),
                ..Default::default()
            };
            if let Some(name) = &s.font {
                style.family = name.clone();
            }
            let shown = formatted(cell, xf, epoch);
            if let Some(color) = shown.ink.or(s.color) {
                style.paint = paint(color);
            }
            cells.push(PrintCell {
                bounds,
                anchor: CellAnchor {
                    document: document_id(),
                    sheet: sheet.id,
                    row: rid,
                    col: cid,
                },
                value: shown.text,
                style,
                fill: s.fill.map(paint),
            });
        }
    }
    let mut body = display::print_page(sh, paper, cells)?;
    if !lines {
        for item in &mut body.items {
            if let DrawCommand::Path(path) = &mut item.command {
                path.stroke = None;
            }
        }
    }
    list.items.extend(body.items);
    Ok(list)
}
pub(super) fn read(reader: impl Read + Seek) -> io::Result<Document> {
    let mut pkg = Package::open(reader, Default::default())?;
    let mut book = Spreadsheet::read(&mut pkg)?;
    let grid = book.formula_book()?;
    update_formula_values(&mut book.sheets, &grid);
    project(&book, &grid, book.date1904)
}
pub(super) fn project(book: &Spreadsheet, grid: &FormulaBook, epoch: bool) -> io::Result<Document> {
    project_mode(book, grid, epoch, true)
}
pub(super) fn project_mode(
    book: &Spreadsheet,
    grid: &FormulaBook,
    epoch: bool,
    preview: bool,
) -> io::Result<Document> {
    let mut doc = Document::default();
    if !book.objects.charts.is_empty() || !book.objects.unsupported.is_empty() {
        doc.warn("工作表中部分图表或嵌入对象暂未显示");
    }
    let mut sh = Shaper::new();
    for (idx, sheet) in book.sheets.iter().enumerate() {
        if idx == book.active {
            doc.initial_page = doc.pages.len();
        }
        let (mut bottom, mut right) = grid.spill_extent(sheet.id).unwrap_or((0, 0));
        for &(r, c) in sheet.cells.keys() {
            bottom = bottom.max(r);
            right = right.max(c);
        }
        for m in &sheet.merges {
            bottom = bottom.max(m.bottom);
            right = right.max(m.right);
        }
        let mut setup = sheet.print.clone();
        // Preview exposes every authored cell, including data outside a saved print area.
        if preview {
            setup.areas.clear();
            setup.binding = None;
            setup.show_axis_headers = true;
        }
        // Avoid expanding empty rank gaps or fitting a million-row worksheet on a single page.
        if preview && u64::from(bottom + 1) * u64::from(right + 1) > 50_000 {
            let mut tiles = BTreeSet::from([(0, 0)]);
            for &(r, c) in sheet.cells.keys() {
                tiles.insert((r / 30, c / 8));
            }
            setup.areas = tiles
                .into_iter()
                .map(|(r, c)| {
                    Area::new(
                        r * 30,
                        c * 8,
                        (r * 30 + 29).min(bottom),
                        (c * 8 + 7).min(right),
                    )
                })
                .collect::<Result<_, _>>()
                .map_err(invalid)?;
            setup.scale = Scale::Percent(100);
        }
        let rows = grid.rows(sheet.id).ok_or_else(|| invalid("缺少工作表行"))?;
        let cols = grid
            .columns(sheet.id)
            .ok_or_else(|| invalid("缺少工作表列"))?;
        // Provide a usable empty grid without adding empty pages when a
        // workbook uses narrower stock, wider columns or custom margins.
        if preview && setup.areas.is_empty() && (bottom < 17 || right < 6) {
            let desired = Area::new(0, 0, 17, 6).map_err(invalid)?;
            if let Some(first) = setup
                .paginate(rows, cols, desired)
                .ok()
                .and_then(|p| p.page(0))
            {
                bottom = bottom.max(first.rows.last.min(17));
                right = right.max(first.columns.last.min(6));
            }
        }
        let used = Area::new(0, 0, bottom, right).map_err(invalid)?;
        let plan = setup
            .paginate_with_merges(rows, cols, used, &sheet.merges)
            .map_err(invalid)?;
        let paper = Rect {
            x: 0.,
            y: 0.,
            width: plan.paper_mm.0 * 72. / 25.4,
            height: plan.paper_mm.1 * 72. / 25.4,
        };
        for i in 0..plan.page_count {
            let page = plan.page(i).ok_or_else(|| invalid("无效的工作表分页"))?;
            let label = format!(
                "{} · {}{}–{}{}",
                sheet.name,
                column_name(page.columns.first),
                page.rows.first + 1,
                column_name(page.columns.last),
                page.rows.last + 1
            );
            doc.push(
                label,
                sheet_page(&mut sh, book, epoch, grid, sheet, page, paper, preview)?,
            );
        }
    }
    doc.fonts = sh.fonts().clone();
    Ok(doc)
}
