//! Parsed formulas, stable references, sparse rectangle subscriptions and revision-scoped results.
mod eval;
mod functions;
mod projection;
pub use projection::FormulaProjection;
mod structure;
mod syntax;
mod wave3_functions;
use crate::{GridRead, Rect, axis::AxisIndex};
use eval::{Area, Fault, Runtime};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
};
pub use structure::{AxisKind, RemovedSheet, StructureUndo};
use syntax::{End, Formula, Reference, column_name};
pub use wave3_functions::SUPPORTED_FUNCTIONS;
use wenlan_model::{
    ModelError, Validate,
    id::SheetId,
    sheet::{CellInput, ColId, MAX_COLUMNS, MAX_ROWS, RowId, Sheet, Workbook},
};
pub type CalcError = ModelError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormulaError {
    Ref,
    Div0,
    Value,
    Name,
    Num,
    Na,
    Null,
    Cycle,
    Limit,
}
impl FormulaError {
    pub const ALL: [Self; 9] = [
        Self::Ref,
        Self::Div0,
        Self::Value,
        Self::Name,
        Self::Num,
        Self::Na,
        Self::Null,
        Self::Cycle,
        Self::Limit,
    ];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ref => "#REF!",
            Self::Div0 => "#DIV/0!",
            Self::Value => "#VALUE!",
            Self::Name => "#NAME?",
            Self::Num => "#NUM!",
            Self::Na => "#N/A",
            Self::Null => "#NULL!",
            Self::Cycle => "#CYCLE!",
            Self::Limit => "#LIMIT!",
        }
    }
}
impl fmt::Display for FormulaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Scalar {
    Blank,
    Number(f64),
    Text(String),
    Boolean(bool),
    Error(FormulaError),
}
impl Scalar {
    fn number(n: f64) -> Self {
        if n.is_finite() {
            Self::Number(n)
        } else {
            Self::Error(FormulaError::Num)
        }
    }
    fn zero_if_blank(self) -> Self {
        if self == Self::Blank {
            Self::Number(0.)
        } else {
            self
        }
    }
}
impl fmt::Display for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blank => Ok(()),
            Self::Number(v) => write!(f, "{v}"),
            Self::Text(v) => f.write_str(v),
            Self::Boolean(v) => f.write_str(if *v { "TRUE" } else { "FALSE" }),
            Self::Error(e) => write!(f, "{e}"),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Cell(SheetId, RowId, ColId);
struct SheetState {
    name: String,
    rows: AxisIndex,
    cols: AxisIndex,
    positions: BTreeMap<u32, BTreeMap<u32, Cell>>,
}
#[derive(Clone)]
enum Entry {
    Number(f64),
    Boolean(bool),
    Text(String),
    Formula(Formula),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Watch {
    Point(Cell),
    Area(SheetId, Rect),
}
#[derive(Default)]
struct Dependencies {
    by_formula: BTreeMap<Cell, BTreeSet<Watch>>,
    points: BTreeMap<Cell, BTreeSet<Cell>>,
    // Rectangles are stored once per canonical row-tree segment (at most 40).
    areas: BTreeMap<(SheetId, u32), BTreeSet<(u32, u32, Cell, Rect)>>,
}
fn segments(mut a: u32, mut b: u32, mut visit: impl FnMut(u32)) {
    a += MAX_ROWS;
    b += MAX_ROWS + 1;
    while a < b {
        if a % 2 == 1 {
            visit(a);
            a += 1
        }
        if b % 2 == 1 {
            b -= 1;
            visit(b)
        }
        a /= 2;
        b /= 2;
    }
}
impl Dependencies {
    fn change(&mut self, user: Cell, w: Watch, add: bool) {
        match w {
            Watch::Point(cell) => {
                if add {
                    self.points.entry(cell).or_default().insert(user);
                } else if let Some(list) = self.points.get_mut(&cell) {
                    list.remove(&user);
                    if list.is_empty() {
                        self.points.remove(&cell);
                    }
                }
            }
            Watch::Area(sheet, r) => segments(r.top, r.bottom, |segment| {
                let key = (sheet, segment);
                let value = (r.left, r.right, user, r);
                if add {
                    self.areas.entry(key).or_default().insert(value);
                } else if let Some(list) = self.areas.get_mut(&key) {
                    list.remove(&value);
                    if list.is_empty() {
                        self.areas.remove(&key);
                    }
                }
            }),
        }
    }
    fn remove(&mut self, user: Cell) {
        if let Some(watches) = self.by_formula.remove(&user) {
            for w in watches {
                self.change(user, w, false)
            }
        }
    }
    fn register(&mut self, user: Cell, watches: BTreeSet<Watch>) {
        for w in &watches {
            self.change(user, *w, true)
        }
        self.by_formula.insert(user, watches);
    }
    fn users(&self, key: Cell, row: u32, col: u32, out: &mut VecDeque<Cell>) {
        if let Some(list) = self.points.get(&key) {
            out.extend(list)
        }
        let mut node = MAX_ROWS + row;
        while node > 0 {
            if let Some(records) = self.areas.get(&(key.0, node)) {
                for (left, right, user, _) in records {
                    if *left > col {
                        break;
                    }
                    if col <= *right {
                        out.push_back(*user)
                    }
                }
            }
            node /= 2;
        }
    }
}
#[derive(Default, Debug)]
pub struct RecalcStats {
    pub revision: u64,
    pub evaluated: usize,
    pub evaluated_cells: Vec<(SheetId, RowId, ColId)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DependencyStats {
    pub point_edges: usize,
    pub range_subscriptions: usize,
    pub range_segments: usize,
}
pub struct FormulaBook {
    scope: Arc<()>,
    excel_count_criteria: bool,
    active: SheetId,
    order: Vec<SheetId>,
    sheets: BTreeMap<SheetId, SheetState>,
    names: BTreeMap<String, SheetId>,
    entries: BTreeMap<Cell, Entry>,
    cache: BTreeMap<Cell, Scalar>,
    dirty: BTreeSet<Cell>,
    deps: Dependencies,
    // Includes evaluated reference tokens whose targets are currently #REF!.
    active_refs: BTreeMap<Cell, BTreeSet<usize>>,
    revision: u64,
    state: u64,
    allocated: BTreeSet<u128>,
}
impl FormulaBook {
    pub fn dependency_stats(&self) -> DependencyStats {
        let point_edges = self.deps.points.values().map(BTreeSet::len).sum();
        let range_subscriptions = self
            .deps
            .by_formula
            .values()
            .flatten()
            .filter(|w| matches!(w, Watch::Area(..)))
            .count();
        let range_segments = self.deps.areas.values().map(BTreeSet::len).sum();
        DependencyStats {
            point_edges,
            range_subscriptions,
            range_segments,
        }
    }
    pub fn from_model(model: &Workbook) -> Result<Self, CalcError> {
        Self::with_count_criteria(model, false)
    }
    /// SpreadsheetML uses Excel's range-cell semantics for numeric COUNTIF(S).
    /// Existing local workspaces keep the YanYe v0.10.0 calculation contract.
    pub fn from_excel_model(model: &Workbook) -> Result<Self, CalcError> {
        Self::with_count_criteria(model, true)
    }
    fn with_count_criteria(
        model: &Workbook,
        excel_count_criteria: bool,
    ) -> Result<Self, CalcError> {
        model.validate()?;
        let mut book = Self {
            scope: Arc::new(()),
            excel_count_criteria,
            active: model.active,
            order: vec![],
            sheets: BTreeMap::new(),
            names: BTreeMap::new(),
            entries: BTreeMap::new(),
            cache: BTreeMap::new(),
            dirty: BTreeSet::new(),
            deps: Dependencies::default(),
            active_refs: BTreeMap::new(),
            revision: 0,
            state: 0,
            allocated: BTreeSet::new(),
        };
        for sheet in &model.sheets {
            book.allocated.insert(sheet.id.get());
            book.allocated.extend(
                sheet
                    .rows
                    .runs
                    .iter()
                    .chain(&sheet.columns.runs)
                    .map(|r| r.id.get()),
            );
            book.names.insert(sheet.name.to_lowercase(), sheet.id);
            book.order.push(sheet.id);
            book.sheets.insert(
                sheet.id,
                SheetState {
                    name: sheet.name.clone(),
                    rows: AxisIndex::from_model(&sheet.rows, 22)?,
                    cols: AxisIndex::from_model(&sheet.columns, 88)?,
                    positions: BTreeMap::new(),
                },
            );
        }
        for sheet in &model.sheets {
            for (&(row, col), value) in sheet.cells() {
                let cell = Cell(sheet.id, row, col);
                let (r, c) = book
                    .address_of(sheet.id, row, col)
                    .ok_or_else(|| ModelError::new("unmapped model cell"))?;
                let entry = book.compile(sheet.id, value.clone());
                book.sheets
                    .get_mut(&sheet.id)
                    .ok_or_else(|| ModelError::new("cell sheet is missing"))?
                    .positions
                    .entry(r)
                    .or_default()
                    .insert(c, cell);
                book.entries.insert(cell, entry);
            }
        }
        book.rebuild_dependencies();
        Ok(book)
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub(crate) fn is_formula_cell(&self, sheet: SheetId, r: u32, c: u32) -> bool {
        self.key(sheet, r, c)
            .is_some_and(|k| matches!(self.entries.get(&k), Some(Entry::Formula(_))))
    }
    fn advance(&mut self) {
        self.revision += 1;
        self.state = self.revision;
    }
    pub fn sheet_ids(&self) -> &[SheetId] {
        &self.order
    }
    pub fn sheet_name(&self, id: SheetId) -> Option<&str> {
        self.sheets.get(&id).map(|s| s.name.as_str())
    }
    pub fn rows(&self, id: SheetId) -> Option<&AxisIndex> {
        Some(&self.sheets.get(&id)?.rows)
    }
    pub fn columns(&self, id: SheetId) -> Option<&AxisIndex> {
        Some(&self.sheets.get(&id)?.cols)
    }
    pub fn ids_at(&self, sheet: SheetId, row: u32, col: u32) -> Option<(RowId, ColId)> {
        let s = self.sheets.get(&sheet)?;
        let (run, offset) = s.rows.id_at(row)?;
        let row = RowId { run, offset };
        let (run, offset) = s.cols.id_at(col)?;
        Some((row, ColId { run, offset }))
    }
    pub fn address_of(&self, sheet: SheetId, row: RowId, col: ColId) -> Option<(u32, u32)> {
        let s = self.sheets.get(&sheet)?;
        Some((
            s.rows.rank(row.run, row.offset)?,
            s.cols.rank(col.run, col.offset)?,
        ))
    }
    fn key(&self, sheet: SheetId, r: u32, c: u32) -> Option<Cell> {
        let (row, col) = self.ids_at(sheet, r, c)?;
        Some(Cell(sheet, row, col))
    }
    fn compile(&self, sheet: SheetId, input: CellInput) -> Entry {
        match input {
            CellInput::Number(n) => Entry::Number(n),
            CellInput::Boolean(b) => Entry::Boolean(b),
            CellInput::Text(s) => Entry::Text(s),
            CellInput::Formula(s) => {
                let mut f = Formula::parse(s);
                for r in &mut f.refs {
                    r.sheet = match &r.qualifier {
                        Some(name) => self.names.get(&name.to_lowercase()).copied(),
                        None => Some(sheet),
                    };
                    if let Some(s) = r.sheet.and_then(|id| self.sheets.get(&id)) {
                        r.original_name = Some(s.name.clone());
                        for e in std::iter::once(&mut r.start).chain(r.end.iter_mut()) {
                            if let Some(x) = &mut e.col {
                                x.id = s.cols.id_at(x.rank)
                            }
                            if let Some(y) = &mut e.row {
                                y.id = s.rows.id_at(y.rank)
                            }
                        }
                    }
                }
                Entry::Formula(f)
            }
        }
    }
    fn coords(&self, sheet: SheetId, e: End) -> Option<(Option<u32>, Option<u32>)> {
        let s = self.sheets.get(&sheet)?;
        let rank = |c: Option<syntax::Coord>, axis: &AxisIndex| -> Option<Option<u32>> {
            match c {
                None => Some(None),
                Some(v) => {
                    let (run, off) = v.id?;
                    Some(Some(axis.rank(run, off)?))
                }
            }
        };
        Some((rank(e.row, &s.rows)?, rank(e.col, &s.cols)?))
    }
    fn area(&self, r: &Reference) -> Option<Area> {
        let sheet = r.sheet?;
        let (r1, c1) = self.coords(sheet, r.start)?;
        let (r2, c2) = self.coords(sheet, r.end.unwrap_or(r.start))?;
        Some(Area {
            sheet,
            rect: Rect {
                top: r1.unwrap_or(0).min(r2.unwrap_or(0)),
                left: c1.unwrap_or(0).min(c2.unwrap_or(0)),
                bottom: r1.unwrap_or(MAX_ROWS - 1).max(r2.unwrap_or(MAX_ROWS - 1)),
                right: c1
                    .unwrap_or(MAX_COLUMNS - 1)
                    .max(c2.unwrap_or(MAX_COLUMNS - 1)),
            },
        })
    }
    fn watches(&self, cell: Cell) -> BTreeSet<Watch> {
        let Some(Entry::Formula(f)) = self.entries.get(&cell) else {
            return BTreeSet::new();
        };
        f.refs
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                self.active_refs
                    .get(&cell)
                    .is_none_or(|active| active.contains(i))
            })
            .map(|(_, r)| r)
            .filter_map(|r| {
                let a = self.area(r)?;
                if r.end.is_some() {
                    Some(Watch::Area(a.sheet, a.rect))
                } else {
                    Some(Watch::Point(self.key(a.sheet, a.rect.top, a.rect.left)?))
                }
            })
            .collect()
    }
    fn rebuild_dependencies(&mut self) {
        self.deps = Dependencies::default();
        self.dirty.clear();
        self.cache.clear();
        self.active_refs.clear();
        for (&key, entry) in &self.entries {
            if matches!(entry, Entry::Formula(_)) {
                let watches = self.watches(key);
                self.deps.register(key, watches);
                self.dirty.insert(key);
            }
        }
    }
    fn cached(&self, cell: Cell) -> Scalar {
        match self.entries.get(&cell) {
            Some(Entry::Number(n)) => Scalar::Number(*n),
            Some(Entry::Boolean(b)) => Scalar::Boolean(*b),
            Some(Entry::Text(s)) => Scalar::Text(s.clone()),
            Some(Entry::Formula(_)) => self.cache.get(&cell).cloned().unwrap_or(Scalar::Blank),
            None => Scalar::Blank,
        }
    }
    fn for_cells<X>(
        &self,
        sheet: SheetId,
        area: Rect,
        mut visit: impl FnMut(u32, u32, Cell) -> Result<(), X>,
    ) -> Result<(), X> {
        if area.top <= area.bottom
            && area.left <= area.right
            && let Some(s) = self.sheets.get(&sheet)
        {
            for (&r, cols) in s.positions.range(area.top..=area.bottom) {
                for (&c, &key) in cols.range(area.left..=area.right) {
                    visit(r, c, key)?;
                }
            }
        }
        Ok(())
    }
    pub fn input_positions(&self, sheet: SheetId, area: Rect) -> Vec<(u32, u32)> {
        let mut out = vec![];
        let _: Result<(), ()> = self.for_cells(sheet, area, |r, c, _| {
            out.push((r, c));
            Ok(())
        });
        out
    }
    fn render(&self, f: &Formula, delta: (i64, i64)) -> String {
        let mut result = String::with_capacity(f.source.len());
        let mut prev = 0;
        for r in &f.refs {
            result.push_str(&f.source[prev..r.span.start]);
            prev = r.span.end;
            let rewrite = || -> Option<String> {
                if r.sheet.is_none() && delta == (0, 0) {
                    return Some(f.source[r.span.clone()].into());
                }
                let sheet = r.sheet?;
                let name = self.sheet_name(sheet)?;
                let mut unchanged =
                    r.qualifier.is_none() || r.original_name.as_deref() == Some(name);
                let mut parts = Vec::new();
                for e in std::iter::once(r.start).chain(r.end) {
                    let (row, col) = self.coords(sheet, e)?;
                    let mut s = String::new();
                    for (a, rank, shift, limit, is_col) in [
                        (e.col, col, delta.1, MAX_COLUMNS, true),
                        (e.row, row, delta.0, MAX_ROWS, false),
                    ] {
                        if let (Some(a), Some(rank)) = (a, rank) {
                            let rank = i64::from(rank) + if a.absolute { 0 } else { shift };
                            if !(0..i64::from(limit)).contains(&rank) {
                                return None;
                            }
                            unchanged &= a.rank == rank as u32;
                            if a.absolute {
                                s.push('$')
                            }
                            if is_col {
                                s.push_str(&column_name(rank as u32))
                            } else {
                                s.push_str(&(rank + 1).to_string())
                            }
                        }
                    }
                    parts.push(s);
                }
                if unchanged {
                    return Some(f.source[r.span.clone()].into());
                }
                let qualifier = if r.qualifier.is_some() {
                    if r.original_name.as_deref() == Some(name) {
                        format!("{}!", f.source[r.span.clone()].rsplit_once('!')?.0)
                    } else {
                        format!("'{}'!", name.replace('\'', "''"))
                    }
                } else {
                    String::new()
                };
                Some(qualifier + &parts.join(":"))
            };
            result.push_str(&rewrite().unwrap_or_else(|| "#REF!".into()));
        }
        result.push_str(&f.source[prev..]);
        result
    }
    fn input(&self, e: &Entry, delta: (i64, i64)) -> CellInput {
        match e {
            Entry::Formula(f) => CellInput::Formula(self.render(f, delta)),
            Entry::Number(n) => CellInput::Number(*n),
            Entry::Boolean(b) => CellInput::Boolean(*b),
            Entry::Text(s) => CellInput::Text(s.clone()),
        }
    }
    pub fn cell_input(&self, sheet: SheetId, row: u32, col: u32) -> Option<CellInput> {
        self.entries
            .get(&self.key(sheet, row, col)?)
            .map(|e| self.input(e, (0, 0)))
    }
    pub fn copy_formula(
        &self,
        sheet: SheetId,
        source: (u32, u32),
        dest: (u32, u32),
    ) -> Result<Option<CellInput>, CalcError> {
        let key = self
            .key(sheet, source.0, source.1)
            .ok_or_else(|| ModelError::new("source outside sheet"))?;
        self.key(sheet, dest.0, dest.1)
            .ok_or_else(|| ModelError::new("destination outside sheet"))?;
        Ok(self.entries.get(&key).map(|e| {
            self.input(
                e,
                (
                    i64::from(dest.0) - i64::from(source.0),
                    i64::from(dest.1) - i64::from(source.1),
                ),
            )
        }))
    }
    pub fn set_cell(
        &mut self,
        sheet: SheetId,
        r: u32,
        c: u32,
        value: Option<CellInput>,
    ) -> Result<(), CalcError> {
        self.set_cells_atomic(sheet, vec![(r, c, value)])
    }
    pub fn set_cells_atomic(
        &mut self,
        sheet: SheetId,
        changes: Vec<(u32, u32, Option<CellInput>)>,
    ) -> Result<(), CalcError> {
        let mut edits = BTreeMap::new();
        for (r, c, value) in changes {
            let k = self
                .key(sheet, r, c)
                .ok_or_else(|| ModelError::new("cell outside worksheet"))?;
            if let Some(v) = &value {
                v.validate()?
            }
            edits.insert(k, (r, c, value));
        }
        let mut queue = VecDeque::new();
        for (k, (r, c, input)) in edits {
            if input == self.cell_input(sheet, r, c) {
                continue;
            }
            self.replace_entry(k, r, c, input.map(|value| self.compile(sheet, value)));
            queue.push_back(k);
        }
        self.invalidate(queue);
        Ok(())
    }
    fn replace_entry(&mut self, k: Cell, r: u32, c: u32, entry: Option<Entry>) {
        let Some(sheet) = self.sheets.get_mut(&k.0) else {
            return;
        };
        self.deps.remove(k);
        self.active_refs.remove(&k);
        self.dirty.remove(&k);
        self.cache.remove(&k);
        if let Some(e) = entry {
            let formula = matches!(e, Entry::Formula(_));
            self.entries.insert(k, e);
            sheet.positions.entry(r).or_default().insert(c, k);
            if formula {
                self.deps.register(k, self.watches(k));
                self.dirty.insert(k);
            }
        } else {
            self.entries.remove(&k);
            let rows = &mut sheet.positions;
            if let Some(cols) = rows.get_mut(&r) {
                cols.remove(&c);
                if cols.is_empty() {
                    rows.remove(&r);
                }
            }
        }
    }
    fn invalidate(&mut self, mut queue: VecDeque<Cell>) {
        if !queue.is_empty() {
            self.advance()
        }
        let mut seen = BTreeSet::new();
        while let Some(k) = queue.pop_front() {
            if !seen.insert(k) {
                continue;
            }
            if matches!(self.entries.get(&k), Some(Entry::Formula(_))) {
                self.dirty.insert(k);
            }
            if let Some((r, c)) = self.address_of(k.0, k.1, k.2) {
                self.deps.users(k, r, c, &mut queue)
            }
        }
    }
    pub fn recalculate(&mut self) -> RecalcStats {
        self.recalculate_at(self.revision, &AtomicBool::new(false))
            .expect("current revision without cancellation")
    }
    /// Results and counters become visible together only if the captured
    /// revision is still current and the job has not been canceled.
    pub fn recalculate_at(
        &mut self,
        revision: u64,
        cancel: &AtomicBool,
    ) -> Result<RecalcStats, CalcError> {
        let pending = self.prepare_calculation(revision, cancel)?;
        self.publish_calculation(pending, cancel)
    }
    /// The read phase does not change the cache. Its result can be handed back
    /// to the document owner after the worker releases the read snapshot.
    pub fn prepare_calculation(
        &self,
        revision: u64,
        cancel: &AtomicBool,
    ) -> Result<PendingCalculation, CalcError> {
        if revision != self.revision {
            return Err(ModelError::new("stale calculation revision"));
        }
        let check = || {
            if cancel.load(Ordering::Acquire) {
                Err(ModelError::new("formula calculation cancelled"))
            } else {
                Ok(())
            }
        };
        check()?;
        let mut seen = BTreeSet::new();
        let mut order = Vec::new();
        for &root in &self.dirty {
            let mut stack = vec![(root, false)];
            while let Some((cell, finish)) = stack.pop() {
                check()?;
                if finish {
                    order.push(cell);
                    continue;
                }
                if !seen.insert(cell) {
                    continue;
                }
                stack.push((cell, true));
                if let Some(watches) = self.deps.by_formula.get(&cell) {
                    for w in watches {
                        match w {
                            Watch::Point(k) if self.dirty.contains(k) => stack.push((*k, false)),
                            Watch::Area(sheet, rect) => {
                                self.for_cells(*sheet, *rect, |_, _, k| {
                                    check()?;
                                    if self.dirty.contains(&k) {
                                        stack.push((k, false))
                                    }
                                    Ok::<_, CalcError>(())
                                })?
                            }
                            _ => (),
                        }
                    }
                }
            }
        }
        let mut staged = BTreeMap::new();
        let mut watches = BTreeMap::new();
        let mut visiting = BTreeSet::new();
        let mut stats = RecalcStats {
            revision,
            ..Default::default()
        };
        for root in order {
            if staged.contains_key(&root) {
                continue;
            }
            let mut stack = vec![root];
            while let Some(&cell) = stack.last() {
                check()?;
                visiting.insert(cell);
                let Some(Entry::Formula(f)) = self.entries.get(&cell) else {
                    return Err(ModelError::new("missing dirty formula").into());
                };
                let active = RefCell::new(BTreeSet::new());
                match (Runtime {
                    book: self,
                    staged: &staged,
                    visiting: &visiting,
                    cancel,
                    active: &active,
                })
                .evaluate(f)
                {
                    Err(Fault::Need(k)) => {
                        stack.push(k);
                        continue;
                    }
                    Err(Fault::Cancel) => {
                        return Err(ModelError::new("formula calculation cancelled"));
                    }
                    Err(Fault::Error(e)) => {
                        staged.insert(cell, Scalar::Error(e));
                    }
                    Ok(value) => {
                        staged.insert(cell, value);
                    }
                }
                watches.insert(cell, active.into_inner());
                visiting.remove(&cell);
                stack.pop();
                stats.evaluated += 1;
                stats.evaluated_cells.push((cell.0, cell.1, cell.2));
            }
        }
        check()?;
        Ok(PendingCalculation {
            scope: self.scope.clone(),
            stats,
            staged,
            watches,
        })
    }
    pub fn publish_calculation(
        &mut self,
        pending: PendingCalculation,
        cancel: &AtomicBool,
    ) -> Result<RecalcStats, CalcError> {
        if !Arc::ptr_eq(&self.scope, &pending.scope) || pending.stats.revision != self.revision {
            return Err(ModelError::new("stale calculation result"));
        }
        if cancel.load(Ordering::Acquire) {
            return Err(ModelError::new("formula calculation cancelled"));
        }
        for (key, value) in pending.staged {
            self.cache.insert(key, value);
        }
        for (key, indices) in pending.watches {
            self.active_refs.insert(key, indices);
            let active = self.watches(key);
            if self.deps.by_formula.get(&key) != Some(&active) {
                self.deps.remove(key);
                self.deps.register(key, active);
            }
        }
        self.dirty.clear();
        Ok(pending.stats)
    }
    pub fn to_model(&self) -> Result<Workbook, CalcError> {
        let mut sheets = vec![];
        for &id in &self.order {
            let s = &self.sheets[&id];
            let mut cells = BTreeMap::new();
            for cols in s.positions.values() {
                for key in cols.values() {
                    cells.insert((key.1, key.2), self.input(&self.entries[key], (0, 0)));
                }
            }
            sheets.push(Sheet::from_cells(
                id,
                s.name.clone(),
                s.rows.to_model(),
                s.cols.to_model(),
                cells,
            )?);
        }
        Ok(Workbook {
            active: self.active,
            sheets,
        })
    }
}
pub struct PendingCalculation {
    scope: Arc<()>,
    stats: RecalcStats,
    staged: BTreeMap<Cell, Scalar>,
    watches: BTreeMap<Cell, BTreeSet<usize>>,
}
impl GridRead for FormulaBook {
    fn stable_position(&self, sheet: SheetId, row: RowId, col: ColId) -> Option<(u32, u32)> {
        self.address_of(sheet, row, col)
    }
    fn cell(&self, sheet: SheetId, r: u32, c: u32) -> Scalar {
        self.key(sheet, r, c)
            .map(|k| self.cached(k))
            .unwrap_or(Scalar::Error(FormulaError::Ref))
    }
    fn visit(&self, sheet: SheetId, area: Rect, visitor: &mut dyn FnMut(u32, u32, Scalar)) {
        let _: Result<(), ()> = self.for_cells(sheet, area, |r, c, k| {
            visitor(r, c, self.cached(k));
            Ok(())
        });
    }
    fn visit_while(
        &self,
        sheet: SheetId,
        area: Rect,
        visitor: &mut dyn FnMut(u32, u32, Scalar) -> bool,
    ) {
        let _: Result<(), ()> = self.for_cells(sheet, area, |r, c, key| {
            visitor(r, c, self.cached(key)).then_some(()).ok_or(())
        });
    }
}
