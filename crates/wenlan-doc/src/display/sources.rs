//! Bridge for editable text windows and calculated print bands. Only stable model IDs,
//! geometric measures, and projected values cross the runtime crate boundary.
use super::{PrintCell, item, print_page, rect_path, shaped_text};
use crate::{
    shaping::{Shaper, TextStyle},
    text::TextDocument,
};
use std::{
    io,
    ops::{Range, RangeInclusive},
};
use wenlan_model::{
    drawing::{CellAnchor, DisplayList, DrawCommand, Paint, Point, Rect, SourceAnchor, TextAnchor},
    id::{BlockId, DocumentId},
};

fn bad(s: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.to_string())
}

pub struct TextWindow {
    /// Zero-based source lines. The bottom edge can clip the last visible line.
    pub lines: Range<usize>,
    /// UTF-16 columns in each line; bound this to the visible portion of huge unwrapped lines.
    pub columns: Range<usize>,
}
pub fn txt_viewport(
    sh: &mut Shaper,
    document: DocumentId,
    block: BlockId,
    doc: &TextDocument,
    window: TextWindow,
    style: &TextStyle,
    page: Rect,
) -> io::Result<DisplayList> {
    if window.lines.start > window.lines.end || window.columns.start > window.columns.end {
        return Err(bad("reversed TXT viewport"));
    }
    let mut list = DisplayList {
        page,
        items: vec![
            item(DrawCommand::Save),
            item(DrawCommand::Clip(rect_path(page))),
        ],
    };
    let mut y = page.y;
    for line in window.lines.start..window.lines.end.min(doc.line_count()) {
        if y >= page.y + page.height {
            break;
        }
        let r = doc.line_range(line).map_err(bad)?;
        let start = r.start + window.columns.start.min(r.len());
        let end = r.start + window.columns.end.min(r.len());
        let pad_start = start.saturating_sub(1).max(r.start);
        let pad_end = end.saturating_add(1).min(r.end);
        let units = doc.slice_utf16(pad_start..pad_end).map_err(bad)?;
        let mut a = start - pad_start;
        let mut b = end - pad_start;
        // Extend a window boundary by one unit when it bisects a surrogate pair.
        let mid_pair = |i: usize| {
            i > 0
                && i < units.len()
                && (0xd800..=0xdbff).contains(&units[i - 1])
                && (0xdc00..=0xdfff).contains(&units[i])
        };
        if a != b {
            if mid_pair(a) {
                a -= 1
            }
            if mid_pair(b) {
                b += 1
            }
        }
        let s = String::from_utf16_lossy(&units[a..b]);
        let byte = doc.utf8_offset(pad_start + a).map_err(bad)? as u64;
        let anchor = Some(SourceAnchor::Text(TextAnchor {
            document,
            block,
            start: byte,
            end: byte + s.len() as u64,
        }));
        let dy = shaped_text(&mut list, sh, &s, style, Rect { y, ..page }, anchor)?;
        y += dy.max(style.size_pt);
    }
    list.items.push(item(DrawCommand::Restore));
    Ok(list)
}

#[derive(Clone, Copy, Debug)]
pub struct PrintBand {
    pub repeated: Option<(u32, u32)>,
    pub first: u32,
    pub last: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct PrintWindow {
    pub rows: PrintBand,
    pub columns: PrintBand,
    pub scale: f64,
    pub origin_pt: Point,
}
pub struct RankedCell {
    pub row: u32,
    pub column: u32,
    pub anchor: CellAnchor,
    pub value: String,
    pub style: TextStyle,
    pub fill: Option<Paint>,
}
fn segments(b: PrintBand) -> io::Result<impl Iterator<Item = (u32, u32)>> {
    if b.first > b.last || b.repeated.is_some_and(|(a, z)| a > z || z >= b.first) {
        return Err(bad("invalid repeated or body print band"));
    }
    Ok(b.repeated.into_iter().chain([(b.first, b.last)]))
}
fn distance(first: u32, after: u32, pixels: &impl Fn(u32) -> Option<u64>) -> io::Result<f64> {
    let a = pixels(first).ok_or_else(|| bad("print axis origin out of range"))?;
    let b = pixels(after).ok_or_else(|| bad("print axis endpoint out of range"))?;
    Ok(b.checked_sub(a)
        .ok_or_else(|| bad("non-monotonic print axis"))? as f64)
}
fn after(n: u32) -> io::Result<u32> {
    n.checked_add(1).ok_or_else(|| bad("axis rank overflow"))
}
/// The caller visits occupied cells in up to four rectangles from the print planner.
/// Pixel offsets are the cumulative 96-DPI measurements from the stable row/column axes.
pub fn sheet_print_page(
    sh: &mut Shaper,
    paper: Rect,
    w: PrintWindow,
    rows: impl Fn(u32) -> Option<u64>,
    columns: impl Fn(u32) -> Option<u64>,
    mut fetch: impl FnMut(RangeInclusive<u32>, RangeInclusive<u32>) -> io::Result<Vec<RankedCell>>,
) -> io::Result<DisplayList> {
    let factor = 0.75 * w.scale;
    if !factor.is_finite() || factor <= 0. {
        return Err(bad("invalid print scaling"));
    }
    let mut cells = Vec::new();
    let mut y = w.origin_pt.y;
    for (top, bottom) in segments(w.rows)? {
        let mut x = w.origin_pt.x;
        for (left, right) in segments(w.columns)? {
            for mut c in fetch(top..=bottom, left..=right)? {
                if !(top..=bottom).contains(&c.row) || !(left..=right).contains(&c.column) {
                    return Err(bad(
                        "grid returned a cell outside the requested print rectangle",
                    ));
                }
                let width = distance(c.column, after(c.column)?, &columns)? * factor;
                let height = distance(c.row, after(c.row)?, &rows)? * factor;
                if width == 0. || height == 0. {
                    continue;
                }
                let bounds = Rect {
                    x: x + distance(left, c.column, &columns)? * factor,
                    y: y + distance(top, c.row, &rows)? * factor,
                    width,
                    height,
                };
                c.style.size_pt *= w.scale;
                cells.push(PrintCell {
                    bounds,
                    anchor: c.anchor,
                    value: c.value,
                    style: c.style,
                    fill: c.fill,
                });
            }
            x += distance(left, after(right)?, &columns)? * factor;
        }
        y += distance(top, after(bottom)?, &rows)? * factor;
    }
    print_page(sh, paper, cells)
}
