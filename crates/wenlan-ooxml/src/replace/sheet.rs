use super::{
    scan::{self, Ns, Tag},
    text::Group,
};
use crate::{
    opc::{Package, invalid},
    preserve::{
        reserved,
        worksheet::{Point, Region},
    },
};
use std::io::{self, Read, Seek};
const X: Ns = Ns::Sheet;

pub(super) struct Guard {
    sheet: bool,
    events: Vec<(u32, u32, u32, i32)>,
    next: usize,
    // Range-add / point-query Fenwick index on columns. Worksheets arrive in
    // row order, so closed row intervals only need an enter and a leave event.
    columns: Vec<i32>,
}
impl Guard {
    fn reserve(&mut self, area: Region) {
        self.events
            .push((area.first.0, area.first.1, area.last.1, 1));
        self.events
            .push((area.last.0 + 1, area.first.1, area.last.1, -1));
    }
    pub fn read<R: Read + Seek>(pkg: &mut Package<R>, part: &str) -> io::Result<Self> {
        let mut g = Self {
            sheet: false,
            events: Vec::new(),
            next: 0,
            columns: Vec::new(),
        };
        for area in reserved(pkg, part)? {
            g.reserve(area)
        }
        scan::walk(pkg.part(part)?, |open, path| {
            if !open {
                return Ok(());
            }
            let n = path.last().ok_or_else(|| invalid("missing XML element"))?;
            if path.len() == 1 && !n.is(X, "worksheet") {
                return Err(invalid("expected original worksheet"));
            }
            if n.is(X, "sheetData") && path.len() != 2 {
                return Err(invalid("alternate worksheet data is not editable"));
            }
            if n.is(X, "sheetProtection") && !matches!(n.attr("sheet"), Some("0" | "false")) {
                g.sheet = true
            }
            if n.is(X, "f")
                && let Some(s) = n.attr("ref")
            {
                g.reserve(Region::parse(s)?)
            }
            if n.is(X, "mergeCell") && path.len() == 3 && path[1].is(X, "mergeCells") {
                let area = Region::parse(
                    n.attr("ref")
                        .ok_or_else(|| invalid("unknown merged area"))?,
                )?;
                // The top-left cell of each merge is independently editable.
                if area.first.1 < area.last.1 {
                    g.reserve(Region {
                        first: Point(area.first.0, area.first.1 + 1),
                        last: Point(area.first.0, area.last.1),
                    });
                }
                if area.first.0 < area.last.0 {
                    g.reserve(Region {
                        first: Point(area.first.0 + 1, area.first.1),
                        ..area
                    });
                }
            }
            Ok(())
        })?;
        if !g.events.is_empty() {
            g.events.sort_unstable();
            g.columns = vec![0; wenlan_model::sheet::MAX_COLUMNS as usize + 2];
        }
        Ok(g)
    }
    pub fn allows(&mut self, p: Point) -> bool {
        if self.sheet || self.events.is_empty() {
            return !self.sheet;
        }
        while let Some(&(row, left, right, delta)) = self.events.get(self.next) {
            if row > p.0 {
                break;
            }
            for (col, amount) in [(left, delta), (right + 1, -delta)] {
                let mut i = col as usize;
                while i < self.columns.len() {
                    self.columns[i] += amount;
                    i += i & i.wrapping_neg()
                }
            }
            self.next += 1;
        }
        let mut i = p.1 as usize;
        let mut active = 0;
        while i != 0 {
            active += self.columns[i];
            i &= i - 1
        }
        active == 0
    }
}
pub(super) enum Content {
    Shared(u64, std::ops::Range<usize>),
    Inline(Group),
    Other,
}
pub(super) struct Cell {
    pub point: Point,
    pub content: Content,
    pub ordinary: bool,
}
fn rich(path: &[Tag], index: usize, group: &mut Group) -> bool {
    let Some(n) = path.last() else {
        return false;
    };
    // An extension or a phonetic guide can attach offsets to this string;
    // leave that cell intact rather than joining text across the boundary.
    if path.len() == index + 2 && !(n.is(X, "t") || n.is(X, "r") || n.is(X, "phoneticPr")) {
        return false;
    }
    if path.len() == index + 3 && path[index + 1].is(X, "r") && !(n.is(X, "t") || n.is(X, "rPr")) {
        return false;
    }
    if !n.is(X, "t")
        || !(path.len() == index + 2 || path.len() == index + 3 && path[index + 1].is(X, "r"))
    {
        return true;
    }
    if n.opaque {
        return false;
    }
    group.add(n);
    true
}
pub(super) fn cells(
    source: impl Read,
    mut sink: impl FnMut(Cell) -> io::Result<()>,
) -> io::Result<()> {
    let mut row = 0u32;
    let mut col = 0u32;
    let mut ordinary = false;
    let mut group = Group::default();
    let mut val = None;
    let mut ty = String::new();
    let mut data_seen = false;
    let mut inline_seen = false;
    scan::walk(source, |open, path| {
        let n = path.last().ok_or_else(|| invalid("missing XML element"))?;
        if path.len() == 2 && n.is(X, "sheetData") && open {
            if data_seen {
                return Err(invalid("duplicate sheetData"));
            }
            data_seen = true;
        }
        if path.len() < 3 || !path[1].is(X, "sheetData") || !path[2].is(X, "row") {
            return Ok(());
        }
        if path.len() == 3 && open {
            let next = n
                .attr("r")
                .map(str::parse)
                .transpose()
                .map_err(invalid)?
                .unwrap_or(row + 1);
            if next <= row || next > wenlan_model::sheet::MAX_ROWS {
                return Err(invalid("unordered worksheet rows"));
            }
            row = next;
            col = 0;
            return Ok(());
        }
        if path.len() < 4 || !path[3].is(X, "c") {
            return Ok(());
        }
        if path.len() == 4 {
            if open {
                let p = n
                    .attr("r")
                    .map(Point::parse)
                    .transpose()?
                    .unwrap_or(Point(row, col + 1));
                if p.0 != row || p.1 <= col || p.1 > wenlan_model::sheet::MAX_COLUMNS {
                    return Err(invalid("unordered worksheet cells"));
                }
                col = p.1;
                group = Group::default();
                val = None;
                inline_seen = false;
                ty = n.attr("t").unwrap_or("").to_owned();
                ordinary =
                    n.attr("cm").is_none() && n.attr("vm").is_none() && n.attr("ph").is_none();
            } else {
                let content = if ty == "s" {
                    let (s, span) = val
                        .take()
                        .ok_or_else(|| invalid("missing shared string index"))?;
                    Content::Shared(s, span)
                } else if ty == "inlineStr" && inline_seen {
                    Content::Inline(std::mem::take(&mut group))
                } else {
                    Content::Other
                };
                sink(Cell {
                    point: Point(row, col),
                    content,
                    ordinary,
                })?
            }
            return Ok(());
        }
        if path.len() == 5 {
            if n.is(X, "v") && ty == "s" && !open {
                if val.is_some() || n.opaque {
                    return Err(invalid("ambiguous shared string index"));
                }
                val = Some((
                    n.text.trim().parse::<u64>().map_err(invalid)?,
                    n.head.end..n.close,
                ));
            } else if n.is(X, "is") && ty == "inlineStr" && open {
                ordinary &= !inline_seen;
                inline_seen = true;
            } else if !n.is(X, "v") && !n.is(X, "is") {
                ordinary = false
            }
        }
        if path[4].is(X, "is") && !open {
            ordinary &= rich(path, 4, &mut group);
            if n.is(X, "rPh") {
                ordinary = false
            }
        }
        Ok(())
    })?;
    if !data_seen {
        return Err(invalid("missing worksheet data"));
    }
    Ok(())
}

pub(super) struct SstRoot {
    pub head: std::ops::Range<usize>,
    pub raw: String,
    pub end_items: usize,
    pub unique_attr: bool,
    pub count: u64,
}
/// Dispatch each string when its closing tag arrives. The returned insertion site
/// precedes any final extension list, as required by CT_Sst.
pub(super) fn strings(
    source: impl Read,
    mut sink: impl FnMut(u64, &Tag, Group) -> io::Result<()>,
) -> io::Result<SstRoot> {
    let mut root = None;
    let mut ordinal = 0;
    let mut group = Group::default();
    let mut opaque = false;
    scan::walk(source, |open, path| {
        let n = path.last().ok_or_else(|| invalid("missing XML element"))?;
        if path.len() == 1 && open {
            if !n.is(X, "sst") {
                return Err(invalid("expected shared string table"));
            }
            root = Some(SstRoot {
                head: n.head.clone(),
                raw: n.raw.clone(),
                end_items: n.head.end,
                unique_attr: n.attr("uniqueCount").is_some(),
                count: 0,
            });
        }
        if path.len() < 2 || !path[1].is(X, "si") {
            return Ok(());
        }
        if path.len() == 2 {
            if open {
                group = Group::default();
                opaque = false
            } else {
                if opaque {
                    group = Group::default()
                }
                sink(ordinal, n, std::mem::take(&mut group))?;
                root.as_mut()
                    .ok_or_else(|| invalid("missing shared strings root"))?
                    .end_items = n.end;
                ordinal += 1;
            }
        } else if !open {
            opaque |= !rich(path, 1, &mut group) || n.is(X, "rPh");
        }
        Ok(())
    })?;
    let mut root = root.ok_or_else(|| invalid("missing shared string table root"))?;
    root.count = ordinal;
    Ok(root)
}
