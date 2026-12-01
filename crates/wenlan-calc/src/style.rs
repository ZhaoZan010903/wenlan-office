//! Sparse local styles. Whole-axis defaults follow stable axis IDs and never block insertion.
use crate::{FormulaBook, Rect};
use std::collections::{BTreeMap, BTreeSet};
use wenlan_model::sheet::{AxisPin, AxisSlice, PinRole};
use wenlan_model::{
    ModelError,
    id::SheetId,
    sheet::{ColId, RowId},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StyleTarget {
    Cell(RowId, ColId),
    Row(RowId),
    Column(ColId),
}
impl StyleTarget {
    pub fn pins(self) -> Vec<AxisPin> {
        let pin = |run, first_offset, role| AxisPin {
            role,
            slice: AxisSlice {
                run,
                first_offset,
                count: 1,
            },
        };
        match self {
            Self::Cell(row, col) => vec![
                pin(row.run, row.offset, PinRole::LocalStyle),
                pin(col.run, col.offset, PinRole::LocalStyle),
            ],
            Self::Row(row) => vec![pin(row.run, row.offset, PinRole::DefaultStyle)],
            Self::Column(col) => vec![pin(col.run, col.offset, PinRole::DefaultStyle)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberFormat {
    General,
    Number,
    Currency,
    Percent,
    PercentWhole,
    GroupedDecimal,
    Scientific,
}
impl NumberFormat {
    pub fn format(self, n: f64) -> String {
        match self {
            Self::General => n.to_string(),
            Self::Number => format!("{n:.2}"),
            Self::Currency => format!("¥{n:.2}"),
            Self::Percent => format!("{:.2}%", n * 100.),
            Self::PercentWhole => format!("{:.0}%", n * 100.),
            Self::GroupedDecimal => {
                let s = format!("{:.2}", n.abs());
                let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
                let mut out = String::new();
                if n.is_sign_negative() {
                    out.push('-');
                }
                for (i, c) in int.chars().enumerate() {
                    if i > 0 && (int.len() - i).is_multiple_of(3) {
                        out.push(',');
                    }
                    out.push(c);
                }
                if !frac.is_empty() {
                    out.push('.');
                    out.push_str(frac);
                }
                out
            }
            Self::Scientific => {
                let raw = format!("{n:.2E}");
                if let Some((v, exp)) = raw.split_once('E') {
                    if let Ok(power) = exp.parse::<i32>() {
                        return format!("{v}E{power:+03}");
                    }
                }
                raw
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Underline {
    Single,
    Double,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Horizontal {
    Justify,
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Vertical {
    Top,
    Center,
    Bottom,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Border {
    Dashed,
    Dotted,
    DashDot,
    DashDotDot,
    Thin,
    Medium,
    Double,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BorderMode {
    Outline,
    All,
    None,
}
/// Color identity used by spreadsheet editors. RGB is the preview under the current workbook theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleColor {
    Auto,
    None,
    Theme {
        slot: u8,
        tint_milli: i16,
        rgb: [u8; 3],
    },
    Rgb([u8; 3]),
}
impl StyleColor {
    pub fn preview(self) -> Option<[u8; 3]> {
        match self {
            Self::Rgb(rgb) | Self::Theme { rgb, .. } => Some(rgb),
            Self::Auto | Self::None => None,
        }
    }
}
/// RGB values below belong to authored workbook content.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct CellStyle {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<Underline>,
    pub strike: Option<bool>,
    pub font: Option<String>,
    pub size: Option<f64>,
    pub color: Option<[u8; 3]>,
    pub fill: Option<[u8; 3]>,
    pub wrap_text: Option<bool>,
    pub shrink_to_fit: Option<bool>,
    pub indent: Option<u16>,
    pub rotation: Option<u16>,
    pub border_colors: Option<BTreeMap<Side, [u8; 3]>>,
    pub horizontal: Option<Horizontal>,
    pub vertical: Option<Vertical>,
    pub number: Option<NumberFormat>,
    pub borders: Option<BTreeMap<Side, Border>>,
}
impl CellStyle {
    fn overlay(&mut self, patch: &Self) {
        macro_rules! overlay{($($field:ident),+) => {$(if patch.$field.is_some(){self.$field=patch.$field.clone();})+}}
        overlay!(
            bold,
            italic,
            underline,
            strike,
            font,
            size,
            color,
            fill,
            horizontal,
            vertical,
            number,
            borders,
            wrap_text,
            shrink_to_fit,
            indent,
            rotation,
            border_colors
        );
    }
}
#[derive(Clone, Debug, Default)]
pub struct Styles {
    local: BTreeMap<(SheetId, RowId, ColId), CellStyle>,
    rows: BTreeMap<(SheetId, RowId), CellStyle>,
    columns: BTreeMap<(SheetId, ColId), CellStyle>,
}
pub(crate) struct StyleMove {
    source: (RowId, ColId),
    target: (RowId, ColId),
    style: CellStyle,
}

/// Authored units survive structural edits. AxisIndex separately stores the measured pixel extent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetDimensions {
    pub widths: BTreeMap<ColId, f64>,
    pub heights: BTreeMap<RowId, f64>,
    pub freeze_header: bool,
}
impl Styles {
    /// Only explicit definitions are emitted. An inherited column produces one entry.
    pub fn definitions(&self, sheet: SheetId) -> impl Iterator<Item = (StyleTarget, &CellStyle)> {
        self.local
            .iter()
            .filter_map(move |(&(s, r, c), v)| (s == sheet).then_some((StyleTarget::Cell(r, c), v)))
            .chain(
                self.rows.iter().filter_map(move |(&(s, r), v)| {
                    (s == sheet).then_some((StyleTarget::Row(r), v))
                }),
            )
            .chain(self.columns.iter().filter_map(move |(&(s, c), v)| {
                (s == sheet).then_some((StyleTarget::Column(c), v))
            }))
    }
    pub fn local(&self, sheet: SheetId, row: RowId, col: ColId) -> Option<&CellStyle> {
        self.local.get(&(sheet, row, col))
    }
    pub fn set(&mut self, sheet: SheetId, row: RowId, col: ColId, style: CellStyle) {
        if style == CellStyle::default() {
            self.local.remove(&(sheet, row, col));
        } else {
            self.local.insert((sheet, row, col), style);
        }
    }
    pub fn set_row_default(&mut self, sheet: SheetId, row: RowId, style: CellStyle) {
        self.rows.insert((sheet, row), style);
    }
    pub fn set_column_default(&mut self, sheet: SheetId, col: ColId, style: CellStyle) {
        self.columns.insert((sheet, col), style);
    }
    pub fn resolved(&self, sheet: SheetId, row: RowId, col: ColId) -> CellStyle {
        let mut style = self.columns.get(&(sheet, col)).cloned().unwrap_or_default();
        if let Some(s) = self.rows.get(&(sheet, row)) {
            style.overlay(s);
        }
        if let Some(s) = self.local(sheet, row, col) {
            style.overlay(s);
        }
        style
    }
    pub fn protected_rects(&self, book: &FormulaBook, sheet: SheetId) -> Vec<Rect> {
        self.local
            .keys()
            .filter_map(|&(s, r, c)| {
                if s != sheet {
                    return None;
                }
                let (y, x) = book.address_of(s, r, c)?;
                Rect::new(y, x, y, x).ok()
            })
            .collect()
    }
    pub fn borders(
        &mut self,
        book: &FormulaBook,
        sheet: SheetId,
        rows: &[u32],
        left: u32,
        right: u32,
        mode: BorderMode,
    ) -> Result<(), ModelError> {
        let rows: BTreeSet<_> = rows.iter().copied().collect();
        let (Some(&top), Some(&bottom)) = (rows.first(), rows.last()) else {
            return Ok(());
        };
        Rect::new(top, left, bottom, right)?;
        if book.ids_at(sheet, bottom, right).is_none() {
            return Err(ModelError::new("unknown worksheet"));
        }
        for &r in &rows {
            for c in left..=right {
                let (row, col) = book
                    .ids_at(sheet, r, c)
                    .ok_or_else(|| ModelError::new("invalid border cell"))?;
                let mut style = self.local(sheet, row, col).cloned().unwrap_or_default();
                let mut edges = style.borders.take().unwrap_or_default();
                for (on, side) in [
                    (r == top, Side::Top),
                    (r == bottom, Side::Bottom),
                    (c == left, Side::Left),
                    (c == right, Side::Right),
                ] {
                    if mode == BorderMode::All || (mode == BorderMode::Outline && on) {
                        edges.insert(side, Border::Thin);
                    }
                }
                if mode != BorderMode::None && !edges.is_empty() {
                    style.borders = Some(edges);
                }
                self.set(sheet, row, col, style);
            }
        }
        Ok(())
    }
    fn positions(
        &self,
        book: &FormulaBook,
        sheet: SheetId,
        area: Rect,
    ) -> Vec<(u32, u32, CellStyle)> {
        self.local
            .iter()
            .filter_map(|(&(s, row, col), style)| {
                if s != sheet {
                    return None;
                }
                let (r, c) = book.address_of(s, row, col)?;
                area.contains(r, c).then(|| (r, c, style.clone()))
            })
            .collect()
    }
    /// Copy from the original rectangle so overlapping moves use a consistent snapshot.
    pub fn copy_rect(
        &mut self,
        book: &FormulaBook,
        sheet: SheetId,
        area: Rect,
        to_row: u32,
        to_col: u32,
    ) -> Result<(), ModelError> {
        Rect::new(area.top, area.left, area.bottom, area.right)?;
        let bad = || ModelError::new("style copy exceeds sheet");
        let dest = Rect::new(
            to_row,
            to_col,
            to_row.checked_add(area.bottom - area.top).ok_or_else(bad)?,
            to_col.checked_add(area.right - area.left).ok_or_else(bad)?,
        )?;
        if book.ids_at(sheet, dest.bottom, dest.right).is_none() {
            return Err(bad());
        }
        let copy = self.positions(book, sheet, area);
        for (r, c, _) in self.positions(book, sheet, dest) {
            let (row, col) = book.ids_at(sheet, r, c).ok_or_else(bad)?;
            self.local.remove(&(sheet, row, col));
        }
        for (r, c, style) in copy {
            let (row, col) = book
                .ids_at(sheet, to_row + (r - area.top), to_col + (c - area.left))
                .ok_or_else(bad)?;
            self.set(sheet, row, col, style);
        }
        Ok(())
    }
    pub fn permute_rect(
        &mut self,
        book: &FormulaBook,
        sheet: SheetId,
        area: Rect,
        sources: &[u32],
    ) -> Result<(), ModelError> {
        Rect::new(area.top, area.left, area.bottom, area.right)?;
        if sources.len() != (area.bottom - area.top + 1) as usize {
            return Err(ModelError::new("invalid style row permutation length"));
        }
        let dest: BTreeMap<_, _> = sources
            .iter()
            .enumerate()
            .map(|(i, &src)| (src, area.top + i as u32))
            .collect();
        if dest.len() != sources.len()
            || dest.keys().any(|r| !(area.top..=area.bottom).contains(r))
            || book.ids_at(sheet, area.bottom, area.right).is_none()
        {
            return Err(ModelError::new("invalid style row permutation"));
        }
        let staged = self.prepare_permutation(book, sheet, area, |r| dest.get(&r).copied())?;
        self.apply_permutation(sheet, staged);
        Ok(())
    }
    pub(crate) fn prepare_permutation(
        &self,
        book: &FormulaBook,
        sheet: SheetId,
        area: Rect,
        destination: impl Fn(u32) -> Option<u32>,
    ) -> Result<Vec<StyleMove>, ModelError> {
        let mut staged = Vec::new();
        for (&(s, row, col), style) in &self.local {
            if s != sheet {
                continue;
            }
            let Some((r, c)) = book.address_of(sheet, row, col) else {
                continue;
            };
            if !area.contains(r, c) {
                continue;
            }
            let dest =
                destination(r).ok_or_else(|| ModelError::new("style missing from permutation"))?;
            if dest == r {
                continue;
            }
            let target = book
                .ids_at(sheet, dest, c)
                .ok_or_else(|| ModelError::new("invalid style target"))?;
            staged.push(StyleMove {
                source: (row, col),
                target,
                style: style.clone(),
            });
        }
        Ok(staged)
    }
    pub(crate) fn apply_permutation(&mut self, sheet: SheetId, staged: Vec<StyleMove>) {
        for m in &staged {
            self.local.remove(&(sheet, m.source.0, m.source.1));
        }
        for m in staged {
            self.set(sheet, m.target.0, m.target.1, m.style);
        }
    }
}
