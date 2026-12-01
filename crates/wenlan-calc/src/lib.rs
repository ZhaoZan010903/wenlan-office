//! Offline calculation over stable worksheet and record identities.
use wenlan_model::{
    ModelError,
    id::SheetId,
    sheet::{MAX_COLUMNS, MAX_ROWS},
};

pub mod axis;
pub mod base;
pub mod chart;
pub mod color_scale;
pub mod delimited;
pub mod edit;
pub mod formula;
mod json;
pub mod number_format;
pub mod pivot;
pub mod print;
pub mod rules;
pub mod sort;
pub mod style;

pub use formula::{FormulaBook, FormulaError, Scalar};

/// Inclusive, zero-based worksheet rectangle, including hidden cells.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord, Hash)]
pub struct Rect {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}
impl Rect {
    pub fn new(top: u32, left: u32, bottom: u32, right: u32) -> Result<Self, ModelError> {
        if top > bottom || left > right || bottom >= MAX_ROWS || right >= MAX_COLUMNS {
            return Err(ModelError::new("invalid worksheet rectangle"));
        }
        Ok(Self {
            top,
            left,
            bottom,
            right,
        })
    }
    pub fn contains(self, row: u32, col: u32) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&col)
    }
    pub fn intersects(self, other: Self) -> bool {
        self.left <= other.right
            && self.right >= other.left
            && self.top <= other.bottom
            && self.bottom >= other.top
    }
}

/// A rectangle visit enumerates occupied cells only.
pub trait GridRead {
    /// Coordinate-only sources cannot resolve references to durable axis identities.
    fn stable_position(
        &self,
        _sheet: SheetId,
        _row: wenlan_model::sheet::RowId,
        _col: wenlan_model::sheet::ColId,
    ) -> Option<(u32, u32)> {
        None
    }
    fn cell(&self, sheet: SheetId, row: u32, col: u32) -> Scalar;
    fn visit(&self, sheet: SheetId, area: Rect, visitor: &mut dyn FnMut(u32, u32, Scalar));
    /// Return false from the visitor to stop. Indexed readers can release their cursor immediately.
    fn visit_while(
        &self,
        sheet: SheetId,
        area: Rect,
        visitor: &mut dyn FnMut(u32, u32, Scalar) -> bool,
    ) {
        let mut active = true;
        self.visit(sheet, area, &mut |r, c, v| {
            if active {
                active = visitor(r, c, v);
            }
        });
    }
}
