use super::*;
use crate::axis::AxisChange;
use wenlan_model::{id::AxisRunId, sheet::AxisSlice};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisKind {
    Row,
    Column,
}
struct RefEdit {
    cell: Cell,
    index: usize,
    old: (End, Option<End>),
    new: (End, Option<End>),
}
/// Captures only removed cells, changed range endpoints and the axis splice.
pub struct StructureUndo {
    pub sheet: SheetId,
    pub kind: AxisKind,
    pub axis: AxisChange,
    removed: Vec<(Cell, Entry)>,
    refs: Vec<RefEdit>,
    before: u64,
    after: u64,
    undone: bool,
}
/// Retains the removed worksheet's sparse inputs and original identities for undo.
pub struct RemovedSheet {
    scope: Arc<()>,
    id: SheetId,
    slot: usize,
    active: SheetId,
    data: Option<(SheetState, BTreeMap<Cell, Entry>)>,
    before: u64,
    after: u64,
}
#[derive(PartialEq, Eq)]
enum Members {
    Missing,
    Point(Cell),
    Area(Vec<AxisSlice>, Vec<AxisSlice>),
}
type Inventory = BTreeMap<Cell, Vec<Members>>;
impl FormulaBook {
    /// Structural changes may move an A1 rectangle without changing any value
    /// it reads. Compare ordered identities, not rendered addresses. Run slices
    /// keep even an entire-column inventory proportional to axis fragmentation.
    fn membership(&self, r: &Reference) -> Members {
        let Some(area) = self.area(r) else {
            return Members::Missing;
        };
        let a = area.rect;
        let sheet = &self.sheets[&area.sheet];
        if r.end.is_none() {
            return Members::Point(self.key(area.sheet, a.top, a.left).expect("resolved point"));
        }
        let parts = |axis: &AxisIndex, start: u32, end: u32| {
            let mut out: Vec<AxisSlice> = vec![];
            for slice in axis
                .slices(start, end - start + 1)
                .expect("resolved coordinate range")
            {
                if let Some(last) = out.last_mut()
                    && last.run == slice.run
                    && last.end() == Some(slice.first_offset)
                {
                    last.count += slice.count;
                } else {
                    out.push(slice)
                }
            }
            out
        };
        Members::Area(
            parts(&sheet.rows, a.top, a.bottom),
            parts(&sheet.cols, a.left, a.right),
        )
    }
    fn inventory(&self, sheet: SheetId) -> Inventory {
        let formulas = self.deps.by_formula.keys().copied().chain(
            self.sheets
                .get(&sheet)
                .into_iter()
                .flat_map(|s| s.positions.values())
                .flat_map(|cols| cols.values().copied())
                .filter(|k| !self.deps.by_formula.contains_key(k)),
        );
        let mut out = Inventory::new();
        for key in formulas {
            let Some(Entry::Formula(f)) = self.entries.get(&key) else {
                continue;
            };
            let active = self.active_refs.get(&key);
            let refs: Vec<_> = f
                .refs
                .iter()
                .enumerate()
                .filter(|(i, r)| r.sheet == Some(sheet) && active.is_none_or(|a| a.contains(i)))
                .map(|(_, r)| self.membership(r))
                .collect();
            if key.0 == sheet || !refs.is_empty() {
                out.insert(key, refs);
            }
        }
        out
    }
    fn finish_structure(&mut self, sheet: SheetId, before: Inventory) {
        let after = self.inventory(sheet);
        let mut dirty = VecDeque::new();
        for key in before.keys().filter(|k| !after.contains_key(k)) {
            self.deps.remove(*key);
            self.active_refs.remove(key);
            self.cache.remove(key);
            self.dirty.remove(key);
        }
        for (key, members) in after {
            let watches = self.watches(key);
            if self.deps.by_formula.get(&key) != Some(&watches) {
                self.deps.remove(key);
                self.deps.register(key, watches);
            }
            if before.get(&key) != Some(&members) {
                dirty.push_back(key);
            }
        }
        if dirty.is_empty() {
            self.advance()
        } else {
            self.invalidate(dirty)
        }
    }
    fn axis(&self, sheet: SheetId, kind: AxisKind) -> Result<&AxisIndex, CalcError> {
        let s = self
            .sheets
            .get(&sheet)
            .ok_or_else(|| ModelError::new("unknown worksheet"))?;
        Ok(match kind {
            AxisKind::Row => &s.rows,
            AxisKind::Column => &s.cols,
        })
    }
    fn axis_mut(&mut self, sheet: SheetId, kind: AxisKind) -> Result<&mut AxisIndex, CalcError> {
        let s = self
            .sheets
            .get_mut(&sheet)
            .ok_or_else(|| ModelError::new("unknown worksheet"))?;
        Ok(match kind {
            AxisKind::Row => &mut s.rows,
            AxisKind::Column => &mut s.cols,
        })
    }
    fn slice_rect(kind: AxisKind, at: u32, count: u32) -> Rect {
        match kind {
            AxisKind::Row => Rect {
                top: at,
                bottom: at + count - 1,
                left: 0,
                right: MAX_COLUMNS - 1,
            },
            AxisKind::Column => Rect {
                top: 0,
                bottom: MAX_ROWS - 1,
                left: at,
                right: at + count - 1,
            },
        }
    }
    fn range_edits(
        &self,
        sheet: SheetId,
        kind: AxisKind,
        start: u32,
        end: u32,
    ) -> Result<Vec<RefEdit>, CalcError> {
        let axis = self.axis(sheet, kind)?;
        let mut edits = Vec::new();
        let coord = |e: End| match kind {
            AxisKind::Row => e.row,
            AxisKind::Column => e.col,
        };
        let remap = |mut e: End, toward: u32| {
            let value = match kind {
                AxisKind::Row => &mut e.row,
                AxisKind::Column => &mut e.col,
            };
            if let Some(v) = value {
                v.id = if toward < start {
                    start.checked_sub(1).and_then(|r| axis.id_at(r))
                } else if toward >= end {
                    axis.id_at(end)
                } else {
                    None
                }
            }
            e
        };
        for (&cell, entry) in &self.entries {
            let Entry::Formula(f) = entry else { continue };
            for (index, r) in f.refs.iter().enumerate() {
                if r.sheet != Some(sheet) {
                    continue;
                }
                let Some(last) = r.end else { continue };
                let Some((a, b)) = coord(r.start)
                    .and_then(|v| v.id)
                    .zip(coord(last).and_then(|v| v.id))
                else {
                    continue;
                };
                let Some((a, b)) = axis.rank(a.0, a.1).zip(axis.rank(b.0, b.1)) else {
                    continue;
                };
                if !(start..end).contains(&a) && !(start..end).contains(&b) {
                    continue;
                }
                let first = if (start..end).contains(&a) {
                    remap(r.start, b)
                } else {
                    r.start
                };
                let last = if (start..end).contains(&b) {
                    remap(last, a)
                } else {
                    last
                };
                edits.push(RefEdit {
                    cell,
                    index,
                    old: (r.start, r.end),
                    new: (first, Some(last)),
                });
            }
        }
        Ok(edits)
    }
    fn apply_refs(&mut self, refs: &[RefEdit], forward: bool) {
        for d in refs {
            if let Some(Entry::Formula(f)) = self.entries.get_mut(&d.cell) {
                (f.refs[d.index].start, f.refs[d.index].end) = if forward { d.new } else { d.old };
            }
        }
    }
    fn rebuild_positions(&mut self, sheet: SheetId) {
        let mut positions: BTreeMap<u32, BTreeMap<u32, Cell>> = BTreeMap::new();
        for &k in self.entries.keys().filter(|k| k.0 == sheet) {
            if let Some((r, c)) = self.address_of(sheet, k.1, k.2) {
                positions.entry(r).or_default().insert(c, k);
            }
        }
        if let Some(sheet) = self.sheets.get_mut(&sheet) {
            sheet.positions = positions;
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn edit_axis(
        &mut self,
        sheet: SheetId,
        kind: AxisKind,
        at: u32,
        count: u32,
        fresh: AxisRunId,
        insert: bool,
        protected: &[Rect],
    ) -> Result<StructureUndo, CalcError> {
        let len = self.axis(sheet, kind)?.len();
        if count == 0 || at.checked_add(count).is_none_or(|v| v > len) {
            return Err(ModelError::new("invalid axis edit interval"));
        }
        if self.allocated.contains(&fresh.get()) {
            return Err(ModelError::new("axis run identity was already allocated"));
        }
        let removed_at = if insert { len - count } else { at };
        let removed_box = Self::slice_rect(kind, removed_at, count);
        let positions = self.input_positions(sheet, removed_box);
        if insert && (!positions.is_empty() || protected.iter().any(|r| r.intersects(removed_box)))
        {
            return Err(ModelError::new(
                "insertion would evict a populated or explicitly protected tail cell",
            ));
        }
        let keys: Vec<_> = positions
            .into_iter()
            .filter_map(|(r, c)| self.key(sheet, r, c))
            .collect();
        let snapshot = self.inventory(sheet);
        let refs = self.range_edits(sheet, kind, removed_at, removed_at + count)?;
        let axis = self.axis_mut(sheet, kind)?;
        let change = if insert {
            axis.insert(at, count, fresh)?
        } else {
            axis.delete(at, count, fresh)?
        };
        let removed = keys
            .into_iter()
            .filter_map(|k| self.entries.remove(&k).map(|v| (k, v)))
            .collect();
        self.allocated.insert(fresh.get());
        let before = self.state;
        self.apply_refs(&refs, true);
        self.rebuild_positions(sheet);
        self.finish_structure(sheet, snapshot);
        Ok(StructureUndo {
            sheet,
            kind,
            axis: change,
            removed,
            refs,
            before,
            after: self.state,
            undone: false,
        })
    }
    pub fn insert_axis(
        &mut self,
        sheet: SheetId,
        kind: AxisKind,
        at: u32,
        count: u32,
        fresh: AxisRunId,
        protected: &[Rect],
    ) -> Result<StructureUndo, CalcError> {
        self.edit_axis(sheet, kind, at, count, fresh, true, protected)
    }
    pub fn delete_axis(
        &mut self,
        sheet: SheetId,
        kind: AxisKind,
        at: u32,
        count: u32,
        fresh: AxisRunId,
    ) -> Result<StructureUndo, CalcError> {
        self.edit_axis(sheet, kind, at, count, fresh, false, &[])
    }
    pub fn insert_rows(
        &mut self,
        sheet: SheetId,
        at: u32,
        count: u32,
        fresh: AxisRunId,
    ) -> Result<StructureUndo, CalcError> {
        self.insert_axis(sheet, AxisKind::Row, at, count, fresh, &[])
    }
    pub fn insert_cols(
        &mut self,
        sheet: SheetId,
        at: u32,
        count: u32,
        fresh: AxisRunId,
    ) -> Result<StructureUndo, CalcError> {
        self.insert_axis(sheet, AxisKind::Column, at, count, fresh, &[])
    }
    pub fn delete_rows(
        &mut self,
        sheet: SheetId,
        at: u32,
        count: u32,
        fresh: AxisRunId,
    ) -> Result<StructureUndo, CalcError> {
        self.delete_axis(sheet, AxisKind::Row, at, count, fresh)
    }
    pub fn delete_cols(
        &mut self,
        sheet: SheetId,
        at: u32,
        count: u32,
        fresh: AxisRunId,
    ) -> Result<StructureUndo, CalcError> {
        self.delete_axis(sheet, AxisKind::Column, at, count, fresh)
    }
    pub fn undo_structure(&mut self, edit: &mut StructureUndo) -> Result<(), CalcError> {
        if self.state != edit.after || edit.undone {
            return Err(ModelError::new("stale axis undo"));
        }
        let snapshot = self.inventory(edit.sheet);
        self.axis_mut(edit.sheet, edit.kind)?.undo(&edit.axis)?;
        for (k, e) in &edit.removed {
            self.entries.insert(*k, e.clone());
        }
        self.apply_refs(&edit.refs, false);
        self.rebuild_positions(edit.sheet);
        self.finish_structure(edit.sheet, snapshot);
        edit.undone = true;
        self.state = edit.before;
        Ok(())
    }
    pub fn redo_structure(&mut self, edit: &mut StructureUndo) -> Result<(), CalcError> {
        if self.state != edit.before || !edit.undone {
            return Err(ModelError::new("stale axis redo"));
        }
        let snapshot = self.inventory(edit.sheet);
        self.axis_mut(edit.sheet, edit.kind)?.redo(&edit.axis)?;
        for (k, _) in &edit.removed {
            self.entries.remove(k);
        }
        self.apply_refs(&edit.refs, true);
        self.rebuild_positions(edit.sheet);
        self.finish_structure(edit.sheet, snapshot);
        edit.undone = false;
        self.state = edit.after;
        Ok(())
    }
    pub fn reorder_rows(
        &mut self,
        sheet: SheetId,
        at: u32,
        ranks: &[u32],
    ) -> Result<(), CalcError> {
        let snapshot = self.inventory(sheet);
        self.axis_mut(sheet, AxisKind::Row)?
            .reorder_ranks(at, ranks)?;
        self.rebuild_positions(sheet);
        self.finish_structure(sheet, snapshot);
        Ok(())
    }
    /// Apply a compact, validated permutation of existing stable row intervals.
    pub fn reorder_row_slices(
        &mut self,
        sheet: SheetId,
        at: u32,
        slices: &[AxisSlice],
    ) -> Result<(), CalcError> {
        let snapshot = self.inventory(sheet);
        self.axis_mut(sheet, AxisKind::Row)?.reorder(at, slices)?;
        self.rebuild_positions(sheet);
        self.finish_structure(sheet, snapshot);
        Ok(())
    }
    pub fn resize(
        &mut self,
        sheet: SheetId,
        kind: AxisKind,
        start: u32,
        count: u32,
        pixels: u32,
    ) -> Result<AxisChange, CalcError> {
        let change = self.axis_mut(sheet, kind)?.resize(start, count, pixels)?;
        self.advance();
        Ok(change)
    }
    pub fn set_hidden(
        &mut self,
        sheet: SheetId,
        kind: AxisKind,
        start: u32,
        count: u32,
        hidden: bool,
    ) -> Result<AxisChange, CalcError> {
        let change = self
            .axis_mut(sheet, kind)?
            .set_hidden(start, count, hidden)?;
        self.advance();
        Ok(change)
    }
    pub fn rename_sheet(
        &mut self,
        sheet: SheetId,
        new_name: impl Into<String>,
    ) -> Result<(), CalcError> {
        let name = new_name.into();
        if name.trim().is_empty()
            || name.encode_utf16().count() > 31
            || name.contains(['[', ']', ':', '*', '?', '/', '\\'])
            || name.chars().any(char::is_control)
            || name.starts_with('\'')
            || name.ends_with('\'')
        {
            return Err(ModelError::new("invalid worksheet name"));
        }
        if self
            .names
            .get(&name.to_lowercase())
            .is_some_and(|id| *id != sheet)
        {
            return Err(ModelError::new("duplicate worksheet name"));
        }
        let state = self
            .sheets
            .get_mut(&sheet)
            .ok_or_else(|| ModelError::new("unknown worksheet"))?;
        self.names.remove(&state.name.to_lowercase());
        self.names.insert(name.to_lowercase(), sheet);
        state.name = name;
        self.advance();
        Ok(())
    }
    fn detach_sheet(
        &mut self,
        sheet: SheetId,
    ) -> Result<(SheetState, BTreeMap<Cell, Entry>), CalcError> {
        if self.sheets.len() <= 1 {
            return Err(ModelError::new("workbook needs a sheet"));
        }
        let snapshot = self.inventory(sheet);
        let state = self
            .sheets
            .remove(&sheet)
            .ok_or_else(|| ModelError::new("unknown worksheet"))?;
        self.names.remove(&state.name.to_lowercase());
        self.order.retain(|id| *id != sheet);
        if self.active == sheet {
            self.active = self.order[0]
        }
        let entries = state
            .positions
            .values()
            .flat_map(|cols| cols.values())
            .filter_map(|k| self.entries.remove(k).map(|v| (*k, v)))
            .collect();
        self.finish_structure(sheet, snapshot);
        Ok((state, entries))
    }
    pub fn remove_sheet(&mut self, sheet: SheetId) -> Result<RemovedSheet, CalcError> {
        let slot = self
            .order
            .iter()
            .position(|id| *id == sheet)
            .ok_or_else(|| ModelError::new("unknown worksheet"))?;
        let before = self.state;
        let active = self.active;
        let data = Some(self.detach_sheet(sheet)?);
        Ok(RemovedSheet {
            scope: self.scope.clone(),
            id: sheet,
            slot,
            active,
            data,
            before,
            after: self.state,
        })
    }
    pub fn undo_remove_sheet(&mut self, undo: &mut RemovedSheet) -> Result<(), CalcError> {
        if !Arc::ptr_eq(&self.scope, &undo.scope) || self.state != undo.after {
            return Err(ModelError::new("stale sheet undo"));
        }
        let snapshot = self.inventory(undo.id);
        let (state, entries) = undo
            .data
            .take()
            .ok_or_else(|| ModelError::new("sheet was already restored"))?;
        self.names.insert(state.name.to_lowercase(), undo.id);
        self.sheets.insert(undo.id, state);
        self.order.insert(undo.slot, undo.id);
        self.active = undo.active;
        self.entries.extend(entries);
        self.finish_structure(undo.id, snapshot);
        self.state = undo.before;
        Ok(())
    }
    pub fn redo_remove_sheet(&mut self, undo: &mut RemovedSheet) -> Result<(), CalcError> {
        if !Arc::ptr_eq(&self.scope, &undo.scope)
            || self.state != undo.before
            || undo.data.is_some()
        {
            return Err(ModelError::new("stale sheet redo"));
        }
        undo.data = Some(self.detach_sheet(undo.id)?);
        self.state = undo.after;
        Ok(())
    }
}
