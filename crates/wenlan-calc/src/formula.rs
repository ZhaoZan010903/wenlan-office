//! Parsed formulas, stable references, sparse rectangle subscriptions and revision-scoped results.
mod arrays;
mod eval;
mod functions;
pub(crate) use functions::excel_serial_to_ymd;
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
    Spill,
    Calc,
}
impl FormulaError {
    pub const ALL: [Self; 11] = [
        Self::Ref,
        Self::Div0,
        Self::Value,
        Self::Name,
        Self::Num,
        Self::Na,
        Self::Null,
        Self::Cycle,
        Self::Limit,
        Self::Spill,
        Self::Calc,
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
            Self::Spill => "#SPILL!",
            Self::Calc => "#CALC!",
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Cell(SheetId, RowId, ColId);
#[derive(Clone)]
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
#[derive(Default, Clone)]
struct Dependencies {
    by_formula: BTreeMap<Cell, BTreeSet<Watch>>,
    points: BTreeMap<Cell, BTreeSet<Cell>>,
    // Rectangles are stored once per canonical row-tree segment (at most 40).
    areas: BTreeMap<(SheetId, u32), BTreeMap<u32, BTreeSet<(Cell, Rect)>>>,
}
fn segments(mut a: u32, mut b: u32, base: u32, mut visit: impl FnMut(u32)) {
    a += base;
    b += base + 1;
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
            Watch::Area(sheet, r) => segments(r.top, r.bottom, MAX_ROWS, |row| {
                let key = (sheet, row);
                if add {
                    let cols = self.areas.entry(key).or_default();
                    segments(r.left, r.right, MAX_COLUMNS, |col| {
                        cols.entry(col).or_default().insert((user, r));
                    });
                } else if let Some(cols) = self.areas.get_mut(&key) {
                    segments(r.left, r.right, MAX_COLUMNS, |col| {
                        if let Some(m) = cols.get_mut(&col) {
                            m.remove(&(user, r));
                            if m.is_empty() {
                                cols.remove(&col);
                            }
                        }
                    });
                    if cols.is_empty() {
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
                let mut column = MAX_COLUMNS + col;
                while column > 0 {
                    if let Some(found) = records.get(&column) {
                        out.extend(found.iter().map(|(user, _)| *user));
                    }
                    column /= 2;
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
/// A reversible atomic input batch. Revision numbers keep increasing while the
/// undo cursor returns to its predecessor, including surrounding axis edits.
#[derive(Clone)]
pub struct CellDelta {
    scope: Arc<()>,
    sheet: SheetId,
    before: u64,
    after: u64,
    values: Vec<(u32, u32, Option<CellInput>)>,
}
#[derive(Clone)]
pub struct FormulaBook {
    calculation_tip: Arc<()>,
    scope: Arc<()>,
    excel_count_criteria: bool,
    epoch_offset: i64,
    definitions: BTreeMap<(Option<SheetId>, String), Formula>,
    volatile: BTreeSet<Cell>,
    iteration: Option<(usize, f64)>,
    spills: Arc<arrays::Spills>,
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
        let range_segments = self
            .deps
            .areas
            .values()
            .flat_map(|cols| cols.values())
            .map(BTreeSet::len)
            .sum();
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
            calculation_tip: Arc::new(()),
            excel_count_criteria,
            epoch_offset: 0,
            definitions: BTreeMap::new(),
            volatile: BTreeSet::new(),
            iteration: None,
            spills: Default::default(),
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
        self.calculation_tip = Arc::new(());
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
    fn bind_reference(&self, r: &mut Reference, local: Option<SheetId>) {
        r.sheet = match &r.qualifier {
            Some(name) => self.names.get(&name.to_lowercase()).copied(),
            None => local,
        };
        if let Some(s) = r.sheet.and_then(|id| self.sheets.get(&id)) {
            r.original_name = Some(s.name.clone());
            for e in std::iter::once(&mut r.start).chain(r.end.iter_mut()) {
                if let Some(x) = &mut e.col {
                    x.id = s.cols.id_at(x.rank);
                }
                if let Some(y) = &mut e.row {
                    y.id = s.rows.id_at(y.rank);
                }
            }
        }
    }
    fn compile(&self, sheet: SheetId, input: CellInput) -> Entry {
        match input {
            CellInput::Number(n) => Entry::Number(n),
            CellInput::Boolean(b) => Entry::Boolean(b),
            CellInput::Text(s) => Entry::Text(s),
            CellInput::Formula(s) => {
                let mut f = Formula::parse(s);
                for e in &mut f.expr {
                    if let syntax::Expr::Name(scope, name, span) = e {
                        let local = match scope {
                            Some(qualifier) => {
                                let Some(id) = self.names.get(&qualifier.to_lowercase()) else {
                                    *e = syntax::Expr::Value(Scalar::Error(FormulaError::Ref));
                                    continue;
                                };
                                Some(*id)
                            }
                            None => Some(sheet),
                        };
                        let key = name.to_lowercase();
                        if let Some(def) = self
                            .definitions
                            .get(&(local, key.clone()))
                            .or_else(|| self.definitions.get(&(None, key)))
                        {
                            match &def.expr[def.root] {
                                syntax::Expr::Ref(i) => {
                                    let mut r = def.refs[*i].clone();
                                    if r.sheet.is_none() && r.qualifier.is_none() {
                                        self.bind_reference(&mut r, Some(sheet));
                                    }
                                    r.span = span.clone();
                                    r.named = true;
                                    let index = f.refs.len();
                                    f.refs.push(r);
                                    *e = syntax::Expr::Ref(index);
                                }
                                syntax::Expr::Value(value) => {
                                    *e = syntax::Expr::Value(value.clone())
                                }
                                _ => {}
                            }
                        }
                    }
                }
                for r in &mut f.refs {
                    if !r.named {
                        self.bind_reference(r, Some(sheet));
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
    /// Bind named ranges before recalculating imported formulas. Built-in print
    /// names and expression-valued names are not cell ranges.
    pub fn set_defined_names(&mut self, names: &[(Option<SheetId>, String, String)]) {
        self.definitions.clear();
        for (scope, name, text) in names {
            let mut parsed = Formula::parse(format!("={}", text.trim_start_matches('=')));
            match parsed.expr[parsed.root] {
                syntax::Expr::Ref(i) => self.bind_reference(&mut parsed.refs[i], *scope),
                syntax::Expr::Value(Scalar::Error(FormulaError::Ref)) => {}
                _ => continue,
            }
            self.definitions
                .insert((*scope, name.to_lowercase()), parsed);
        }
        let formulas = self
            .entries
            .iter()
            .filter_map(|(k, e)| match e {
                Entry::Formula(f) => Some((*k, f.source.clone())),
                _ => None,
            })
            .collect::<Vec<_>>();
        for (key, source) in formulas {
            let entry = self.compile(key.0, CellInput::Formula(source));
            self.entries.insert(key, entry);
        }
        self.advance();
        self.rebuild_dependencies();
    }
    /// Serialize a bound range after a rename or an axis edit without losing its authored name.
    pub fn defined_name_expression(&self, scope: Option<SheetId>, name: &str) -> Option<String> {
        let formula = self.definitions.get(&(scope, name.to_lowercase()))?;
        Some(
            self.render(formula, (0, 0))
                .trim_start_matches('=')
                .to_owned(),
        )
    }
    /// A calendar-valued result is published in the same date system as the authored cells.
    pub fn set_date1904(&mut self, enabled: bool) {
        let offset = if enabled { 1462 } else { 0 };
        if self.epoch_offset != offset {
            self.epoch_offset = offset;
            self.advance();
            self.rebuild_dependencies();
        }
    }
    pub fn recalculate_volatile(&mut self) -> RecalcStats {
        self.invalidate(self.volatile.iter().copied().collect());
        self.recalculate()
    }
    /// None preserves strict cycle errors. Invalid limits never modify the configuration.
    pub fn set_iteration(&mut self, config: Option<(usize, f64)>) -> Result<(), CalcError> {
        if config.is_some_and(|(n, e)| n == 0 || n > 100_000 || !e.is_finite() || e <= 0.) {
            return Err(ModelError::new("invalid iteration limits"));
        }
        self.iteration = config;
        self.advance();
        self.rebuild_dependencies();
        Ok(())
    }
    fn volatile_formula(entry: &Entry) -> bool {
        matches!(entry,Entry::Formula(f) if f.expr.iter().any(|e|matches!(e,syntax::Expr::Call(n,_) if matches!(n.as_str(),"TODAY"|"NOW"|"RAND"|"RANDBETWEEN"))))
    }
    fn rebuild_dependencies(&mut self) {
        self.volatile.clear();
        self.spills = Default::default();
        self.deps = Dependencies::default();
        self.dirty.clear();
        self.cache.clear();
        self.active_refs.clear();
        for (&key, entry) in &self.entries {
            if Self::volatile_formula(entry) {
                self.volatile.insert(key);
            }
            if matches!(entry, Entry::Formula(_)) {
                let watches = self.watches(key);
                self.deps.register(key, watches);
                self.dirty.insert(key);
            }
        }
    }
    pub fn spill_extent(&self, sheet: SheetId) -> Option<(u32, u32)> {
        self.spills
            .area
            .iter()
            .filter(|(k, _)| {
                k.0 == sheet && !matches!(self.cached(**k), Scalar::Error(FormulaError::Spill))
            })
            .map(|(_, r)| (r.bottom, r.right))
            .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
    }
    pub fn spill_owner(&self, sheet: SheetId, r: u32, c: u32) -> Option<(u32, u32)> {
        let (owner, _) = self.spills.values.get(&(sheet, r, c))?;
        self.address_of(sheet, owner.1, owner.2)
    }
    fn cached(&self, cell: Cell) -> Scalar {
        if !self.spills.values.is_empty()
            && let Some((r, c)) = self.address_of(cell.0, cell.1, cell.2)
            && let Some((_, v)) = self.spills.values.get(&(cell.0, r, c))
        {
            return v.clone();
        }
        self.authored_value(cell)
    }
    fn authored_value(&self, cell: Cell) -> Scalar {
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
        for r in f.refs.iter().filter(|r| !r.named) {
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
    pub fn edit_cells(
        &mut self,
        sheet: SheetId,
        values: Vec<(u32, u32, Option<CellInput>)>,
    ) -> Result<CellDelta, CalcError> {
        let before = self.state;
        let mut inverse = BTreeMap::new();
        for (r, c, _) in &values {
            inverse
                .entry((*r, *c))
                .or_insert_with(|| self.cell_input(sheet, *r, *c));
        }
        self.set_cells_atomic(sheet, values)?;
        Ok(CellDelta {
            scope: self.scope.clone(),
            sheet,
            before,
            after: self.state,
            values: inverse.into_iter().map(|((r, c), v)| (r, c, v)).collect(),
        })
    }
    pub fn swap_cells(&mut self, delta: &mut CellDelta) -> Result<(), CalcError> {
        if !Arc::ptr_eq(&self.scope, &delta.scope) || self.state != delta.after {
            return Err(ModelError::new("stale cell undo"));
        }
        let inverse = delta
            .values
            .iter()
            .map(|(r, c, _)| (*r, *c, self.cell_input(delta.sheet, *r, *c)))
            .collect();
        self.set_cells_atomic(delta.sheet, delta.values.clone())?;
        delta.values = inverse;
        self.state = delta.before;
        std::mem::swap(&mut delta.before, &mut delta.after);
        Ok(())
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
            if self.spills.values.contains_key(&(sheet, r, c)) {
                return Err(ModelError::new("cannot edit a spill child"));
            }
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
            if self.spills.values.contains_key(&(sheet, r, c)) {
                return Err(ModelError::new("cannot edit a spill child"));
            }
            if self.spills.area.contains_key(&k) {
                let mut next = self.spills.clone();
                let mut changed = BTreeSet::new();
                Arc::make_mut(&mut next).update(self, k, None, &mut changed);
                self.spills = next;
                queue.extend(changed);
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
        self.volatile.remove(&k);
        if let Some(e) = entry {
            if Self::volatile_formula(&e) {
                self.volatile.insert(k);
            }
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
        let mut dirty = self.dirty.clone();
        let mut spills = self.spills.clone();
        let mut rounds = 0usize;
        loop {
            let mut pass = self.calculate_pass(revision, cancel, &dirty, spills)?;
            if pass.spill_changes.is_empty() {
                return Ok(pass);
            }
            rounds += 1;
            // A spill footprint can itself feed its owner. Never spin on an
            // oscillating footprint. The next input edit can repair the cycle.
            if rounds > dirty.len().saturating_add(8).min(2048) {
                for &k in &dirty {
                    if pass.spills.area.contains_key(&k) {
                        Arc::make_mut(&mut pass.spills).update(self, k, None, &mut BTreeSet::new());
                    }
                    pass.staged.insert(k, Scalar::Error(FormulaError::Cycle));
                }
                return Ok(pass);
            }
            let mut queue = VecDeque::from_iter(pass.spill_changes.iter().copied());
            let mut affected = BTreeSet::new();
            while let Some(k) = queue.pop_front() {
                if affected.insert(k)
                    && let Some((r, c)) = self.address_of(k.0, k.1, k.2)
                {
                    self.deps.users(k, r, c, &mut queue);
                }
            }
            if !affected
                .iter()
                .any(|k| matches!(self.entries.get(k), Some(Entry::Formula(_))))
            {
                return Ok(pass);
            }
            dirty.extend(
                affected
                    .into_iter()
                    .filter(|k| matches!(self.entries.get(k), Some(Entry::Formula(_)))),
            );
            spills = pass.spills;
            if cancel.load(Ordering::Acquire) {
                return Err(ModelError::new("formula calculation cancelled"));
            }
        }
    }
    fn calculate_pass(
        &self,
        revision: u64,
        cancel: &AtomicBool,
        dirty: &BTreeSet<Cell>,
        mut spills: Arc<arrays::Spills>,
    ) -> Result<PendingCalculation, CalcError> {
        let mut spill_changes = BTreeSet::new();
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
        for &root in dirty {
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
                            Watch::Point(k) if dirty.contains(k) => stack.push((*k, false)),
                            Watch::Area(sheet, rect) => {
                                self.for_cells(*sheet, *rect, |_, _, k| {
                                    check()?;
                                    if dirty.contains(&k) {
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
                    rng: eval::rand_state(cell, revision),
                    dirty,
                    spills: &spills,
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
                        if spills.area.contains_key(&cell) {
                            Arc::make_mut(&mut spills).update(self, cell, None, &mut spill_changes);
                        }
                        staged.insert(cell, Scalar::Error(e));
                    }
                    Ok(eval::Arg::Matrix(m)) => {
                        let value = Arc::make_mut(&mut spills).update(
                            self,
                            cell,
                            Some(&m),
                            &mut spill_changes,
                        );
                        staged.insert(cell, value);
                    }
                    Ok(eval::Arg::Scalar(value)) => {
                        if spills.area.contains_key(&cell) {
                            Arc::make_mut(&mut spills).update(self, cell, None, &mut spill_changes);
                        }
                        staged.insert(cell, value);
                    }
                    Ok(eval::Arg::Ref(..)) => {
                        return Err(ModelError::new("unresolved result reference"));
                    }
                }
                watches.insert(cell, active.into_inner());
                visiting.remove(&cell);
                stack.pop();
                stats.evaluated += 1;
                stats.evaluated_cells.push((cell.0, cell.1, cell.2));
            }
        }
        if let Some((limit, epsilon)) = self.iteration {
            let cyclic: Vec<_> = staged
                .iter()
                .filter(|(_, v)| **v == Scalar::Error(FormulaError::Cycle))
                .map(|(&k, _)| k)
                .collect();
            if !cyclic.is_empty() {
                for k in &cyclic {
                    let start = match self.cache.get(k) {
                        Some(Scalar::Number(n)) => *n,
                        _ => 0.,
                    };
                    staged.insert(*k, Scalar::Number(start));
                }
                for _ in 0..limit {
                    let mut next = Vec::with_capacity(cyclic.len());
                    let mut converged = true;
                    for &k in &cyclic {
                        check()?;
                        let Some(Entry::Formula(f)) = self.entries.get(&k) else {
                            continue;
                        };
                        let active = RefCell::new(BTreeSet::new());
                        let rt = Runtime {
                            rng: eval::rand_state(k, revision),
                            dirty,
                            spills: &spills,
                            book: self,
                            staged: &staged,
                            visiting: &visiting,
                            cancel,
                            active: &active,
                        };
                        let value = match rt.evaluate(f) {
                            Ok(arg) => match rt.scalar(&arg) {
                                Ok(v) => v,
                                Err(Fault::Error(e)) => Scalar::Error(e),
                                _ => return Err(ModelError::new("iteration interrupted")),
                            },
                            Err(Fault::Error(e)) => Scalar::Error(e),
                            _ => return Err(ModelError::new("iteration interrupted")),
                        };
                        converged &= match (&staged[&k], &value) {
                            (Scalar::Number(a), Scalar::Number(b)) => (a - b).abs() <= epsilon,
                            (a, b) => a == b,
                        };
                        next.push((k, value));
                        watches.insert(k, active.into_inner());
                    }
                    staged.extend(next);
                    if converged {
                        break;
                    }
                }
            }
        }
        check()?;
        Ok(PendingCalculation {
            scope: self.calculation_tip.clone(),
            stats,
            spills,
            spill_changes,
            staged,
            watches,
        })
    }
    pub fn publish_calculation(
        &mut self,
        pending: PendingCalculation,
        cancel: &AtomicBool,
    ) -> Result<RecalcStats, CalcError> {
        if !Arc::ptr_eq(&self.calculation_tip, &pending.scope)
            || pending.stats.revision != self.revision
        {
            return Err(ModelError::new("stale calculation result"));
        }
        if cancel.load(Ordering::Acquire) {
            return Err(ModelError::new("formula calculation cancelled"));
        }
        self.spills = pending.spills;
        for (key, value) in pending.staged {
            self.cache.insert(key, value);
        }
        for (key, indices) in pending.watches {
            self.active_refs.insert(key, indices);
            let mut active = self.watches(key);
            if let Some(r) = self.spills.area.get(&key) {
                active.insert(Watch::Area(key.0, *r));
            }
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
    spills: Arc<arrays::Spills>,
    spill_changes: BTreeSet<Cell>,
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
        self.visit_while(sheet, area, &mut |r, c, v| {
            visitor(r, c, v);
            true
        });
    }
    fn visit_while(
        &self,
        sheet: SheetId,
        area: Rect,
        visitor: &mut dyn FnMut(u32, u32, Scalar) -> bool,
    ) {
        if area.top > area.bottom || area.left > area.right {
            return;
        }
        let mut virtuals = self
            .spills
            .values
            .range((sheet, area.top, area.left)..=(sheet, area.bottom, area.right))
            .filter(|((_, _, c), _)| *c >= area.left && *c <= area.right)
            .peekable();
        let result = self.for_cells(sheet, area, |r, c, k| {
            while virtuals
                .peek()
                .is_some_and(|((_, a, b), _)| (*a, *b) < (r, c))
            {
                let ((_, rr, cc), (_, v)) = virtuals.next().expect("peeked spill cell");
                if !visitor(*rr, *cc, v.clone()) {
                    return Err(());
                }
            }
            visitor(r, c, self.cached(k)).then_some(()).ok_or(())
        });
        if result.is_ok() {
            for ((_, r, c), (_, v)) in virtuals {
                if !visitor(*r, *c, v.clone()) {
                    break;
                }
            }
        }
    }
}
