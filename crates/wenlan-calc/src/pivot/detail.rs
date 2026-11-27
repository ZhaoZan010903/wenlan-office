use super::{Member, PivotReport, error};
use crate::{FormulaBook, GridRead, Scalar, sort::display};
use std::collections::BTreeSet;
use wenlan_model::{
    ModelError,
    sheet::{ColId, RowId},
};

#[derive(Clone, Debug, PartialEq)]
pub struct DrillTarget {
    /// Outer-to-inner row dimensions; a subtotal only has the dimensions it represents.
    pub row_path: Vec<Member>,
    /// Grand-total columns include every current column member.
    pub column: Option<Member>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetailField {
    pub id: ColId,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DetailRow {
    pub id: RowId,
    pub rank: u32,
    pub values: Vec<Scalar>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DetailPage {
    pub fields: Vec<DetailField>,
    pub rows: Vec<DetailRow>,
    pub next_offset: Option<u32>,
}

impl PivotReport {
    /// Coordinates are relative to the report. Headers and row labels have no source measure.
    pub fn drill_target(&self, row: usize, col: usize) -> Option<DrillTarget> {
        if col < self.label_width || col >= self.columns as usize {
            return None;
        }
        let path = self.cells.get(row)?.path.as_ref()?;
        let row_path = self
            .row_axes
            .iter()
            .zip(path)
            .map(|(&axis, &index)| self.members[axis as usize][index].clone())
            .collect();
        let column = self
            .column_members
            .get(col - self.label_width)
            .and_then(|&index| {
                self.column_axis
                    .map(|axis| self.members[axis as usize][index].clone())
            });
        Some(DrillTarget { row_path, column })
    }

    /// Evaluate this report's group and normalized slicer choices against the supplied workbook.
    /// Only the requested page of matching source records is materialized.
    pub fn drill_through(
        &self,
        book: &FormulaBook,
        row: usize,
        col: usize,
        offset: u32,
        limit: u32,
    ) -> Result<DetailPage, ModelError> {
        self.drill_through_cancellable(book, row, col, offset, limit, || false)
    }
    pub fn drill_through_cancellable(
        &self,
        book: &FormulaBook,
        row: usize,
        col: usize,
        offset: u32,
        limit: u32,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<DetailPage, ModelError> {
        if limit == 0 {
            return Err(error("detail page size must be positive"));
        }
        let target = self
            .drill_target(row, col)
            .ok_or_else(|| error("a pivot value cell is required for drill-through"))?;
        let mut pivot = self.definition.clone();
        pivot.slicers = self.slicers.clone();
        let sheet = pivot.source_sheet;
        if let Some(binding) = &pivot.binding {
            let (area, cols) = binding.project(|r, c| book.address_of(sheet, r, c))?;
            pivot = pivot.resolved(area, &cols)?;
        }
        let area = pivot.source;
        let mut filters: Vec<_> = pivot
            .row_fields
            .iter()
            .zip(target.row_path)
            .map(|(&field, m)| (field, BTreeSet::from([m.key()])))
            .collect();
        if let (Some(field), Some(m)) = (pivot.column_field, target.column) {
            filters.push((field, BTreeSet::from([m.key()])));
        }
        for slicer in &pivot.slicers {
            if let Some(selected) = &slicer.selected {
                filters.push((slicer.field, selected.iter().map(Member::key).collect()));
            }
        }
        let mut fields = Vec::new();
        let mut columns = Vec::new();
        for c in area.left..=area.right {
            if cancelled() {
                return Err(error("pivot drill-through cancelled"));
            }
            let name = display(&book.cell(sheet, area.top, c));
            if !name.trim().is_empty() {
                let (_, id) = book
                    .ids_at(sheet, area.top, c)
                    .ok_or_else(|| error("detached pivot detail field"))?;
                fields.push(DetailField { id, name });
                columns.push(c);
            }
        }
        let mut rows = Vec::new();
        let mut matched = 0;
        let mut next_offset = None;
        for rank in area.top + 1..=area.bottom {
            if cancelled() {
                return Err(error("pivot drill-through cancelled"));
            }
            if !filters.iter().all(|(f, keys)| {
                keys.contains(&Member::from_scalar(&book.cell(sheet, rank, area.left + *f)).key())
            }) {
                continue;
            }
            if matched >= offset {
                if rows.len() == limit as usize {
                    next_offset = Some(matched);
                    break;
                }
                let (id, _) = book
                    .ids_at(sheet, rank, area.left)
                    .ok_or_else(|| error("detached pivot detail row"))?;
                rows.push(DetailRow {
                    id,
                    rank,
                    values: columns.iter().map(|&c| book.cell(sheet, rank, c)).collect(),
                });
            }
            matched += 1;
        }
        Ok(DetailPage {
            fields,
            rows,
            next_offset,
        })
    }
}
