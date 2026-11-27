//! Sheet rules bind endpoints to stable axis identities. A bounding-box tree indexes their current ranks.
use crate::{FormulaBook, Rect, Scalar};
use wenlan_model::{
    ModelError,
    id::SheetId,
    sheet::{Address, Axis, AxisPin, AxisSlice, CellInput, ColId, PinRole, RowId, Sheet},
};
pub mod payload;

fn check(rect: Rect) -> Result<(), ModelError> {
    Rect::new(rect.top, rect.left, rect.bottom, rect.right).map(|_| ())
}
fn err(msg: &str) -> ModelError {
    ModelError::new(msg)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundRect {
    pub sheet: SheetId,
    pub first: (RowId, ColId),
    pub last: (RowId, ColId),
}
impl BoundRect {
    pub fn bind(sheet: &Sheet, rect: Rect) -> Result<Self, ModelError> {
        check(rect)?;
        Ok(Self {
            sheet: sheet.id,
            first: sheet
                .ids_at(Address::new(rect.top, rect.left)?)
                .ok_or_else(|| err("missing first endpoint"))?,
            last: sheet
                .ids_at(Address::new(rect.bottom, rect.right)?)
                .ok_or_else(|| err("missing last endpoint"))?,
        })
    }
    pub fn resolve(self, sheet: &Sheet) -> Option<Rect> {
        if self.sheet != sheet.id {
            return None;
        }
        let first = sheet.address_of(self.first.0, self.first.1)?;
        let last = sheet.address_of(self.last.0, self.last.1)?;
        Rect::new(
            first.row().min(last.row()),
            first.column().min(last.column()),
            first.row().max(last.row()),
            first.column().max(last.column()),
        )
        .ok()
    }
    pub fn pins(self, sheet: &Sheet, role: PinRole) -> Result<Vec<AxisPin>, ModelError> {
        if self.sheet != sheet.id {
            return Err(err("pin sheet mismatch"));
        }
        if let Some(area) = self.resolve(sheet) {
            return range_pins(sheet, area, role);
        }
        // An endpoint removed from the axis is still a dependency until an explicit edit retires it.
        Ok([
            (self.first.0.run, self.first.0.offset),
            (self.last.0.run, self.last.0.offset),
            (self.first.1.run, self.first.1.offset),
            (self.last.1.run, self.last.1.offset),
        ]
        .into_iter()
        .map(|(run, first_offset)| AxisPin {
            role,
            slice: AxisSlice {
                run,
                first_offset,
                count: 1,
            },
        })
        .collect())
    }
}
/// Keep the identity of every source field used by offset-based spreadsheet formats.
#[derive(Clone, Debug)]
pub struct SourceBinding {
    pub area: BoundRect,
    pub columns: Vec<ColId>,
}
impl SourceBinding {
    pub(crate) fn field(&self, offset: u32) -> Result<ColId, ModelError> {
        self.columns
            .get(offset as usize)
            .copied()
            .ok_or_else(|| err("invalid stable source field"))
    }
    pub fn new(sheet: &Sheet, area: Rect) -> Result<Self, ModelError> {
        let bound = BoundRect::bind(sheet, area)?;
        let mut columns = vec![];
        for col in area.left..=area.right {
            columns.push(
                sheet
                    .ids_at(Address::new(area.top, col)?)
                    .ok_or_else(|| err("missing source field"))?
                    .1,
            );
        }
        Ok(Self {
            area: bound,
            columns,
        })
    }
    pub fn project(
        &self,
        mut locate: impl FnMut(RowId, ColId) -> Option<(u32, u32)>,
    ) -> Result<(Rect, Vec<Option<u32>>), ModelError> {
        let (t, l) = locate(self.area.first.0, self.area.first.1)
            .ok_or_else(|| err("detached source start"))?;
        let (b, r) =
            locate(self.area.last.0, self.area.last.1).ok_or_else(|| err("detached source end"))?;
        let area = Rect::new(t.min(b), l.min(r), t.max(b), l.max(r))?;
        let cols = self
            .columns
            .iter()
            .map(|id| {
                let (_, c) = locate(self.area.first.0, *id)?;
                (area.left..=area.right).contains(&c).then(|| c - area.left)
            })
            .collect::<Vec<_>>();
        Ok((area, cols))
    }
}
pub(crate) fn protect_column(out: &mut Vec<AxisPin>, col: ColId, role: PinRole) {
    if !out.iter().any(|p| {
        p.role == role
            && p.slice.run == col.run
            && p.slice.first_offset <= col.offset
            && p.slice.end().is_some_and(|end| col.offset < end)
    }) {
        out.push(AxisPin {
            role,
            slice: AxisSlice {
                run: col.run,
                first_offset: col.offset,
                count: 1,
            },
        });
    }
}
pub fn range_pins(sheet: &Sheet, r: Rect, role: PinRole) -> Result<Vec<AxisPin>, ModelError> {
    check(r)?;
    let mut pins = Vec::new();
    let mut project = |axis: &Axis, first: u32, last: u32| {
        let mut at = 0;
        for s in &axis.segments {
            let end = at + s.length;
            if first < end && at <= last {
                let from = first.max(at);
                let to = (last + 1).min(end);
                pins.push(AxisPin {
                    role,
                    slice: AxisSlice {
                        run: s.run,
                        first_offset: s.first + from - at,
                        count: to - from,
                    },
                });
            }
            if end > last {
                break;
            }
            at = end;
        }
    };
    project(&sheet.rows, r.top, r.bottom);
    project(&sheet.columns, r.left, r.right);
    Ok(pins)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Greater,
    Less,
    Equal,
    NotEqual,
    GreaterEqual,
    LessEqual,
    Between,
    NotBetween,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub compare: Compare,
    pub first: f64,
    pub second: Option<f64>,
    pub priority: u32,
    /// Authored sRGB fill, or None for a rule that only stops lower-priority rules.
    pub fill: Option<[u8; 3]>,
    pub stop_if_true: bool,
}
impl Condition {
    fn validate(&self) -> Result<(), ModelError> {
        if !self.first.is_finite()
            || self.second.is_some_and(|v| !v.is_finite())
            || matches!(self.compare, Compare::Between | Compare::NotBetween)
                != self.second.is_some()
        {
            return Err(err("invalid conditional formatting operands"));
        }
        Ok(())
    }
    fn accepts(&self, n: f64) -> bool {
        match self.compare {
            Compare::Greater => n > self.first,
            Compare::Less => n < self.first,
            Compare::Equal => n == self.first,
            Compare::NotEqual => n != self.first,
            Compare::GreaterEqual => n >= self.first,
            Compare::LessEqual => n <= self.first,
            Compare::Between => n >= self.first && self.second.is_some_and(|b| n <= b),
            Compare::NotBetween => n < self.first || self.second.is_some_and(|b| n > b),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    Merge,
    List {
        choices: Vec<String>,
        allow_blank: bool,
    },
    Conditional(Condition),
    Note {
        author: String,
        text: String,
    },
    Anchor {
        label: String,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub endpoints: BoundRect,
    pub rule: Rule,
}

#[derive(Clone, Debug)]
struct Node {
    bounds: Rect,
    contents: Branch,
}
#[derive(Clone, Debug)]
enum Branch {
    Item(usize),
    Children(Box<Node>, Box<Node>),
}
impl Node {
    fn build(entries: &mut [(usize, Rect)]) -> Option<Self> {
        let (_, mut bounds) = *entries.first()?;
        for (_, r) in entries.iter().skip(1) {
            bounds.top = bounds.top.min(r.top);
            bounds.bottom = bounds.bottom.max(r.bottom);
            bounds.left = bounds.left.min(r.left);
            bounds.right = bounds.right.max(r.right);
        }
        let contents = if entries.len() == 1 {
            Branch::Item(entries[0].0)
        } else {
            let mid = entries.len() / 2;
            let split_rows = bounds.bottom - bounds.top >= bounds.right - bounds.left;
            entries.select_nth_unstable_by_key(mid, |(_, r)| {
                if split_rows {
                    r.top + r.bottom
                } else {
                    r.left + r.right
                }
            });
            let (a, b) = entries.split_at_mut(mid);
            Branch::Children(Box::new(Self::build(a)?), Box::new(Self::build(b)?))
        };
        Some(Self { bounds, contents })
    }
    fn query(&self, area: Rect, out: &mut Vec<usize>) {
        if !self.bounds.intersects(area) {
            return;
        }
        match &self.contents {
            Branch::Item(i) => out.push(*i),
            Branch::Children(a, b) => {
                a.query(area, out);
                b.query(area, out);
            }
        }
    }
}

/// Subtract a rectangular overlap without iterating rows or allocating one rule per cell.
fn outside(r: Rect, cut: Rect) -> Vec<Rect> {
    if !r.intersects(cut) {
        return vec![r];
    }
    let top = r.top.max(cut.top);
    let bottom = r.bottom.min(cut.bottom);
    let mut result = vec![];
    if r.top < top {
        result.push(Rect {
            bottom: top - 1,
            ..r
        });
    }
    if bottom < r.bottom {
        result.push(Rect {
            top: bottom + 1,
            ..r
        });
    }
    if r.left < cut.left {
        result.push(Rect {
            top,
            bottom,
            right: cut.left - 1,
            ..r
        });
    }
    if cut.right < r.right {
        result.push(Rect {
            top,
            bottom,
            left: cut.right + 1,
            ..r
        });
    }
    result
}

#[derive(Clone, Debug)]
pub struct Rules {
    sheet: SheetId,
    entries: Vec<Entry>,
    tree: Option<Node>,
}
impl Rules {
    pub fn new(sheet: SheetId) -> Self {
        Self {
            sheet,
            entries: vec![],
            tree: None,
        }
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn protected_rects(&self, sheet: &Sheet) -> Vec<Rect> {
        self.entries
            .iter()
            .filter(|e| {
                matches!(
                    e.rule,
                    Rule::Merge | Rule::Note { .. } | Rule::Anchor { .. }
                )
            })
            .filter_map(|e| e.endpoints.resolve(sheet))
            .collect()
    }
    pub fn shift(
        &mut self,
        before: &Sheet,
        after: &Sheet,
        kind: crate::formula::AxisKind,
        at: u32,
        count: u32,
        insert: bool,
    ) -> Result<(), ModelError> {
        use crate::formula::AxisKind;
        use wenlan_model::sheet::{MAX_COLUMNS, MAX_ROWS};
        let size = match kind {
            AxisKind::Row => MAX_ROWS,
            AxisKind::Column => MAX_COLUMNS,
        };
        if before.id != self.sheet
            || after.id != self.sheet
            || count == 0
            || at.checked_add(count).is_none_or(|n| n > size)
        {
            return Err(err("invalid structural edit for ranges"));
        }
        let mut next = vec![];
        for entry in &self.entries {
            let Some(mut area) = entry.endpoints.resolve(before) else {
                return Err(err("detached range before structural edit"));
            };
            let (first, last) = match kind {
                AxisKind::Row => (&mut area.top, &mut area.bottom),
                AxisKind::Column => (&mut area.left, &mut area.right),
            };
            if insert {
                if *first >= at {
                    *first += count;
                }
                if *last >= at {
                    *last += count;
                }
                if *first >= size {
                    continue;
                }
                *last = (*last).min(size - 1);
            } else if *last >= at {
                let end = at + count;
                if *first >= at && *last < end {
                    continue;
                }
                *first = if *first >= end {
                    *first - count
                } else {
                    (*first).min(at)
                };
                *last = if *last >= end { *last - count } else { at - 1 };
            }
            next.push(Entry {
                endpoints: BoundRect::bind(after, area)?,
                rule: entry.rule.clone(),
            });
        }
        self.entries = next;
        self.refresh(after)
    }
    pub fn pins(&self, sheet: &Sheet) -> Result<Vec<AxisPin>, ModelError> {
        let mut out = vec![];
        for e in &self.entries {
            let role = match e.rule {
                Rule::Merge => PinRole::Merge,
                Rule::List { .. } => PinRole::Validation,
                Rule::Conditional(_) => PinRole::ConditionalFormat,
                Rule::Note { .. } => PinRole::Comment,
                Rule::Anchor { .. } => PinRole::Anchor,
            };
            out.extend(e.endpoints.pins(sheet, role)?);
        }
        Ok(out)
    }
    /// Rebuild after an axis edit. Tombstoned endpoints remain stored and become queryable after undo.
    pub fn refresh(&mut self, sheet: &Sheet) -> Result<(), ModelError> {
        if self.sheet != sheet.id {
            return Err(err("rule sheet mismatch"));
        }
        let mut entries = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| Some((i, e.endpoints.resolve(sheet)?)))
            .collect::<Vec<_>>();
        self.tree = Node::build(&mut entries);
        Ok(())
    }
    fn matches(&self, area: Rect) -> Vec<usize> {
        let mut v = vec![];
        if let Some(t) = &self.tree {
            t.query(area, &mut v);
        }
        v
    }
    pub fn query(&self, area: Rect) -> Vec<&Entry> {
        self.matches(area)
            .into_iter()
            .map(|i| &self.entries[i])
            .collect()
    }
    pub fn apply(&mut self, sheet: &Sheet, area: Rect, rule: Rule) -> Result<(), ModelError> {
        if sheet.id != self.sheet {
            return Err(err("rule sheet mismatch"));
        }
        let bounds = BoundRect::bind(sheet, area)?;
        match &rule {
            Rule::Merge => {
                if area.top == area.bottom && area.left == area.right {
                    return Err(err("merge requires at least two cells"));
                }
                if self
                    .query(area)
                    .iter()
                    .any(|e| matches!(e.rule, Rule::Merge))
                {
                    return Err(err("overlapping merge"));
                }
                for &(row, col) in sheet.cells().keys() {
                    if let Some(a) = sheet.address_of(row, col) {
                        if area.contains(a.row(), a.column())
                            && (a.row(), a.column()) != (area.top, area.left)
                        {
                            return Err(err("merge would hide existing data"));
                        }
                    }
                }
            }
            Rule::List { choices, .. } => {
                let unique = choices.iter().collect::<std::collections::BTreeSet<_>>();
                if choices.is_empty()
                    || unique.len() != choices.len()
                    || choices.iter().any(|s| s.trim().is_empty())
                {
                    return Err(err("invalid validation list"));
                }
                self.subtract(sheet, area, |r| matches!(r, Rule::List { .. }))?;
            }
            Rule::Conditional(c) => c.validate()?,
            Rule::Anchor { label } if label.trim().is_empty() => {
                return Err(err("anchor requires a label"));
            }
            Rule::Anchor { .. } => (),
            Rule::Note { text, .. } => {
                if area.top != area.bottom || area.left != area.right || text.is_empty() {
                    return Err(err("note must address one cell and contain text"));
                }
                self.remove(sheet, area, |r| matches!(r, Rule::Note { .. }))?;
            }
        }
        self.entries.push(Entry {
            endpoints: bounds,
            rule,
        });
        self.refresh(sheet)
    }
    pub fn remove(
        &mut self,
        sheet: &Sheet,
        area: Rect,
        select: impl Fn(&Rule) -> bool,
    ) -> Result<(), ModelError> {
        check(area)?;
        if self.sheet != sheet.id {
            return Err(err("rule sheet mismatch"));
        }
        self.entries.retain(|e| {
            !select(&e.rule)
                || !e
                    .endpoints
                    .resolve(sheet)
                    .is_some_and(|r| r.intersects(area))
        });
        self.refresh(sheet)
    }
    pub fn subtract(
        &mut self,
        sheet: &Sheet,
        area: Rect,
        select: impl Fn(&Rule) -> bool,
    ) -> Result<(), ModelError> {
        check(area)?;
        if self.sheet != sheet.id {
            return Err(err("rule sheet mismatch"));
        }
        let mut next = vec![];
        for e in &self.entries {
            if let Some(r) = e
                .endpoints
                .resolve(sheet)
                .filter(|r| select(&e.rule) && r.intersects(area))
            {
                for r in outside(r, area) {
                    next.push(Entry {
                        endpoints: BoundRect::bind(sheet, r)?,
                        rule: e.rule.clone(),
                    });
                }
            } else {
                next.push(e.clone());
            }
        }
        self.entries = next;
        self.refresh(sheet)
    }
    pub fn fill(&self, row: u32, col: u32, value: &Scalar) -> Option<[u8; 3]> {
        let Scalar::Number(n) = value else {
            return None;
        };
        let mut rules = self
            .query(Rect::new(row, col, row, col).ok()?)
            .into_iter()
            .filter_map(|e| match &e.rule {
                Rule::Conditional(c) if c.accepts(*n) => Some(c),
                _ => None,
            })
            .collect::<Vec<_>>();
        rules.sort_by_key(|c| c.priority);
        for c in rules {
            if c.fill.is_some() || c.stop_if_true {
                return c.fill;
            }
        }
        None
    }
    pub fn validate_write(
        &self,
        sheet: &Sheet,
        row: u32,
        col: u32,
        value: Option<&CellInput>,
    ) -> Result<(), ModelError> {
        if self.sheet != sheet.id {
            return Err(err("rule sheet mismatch"));
        }
        for e in self.query(Rect::new(row, col, row, col)?) {
            match &e.rule {
                Rule::Merge if sheet.ids_at(Address::new(row, col)?) != Some(e.endpoints.first) => {
                    return Err(err("cannot edit the covered cell of a merge"));
                }
                Rule::List {
                    choices,
                    allow_blank,
                } => {
                    let raw = match value {
                        None => String::new(),
                        Some(CellInput::Text(s) | CellInput::Formula(s)) => s.clone(),
                        Some(CellInput::Number(n)) => n.to_string(),
                        Some(CellInput::Boolean(b)) => b.to_string(),
                    };
                    if !(raw.is_empty() && *allow_blank) && !choices.contains(&raw) {
                        return Err(ModelError::new(format!(
                            "cell {} is outside validation list",
                            Address::new(row, col)?
                        )));
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }
    pub fn write_batch(
        &self,
        book: &mut FormulaBook,
        sheet: &Sheet,
        changes: Vec<(u32, u32, Option<CellInput>)>,
    ) -> Result<(), ModelError> {
        for (r, c, v) in &changes {
            self.validate_write(sheet, *r, *c, v.as_ref())?;
        }
        book.set_cells_atomic(sheet.id, changes)
            .map_err(|e| ModelError::new(e.to_string()))
    }
}
