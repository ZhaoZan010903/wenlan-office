use super::{
    Constant, invalid,
    xml::{Edit, Node, insert, tag_edit, visit},
};
use std::{collections::BTreeMap, io};
use wenlan_model::sheet::{MAX_COLUMNS, MAX_ROWS};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Point(pub u32, pub u32);
impl Point {
    pub fn parse(s: &str) -> io::Result<Self> {
        let s = s.strip_prefix('$').unwrap_or(s);
        let n = s.bytes().take_while(u8::is_ascii_alphabetic).count();
        if n == 0 || n > 3 {
            return Err(invalid("invalid column address"));
        }
        let col = s[..n].bytes().fold(0u32, |v, c| {
            v * 26 + u32::from(c.to_ascii_uppercase() - b'A') + 1
        });
        let num = s[n..].strip_prefix('$').unwrap_or(&s[n..]);
        if num.starts_with('0') || !num.bytes().all(|c| c.is_ascii_digit()) {
            return Err(invalid("invalid row address"));
        }
        let row = num
            .parse::<u32>()
            .map_err(|_| invalid("invalid row address"))?;
        if row == 0 || row > MAX_ROWS || col > MAX_COLUMNS {
            return Err(invalid("address outside grid"));
        }
        Ok(Self(row, col))
    }
    pub(crate) fn address(self) -> String {
        let mut buf = Vec::new();
        let mut col = self.1;
        while col > 0 {
            col -= 1;
            buf.push((b'A' + (col % 26) as u8) as char);
            col /= 26
        }
        let mut s = buf.into_iter().rev().collect::<String>();
        s.push_str(&self.0.to_string());
        s
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Region {
    pub first: Point,
    pub last: Point,
}
impl Region {
    pub fn parse(s: &str) -> io::Result<Self> {
        let (a, b) = s.split_once(':').unwrap_or((s, s));
        let (first, last) = (Point::parse(a)?, Point::parse(b)?);
        if first.0 > last.0 || first.1 > last.1 {
            return Err(invalid("inverted worksheet range"));
        }
        Ok(Self { first, last })
    }
    fn contains(self, p: Point) -> bool {
        p.0 >= self.first.0 && p.0 <= self.last.0 && p.1 >= self.first.1 && p.1 <= self.last.1
    }
    fn include(&mut self, p: Point) {
        self.first = Point(self.first.0.min(p.0), self.first.1.min(p.1));
        self.last = Point(self.last.0.max(p.0), self.last.1.max(p.1));
    }
    fn address(&self) -> String {
        if self.first == self.last {
            self.first.address()
        } else {
            format!("{}:{}", self.first.address(), self.last.address())
        }
    }
}
type Pending<'a> = BTreeMap<Point, &'a Constant>;

// Search the shorter of the two axis bands. An edit near XFD1048576 never
// materializes the empty rectangle between it and another changed cell.
struct Targets {
    rows: Vec<Point>,
    cols: Vec<Point>,
}
impl Targets {
    fn new(changes: &Pending<'_>) -> Self {
        let rows: Vec<_> = changes.keys().copied().collect();
        let mut cols = rows.clone();
        cols.sort_unstable_by_key(|p| (p.1, p.0));
        Self { rows, cols }
    }
    fn intersects(&self, r: Region, skip_anchor: bool) -> bool {
        let rows = &self.rows[self.rows.partition_point(|p| p.0 < r.first.0)
            ..self.rows.partition_point(|p| p.0 <= r.last.0)];
        let cols = &self.cols[self.cols.partition_point(|p| p.1 < r.first.1)
            ..self.cols.partition_point(|p| p.1 <= r.last.1)];
        let band = if rows.len() <= cols.len() { rows } else { cols };
        band.iter()
            .any(|&p| (!skip_anchor || p != r.first) && r.contains(p))
    }
}
fn cell(n: &Node, p: Point, value: &Constant) -> String {
    let tag = n.qualify("c");
    let ty = value
        .ty()
        .map(|s| format!(" t=\"{s}\""))
        .unwrap_or_default();
    format!("<{tag} r=\"{}\"{ty}>{}</{tag}>", p.address(), value.body(n))
}
fn cells_before(pending: &mut Pending<'_>, n: &Node, row: u32, col: u32) -> String {
    let mut s = String::new();
    while let Some((&p, &value)) = pending.first_key_value() {
        if p.0 != row || p.1 >= col {
            break;
        }
        s.push_str(&cell(n, p, value));
        pending.pop_first();
    }
    s
}
fn rows_before(pending: &mut Pending<'_>, n: &Node, stop: u32) -> String {
    let mut out = String::new();
    let tag = n.qualify("row");
    while let Some((&Point(row, _), _)) = pending.first_key_value() {
        if row >= stop {
            break;
        }
        let cells = cells_before(pending, n, row, u32::MAX);
        out.push_str(&format!("<{tag} r=\"{row}\">{cells}</{tag}>"));
    }
    out
}
fn append_children(n: &Node, new: String, edits: &mut Vec<Edit>) -> io::Result<()> {
    if new.is_empty() {
        return Ok(());
    }
    if n.empty {
        let head = n
            .raw
            .strip_suffix("/>")
            .ok_or_else(|| invalid("invalid empty element"))?;
        edits.push(Edit {
            range: n.start..n.opened,
            data: format!("{head}>{new}</{}>", n.name),
        });
    } else {
        insert(edits, n.end_start, new);
    }
    Ok(())
}
fn write_cell(
    n: &Node,
    value: &Constant,
    children: &[std::ops::Range<usize>],
    edits: &mut Vec<Edit>,
) -> io::Result<()> {
    let tag = tag_edit(n.raw.as_bytes(), &[("t", value.ty())])?;
    let body = value.body(n);
    if n.empty {
        let start = tag
            .strip_suffix("/>")
            .ok_or_else(|| invalid("malformed empty cell"))?;
        edits.push(Edit {
            range: n.start..n.opened,
            data: format!("{start}>{body}</{}>", n.name),
        });
    } else {
        edits.push(Edit {
            range: n.start..n.opened,
            data: tag,
        });
        insert(edits, n.opened, body);
        for range in children {
            edits.push(Edit {
                range: range.clone(),
                data: String::new(),
            });
        }
    }
    Ok(())
}
pub(super) fn patch(
    source: impl io::Read,
    mut changes: Pending<'_>,
    mut blocked: Vec<Region>,
) -> io::Result<Vec<Edit>> {
    let requested = Targets::new(&changes);
    let mut edits = Vec::new();
    let mut data_seen = false;
    let mut row = 0u32;
    let mut col = 0u32;
    let mut selected = None;
    let mut children = Vec::new();
    let mut has_formula = false;
    let mut cached_value = None;
    let mut added_in_row = false;
    visit(source, |open, path| {
        let n = path.last().ok_or_else(|| invalid("missing XML element"))?;
        if path.len() == 1 && !n.is("worksheet") {
            return Err(invalid("expected worksheet"));
        }
        if open && n.is("sheetProtection") && !matches!(n.attr("sheet"), Some("0" | "false")) {
            return Err(invalid("protected worksheet"));
        }
        if open
            && n.is("f")
            && let Some(area) = n.attr("ref")
        {
            blocked.push(Region::parse(area)?);
        }
        if open && n.is("sheetData") && path.len() != 2 {
            return Err(invalid("alternate worksheet data is not editable"));
        }
        if open && n.is("mergeCell") && path.len() == 3 && path[1].is("mergeCells") {
            let region = Region::parse(
                n.attr("ref")
                    .ok_or_else(|| invalid("unknown merged area"))?,
            )?;
            if requested.intersects(region, true) {
                return Err(invalid("cannot overwrite merged cell interior"));
            }
        }
        if open && n.is("dimension") && path.len() == 2 {
            let mut region = Region::parse(
                n.attr("ref")
                    .ok_or_else(|| invalid("invalid worksheet dimension"))?,
            )?;
            for p in &requested.rows {
                region.include(*p);
            }
            let range = region.address();
            let data = tag_edit(n.raw.as_bytes(), &[("ref", Some(&range))])?;
            edits.push(Edit {
                range: n.start..n.opened,
                data,
            });
        }
        if path.len() < 2 || !path[1].is("sheetData") {
            return Ok(());
        }
        match path.len() {
            2 if open => {
                if data_seen {
                    return Err(invalid("duplicate sheetData"));
                }
                data_seen = true;
            }
            2 => {
                append_children(n, rows_before(&mut changes, n, u32::MAX), &mut edits)?;
            }
            3 if n.is("row") => {
                if open {
                    let next = match n.attr("r") {
                        Some(s) => s
                            .parse::<u32>()
                            .map_err(|_| invalid("invalid row number"))?,
                        None => row + 1,
                    };
                    if next <= row || next > MAX_ROWS {
                        return Err(invalid("unordered worksheet rows"));
                    }
                    row = next;
                    col = 0;
                    added_in_row = false;
                    let body = rows_before(&mut changes, &path[1], row);
                    if !body.is_empty() {
                        insert(&mut edits, n.start, body)
                    }
                } else {
                    let tail = cells_before(&mut changes, n, row, u32::MAX);
                    if n.attr("spans").is_some() && (added_in_row || !tail.is_empty()) {
                        let tag = tag_edit(n.raw.as_bytes(), &[("spans", None)])?;
                        if n.empty {
                            let head = tag
                                .strip_suffix("/>")
                                .ok_or_else(|| invalid("invalid empty row"))?;
                            edits.push(Edit {
                                range: n.start..n.opened,
                                data: format!("{head}>{tail}</{}>", n.name),
                            });
                        } else {
                            edits.push(Edit {
                                range: n.start..n.opened,
                                data: tag,
                            });
                            append_children(n, tail, &mut edits)?;
                        }
                    } else {
                        append_children(n, tail, &mut edits)?;
                    }
                }
            }
            4 if path[2].is("row") && n.is("c") => {
                if open {
                    let p = match n.attr("r") {
                        Some(addr) => Point::parse(addr)?,
                        None => Point(row, col + 1),
                    };
                    if p.0 != row || p.1 <= col || p.1 > MAX_COLUMNS {
                        return Err(invalid("unordered worksheet cells"));
                    }
                    col = p.1;
                    let new = cells_before(&mut changes, &path[2], row, col);
                    if !new.is_empty() {
                        insert(&mut edits, n.start, new);
                        added_in_row = true;
                    }
                    selected = changes.remove(&p);
                    children.clear();
                    has_formula = false;
                    cached_value = None;
                    if selected.is_some()
                        && (n.attr("cm").is_some()
                            || n.attr("vm").is_some()
                            || n.attr("ph").is_some()
                            || !matches!(
                                n.attr("t"),
                                None | Some("n" | "s" | "inlineStr" | "str" | "b" | "e" | "d")
                            ))
                    {
                        return Err(invalid("cell contains special metadata"));
                    }
                } else if let Some(value) = selected.take() {
                    write_cell(n, value, &children, &mut edits)?;
                } else if has_formula && let Some(range) = cached_value.take() {
                    // Excel can recompute every formula in this changed part. Other parts
                    // stay byte-identical and workbook-level calcPr invalidates their caches.
                    edits.push(Edit {
                        range,
                        data: String::new(),
                    });
                }
            }
            5 if path[2].is("row") && path[3].is("c") => {
                if open && n.is("f") {
                    has_formula = true;
                }
                if !open && n.is("v") {
                    cached_value = Some(n.start..n.end);
                }
                if selected.is_some() {
                    if !n.is("v") && !n.is("is") {
                        return Err(invalid("formula or special cell is read-only"));
                    }
                    if !open && (n.is("v") || n.is("is")) {
                        children.push(n.start..n.end);
                    }
                }
            }
            _ => (),
        }
        Ok(())
    })?;
    if !data_seen || !changes.is_empty() {
        return Err(invalid("missing worksheet data"));
    }
    if blocked.iter().any(|r| requested.intersects(*r, false)) {
        return Err(invalid(
            "target is an array, table header/total or pivot result",
        ));
    }
    Ok(edits)
}
