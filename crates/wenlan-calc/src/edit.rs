//! Worksheet commands that need formula binding, local styles and range rules together.
use crate::{
    FormulaBook, GridRead, Rect,
    chart::Chart,
    delimited,
    formula::{AxisKind, StructureUndo},
    rules::{Rule, Rules},
    style::Styles,
};
use std::{
    collections::BTreeMap,
    io::{self, Write},
};
use wenlan_model::{
    ModelError,
    id::{AxisRunId, SheetId, SheetObjectId},
    sheet::{CellInput, Sheet, Workbook},
};

pub struct WorksheetEditor {
    book: FormulaBook,
    pub styles: Styles,
    charts: BTreeMap<SheetObjectId, Chart>,
    rules: BTreeMap<SheetId, Rules>,
    dimensions: BTreeMap<SheetId, crate::style::SheetDimensions>,
}
pub struct WorksheetUndo {
    pub structure: StructureUndo,
    before: Rules,
    after: Rules,
}
impl WorksheetEditor {
    pub fn new(model: &Workbook) -> Result<Self, ModelError> {
        Ok(Self::with_book(model, FormulaBook::from_model(model)?))
    }
    pub fn from_excel_model(model: &Workbook) -> Result<Self, ModelError> {
        Ok(Self::with_book(
            model,
            FormulaBook::from_excel_model(model)?,
        ))
    }
    fn with_book(model: &Workbook, book: FormulaBook) -> Self {
        Self {
            book,
            styles: Styles::default(),
            charts: BTreeMap::new(),
            dimensions: model
                .sheets
                .iter()
                .map(|s| (s.id, crate::style::SheetDimensions::default()))
                .collect(),
            rules: model
                .sheets
                .iter()
                .map(|s| (s.id, Rules::new(s.id)))
                .collect(),
        }
    }
    pub fn book(&self) -> &FormulaBook {
        &self.book
    }
    /// Register a newly authored or reopened chart with its drawing anchor for structural commands.
    pub fn set_chart(&mut self, id: SheetObjectId, chart: Chart) -> Result<(), ModelError> {
        let source = self.sheet(chart.area.sheet)?;
        if chart.area.resolve(&source).is_none() {
            return Err(ModelError::new("detached chart source"));
        }
        let host = chart.placement.map_or(source.id, |p| p.cells.sheet);
        let host = self.sheet(host)?;
        chart.placement_on(&host)?.resolve(&host)?;
        self.charts.insert(id, chart);
        Ok(())
    }
    pub fn remove_chart(&mut self, id: SheetObjectId) -> Option<Chart> {
        self.charts.remove(&id)
    }
    pub fn dimensions(&self, id: SheetId) -> Option<&crate::style::SheetDimensions> {
        self.dimensions.get(&id)
    }
    pub fn freeze_header(&mut self, id: SheetId, freeze: bool) -> Result<(), ModelError> {
        self.dimensions
            .get_mut(&id)
            .ok_or_else(|| ModelError::new("unknown worksheet"))?
            .freeze_header = freeze;
        Ok(())
    }
    /// The caller supplies the maximum digit width measured for the workbook's normal font at 96 dpi.
    pub fn set_column_width(
        &mut self,
        id: SheetId,
        col: u32,
        characters: f64,
        max_digit_px: u32,
    ) -> Result<(), ModelError> {
        if !(0.0..=255.0).contains(&characters) || characters == 0. || max_digit_px == 0 {
            return Err(ModelError::new("invalid column width"));
        }
        let (_, key) = self
            .book
            .ids_at(id, 0, col)
            .ok_or_else(|| ModelError::new("unknown column"))?;
        let digit = f64::from(max_digit_px);
        let pixels = ((256. * characters + (128. / digit).floor()) * digit / 256.).floor();
        if pixels > f64::from(u32::MAX) {
            return Err(ModelError::new("column dimension exceeds pixel range"));
        }
        self.book
            .resize(id, AxisKind::Column, col, 1, (pixels as u32).max(1))?;
        self.dimensions
            .get_mut(&id)
            .expect("validated sheet")
            .widths
            .insert(key, characters);
        Ok(())
    }
    pub fn set_row_height(&mut self, id: SheetId, row: u32, points: f64) -> Result<(), ModelError> {
        if !points.is_finite() || points <= 0. || points > f64::from(u32::MAX) * 0.75 {
            return Err(ModelError::new("invalid row height"));
        }
        let (key, _) = self
            .book
            .ids_at(id, row, 0)
            .ok_or_else(|| ModelError::new("unknown row"))?;
        self.book.resize(
            id,
            AxisKind::Row,
            row,
            1,
            ((points * 96. / 72.).round() as u32).max(1),
        )?;
        self.dimensions
            .get_mut(&id)
            .expect("validated sheet")
            .heights
            .insert(key, points);
        Ok(())
    }
    pub fn rules(&self, sheet: SheetId) -> Option<&Rules> {
        self.rules.get(&sheet)
    }
    fn sheet(&self, id: SheetId) -> Result<Sheet, ModelError> {
        let missing = || ModelError::new("unknown worksheet");
        Sheet::from_cells(
            id,
            self.book.sheet_name(id).ok_or_else(missing)?.into(),
            self.book.rows(id).ok_or_else(missing)?.to_model(),
            self.book.columns(id).ok_or_else(missing)?.to_model(),
            BTreeMap::new(),
        )
    }
    pub fn apply_rule(&mut self, id: SheetId, area: Rect, rule: Rule) -> Result<(), ModelError> {
        Rect::new(area.top, area.left, area.bottom, area.right)?;
        let sheet = self.sheet(id)?;
        if matches!(rule, Rule::Merge)
            && self
                .book
                .input_positions(id, area)
                .into_iter()
                .any(|p| p != (area.top, area.left))
        {
            return Err(ModelError::new("merge would hide existing data"));
        }
        self.rules
            .get_mut(&id)
            .expect("validated sheet")
            .apply(&sheet, area, rule)
    }
    pub fn write(
        &mut self,
        id: SheetId,
        cells: Vec<(u32, u32, Option<CellInput>)>,
    ) -> Result<(), ModelError> {
        if self.rules.get(&id).is_some_and(|r| r.entries().is_empty()) {
            return self.book.set_cells_atomic(id, cells);
        }
        let sheet = self.sheet(id)?;
        self.rules[&id].write_batch(&mut self.book, &sheet, cells)
    }
    pub fn recalculate(&mut self) -> crate::formula::RecalcStats {
        self.book.recalculate()
    }
    pub fn copy_rectangle(
        &mut self,
        id: SheetId,
        src: Rect,
        to_row: u32,
        to_col: u32,
    ) -> Result<(), ModelError> {
        Rect::new(src.top, src.left, src.bottom, src.right)?;
        let overflow = || ModelError::new("paste exceeds worksheet");
        let dest = Rect::new(
            to_row,
            to_col,
            to_row
                .checked_add(src.bottom - src.top)
                .ok_or_else(overflow)?,
            to_col
                .checked_add(src.right - src.left)
                .ok_or_else(overflow)?,
        )?;
        let mut patch: BTreeMap<_, _> = self
            .book
            .input_positions(id, dest)
            .into_iter()
            .map(|p| (p, None))
            .collect();
        for (r, c) in self.book.input_positions(id, src) {
            let to = (to_row + (r - src.top), to_col + (c - src.left));
            patch.insert(to, self.book.copy_formula(id, (r, c), to)?);
        }
        let mut styles = self.styles.clone();
        styles.copy_rect(&self.book, id, src, to_row, to_col)?;
        self.write(id, patch.into_iter().map(|((r, c), v)| (r, c, v)).collect())?;
        self.styles = styles;
        Ok(())
    }
    pub fn insert_axis(
        &mut self,
        id: SheetId,
        kind: AxisKind,
        at: u32,
        count: u32,
        fresh: AxisRunId,
    ) -> Result<WorksheetUndo, ModelError> {
        let sheet = self.sheet(id)?;
        let mut protected = self.rules[&id].protected_rects(&sheet);
        protected.extend(self.styles.protected_rects(&self.book, id));
        for chart in self.charts.values() {
            if let Ok(p) = chart.placement_on(&sheet) {
                for (row, col) in [p.cells.first, p.cells.last] {
                    if let Some((r, c)) = self.book.address_of(id, row, col) {
                        protected.push(Rect::new(r, c, r, c)?);
                    }
                }
            }
        }
        let undo = self
            .book
            .insert_axis(id, kind, at, count, fresh, &protected)?;
        self.shift_rules(&sheet, undo, at, count, true)
    }
    pub fn delete_axis(
        &mut self,
        id: SheetId,
        kind: AxisKind,
        at: u32,
        count: u32,
        fresh: AxisRunId,
    ) -> Result<WorksheetUndo, ModelError> {
        let sheet = self.sheet(id)?;
        let undo = self.book.delete_axis(id, kind, at, count, fresh)?;
        self.shift_rules(&sheet, undo, at, count, false)
    }
    fn shift_rules(
        &mut self,
        sheet: &Sheet,
        mut structure: StructureUndo,
        at: u32,
        count: u32,
        insert: bool,
    ) -> Result<WorksheetUndo, ModelError> {
        let before = self.rules[&sheet.id].clone();
        let mut after = before.clone();
        if let Err(e) = self
            .sheet(sheet.id)
            .and_then(|next| after.shift(sheet, &next, structure.kind, at, count, insert))
        {
            self.book.undo_structure(&mut structure)?;
            return Err(e);
        }
        self.rules.insert(sheet.id, after.clone());
        Ok(WorksheetUndo {
            structure,
            before,
            after,
        })
    }
    pub fn undo_axis(&mut self, undo: &mut WorksheetUndo) -> Result<(), ModelError> {
        let id = undo.structure.sheet;
        if self.rules[&id].entries() != undo.after.entries() {
            return Err(ModelError::new("worksheet rules have changed"));
        }
        self.book.undo_structure(&mut undo.structure)?;
        self.rules.insert(id, undo.before.clone());
        Ok(())
    }
    pub fn redo_axis(&mut self, undo: &mut WorksheetUndo) -> Result<(), ModelError> {
        let id = undo.structure.sheet;
        if self.rules[&id].entries() != undo.before.entries() {
            return Err(ModelError::new("worksheet rules have changed"));
        }
        self.book.redo_structure(&mut undo.structure)?;
        self.rules.insert(id, undo.after.clone());
        Ok(())
    }
}
/// CSV represents every position inside the requested rectangle. Buffer at most one output row.
pub fn write_delimited(
    grid: &impl GridRead,
    sheet: SheetId,
    area: Rect,
    delimiter: char,
    mut writer: impl Write,
) -> io::Result<()> {
    Rect::new(area.top, area.left, area.bottom, area.right).map_err(io::Error::other)?;
    for r in area.top..=area.bottom {
        let row = (area.left..=area.right)
            .map(|c| grid.cell(sheet, r, c).to_string())
            .collect();
        if r != area.top {
            writer.write_all(b"\r\n")?;
        }
        let line = delimited::encode(&[row], delimiter).map_err(io::Error::other)?;
        writer.write_all(line.as_bytes())?;
    }
    Ok(())
}
