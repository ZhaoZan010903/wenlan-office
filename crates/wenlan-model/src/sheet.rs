//! Logical workbook data. Ranks are spreadsheet coordinates; hidden rows still have ranks.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Write};
use std::str::FromStr;

use crate::codec::{Decoder, Wire, invalid};
use crate::id::{AxisRunId, SheetId};
use crate::{ModelError, Validate};

pub const MAX_ROWS: u32 = 1_048_576;
pub const MAX_COLUMNS: u32 = 16_384;

/// Half-open interval of stable identities, independent of sheet order.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct AxisSlice {
    pub run: AxisRunId,
    pub first_offset: u32,
    pub count: u32,
}
wire_struct!(AxisSlice {
    run,
    first_offset,
    count
});
impl AxisSlice {
    pub fn end(self) -> Option<u32> {
        self.first_offset
            .checked_add(self.count)
            .filter(|_| self.count > 0)
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.run == other.run
            && self.end().is_some_and(|e| other.first_offset < e)
            && other.end().is_some_and(|e| self.first_offset < e)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum PinRole {
    Formula,
    Range,
    LocalStyle,
    Merge,
    Comment,
    Anchor,
    Chart,
    Pivot,
    Validation,
    ConditionalFormat,
    Print,
    Filter,
    Slicer,
    Navigation,
    DefaultStyle,
}
wire_enum!(PinRole { Formula=0, Range=1, LocalStyle=2, Merge=3, Comment=4, Anchor=5, Chart=6, Pivot=7, Validation=8, ConditionalFormat=9, Print=10, Filter=11, Slicer=12, Navigation=13, DefaultStyle=14 });
impl PinRole {
    /// Only explicit occupied objects can veto an insertion. Source/rule
    /// ranges can be clipped or rebound while their old identity stays pinned.
    pub fn protects_tail(self) -> bool {
        matches!(
            self,
            Self::LocalStyle | Self::Merge | Self::Comment | Self::Anchor
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AxisPin {
    pub role: PinRole,
    pub slice: AxisSlice,
}
wire_struct!(AxisPin { role, slice });

/// Physical dimensions are optional so a default metric remains theme-independent.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct AxisSpan {
    pub slice: AxisSlice,
    pub hidden: bool,
    pub pixels: Option<u32>,
}
wire_struct!(AxisSpan {
    slice,
    hidden,
    pixels
});
impl AxisSpan {
    pub fn part(self, offset: u32, count: u32) -> Self {
        Self {
            slice: AxisSlice {
                first_offset: self.slice.first_offset + offset,
                count,
                ..self.slice
            },
            ..self
        }
    }
}

/// Coordinates in each splice refer to the order after all preceding splices.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AxisSplice {
    pub at: u32,
    pub before: Vec<AxisSpan>,
    pub after: Vec<AxisSpan>,
}
wire_struct!(AxisSplice { at, before, after });
#[derive(Clone, Debug, PartialEq)]
pub struct AxisEdit {
    pub splices: Vec<AxisSplice>,
    pub allocated: Option<AxisRun>,
    pub protect_tail: bool,
}
wire_struct!(AxisEdit {
    splices,
    allocated,
    protect_tail
});
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AxisPins(pub Vec<AxisPin>);

mod formula_projection;
pub use formula_projection::FormulaProjection;
impl Wire for AxisPins {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        self.0.write_to(w)
    }
    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self(Vec::read_from(r)?))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct RowId {
    pub run: AxisRunId,
    pub offset: u32,
}
wire_struct!(RowId { run, offset });

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ColId {
    pub run: AxisRunId,
    pub offset: u32,
}
wire_struct!(ColId { run, offset });

/// Zero-based logical coordinates, including hidden rows and columns.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address {
    row: u32,
    column: u32,
}

impl Address {
    pub fn new(row: u32, column: u32) -> Result<Self, ModelError> {
        if row >= MAX_ROWS || column >= MAX_COLUMNS {
            return Err(ModelError::new("cell address is outside the worksheet"));
        }
        Ok(Self { row, column })
    }

    pub fn row(self) -> u32 {
        self.row
    }
    pub fn column(self) -> u32 {
        self.column
    }
}

impl FromStr for Address {
    type Err = ModelError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let invalid = || ModelError::new("invalid A1 cell address");
        let input = input.strip_prefix('$').unwrap_or(input);
        let end = input.bytes().take_while(u8::is_ascii_alphabetic).count();
        if end == 0 || end > 3 {
            return Err(invalid());
        }
        let (column, row) = input.split_at(end);
        let row = row.strip_prefix('$').unwrap_or(row);
        if row.starts_with('0') || row.is_empty() || !row.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        let column = column.bytes().fold(0u32, |n, b| {
            n * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
        });
        let row = row.parse::<u32>().map_err(|_| invalid())?;
        Self::new(row - 1, column - 1)
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut chars = [0u8; 3];
        let mut start = chars.len();
        let mut column = self.column + 1;
        while column != 0 {
            column -= 1;
            start -= 1;
            chars[start] = b'A' + (column % 26) as u8;
            column /= 26;
        }
        for ch in &chars[start..] {
            write!(f, "{}", char::from(*ch))?;
        }
        write!(f, "{}", self.row + 1)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AxisRun {
    pub id: AxisRunId,
    /// Immutable after allocation. Detached offsets can still be named by undo history.
    pub length: u32,
}
wire_struct!(AxisRun { id, length });

#[derive(Clone, Debug, PartialEq)]
pub struct AxisSegment {
    pub run: AxisRunId,
    pub first: u32,
    pub length: u32,
    pub hidden: bool,
}
wire_struct!(AxisSegment {
    run,
    first,
    length,
    hidden
});

#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub runs: Vec<AxisRun>,
    /// Segments in logical sheet order. Multiple segments may refer to one original run.
    pub segments: Vec<AxisSegment>,
}
wire_struct!(Axis { runs, segments });

/// Sorted active intervals, used once per model verification across all occupied cells.
struct ActiveIntervals(BTreeMap<(AxisRunId, u32), u32>);

impl ActiveIntervals {
    fn contains(&self, run: AxisRunId, offset: u32) -> bool {
        self.0
            .range((run, 0)..=(run, offset))
            .next_back()
            .is_some_and(|(_, end)| offset < *end)
    }
}

impl Axis {
    pub fn validate_length(&self, expected: u32) -> Result<(), ModelError> {
        self.validated_intervals(expected).map(|_| ())
    }
    fn new(id: AxisRunId, length: u32) -> Self {
        Self {
            runs: vec![AxisRun { id, length }],
            segments: vec![AxisSegment {
                run: id,
                first: 0,
                length,
                hidden: false,
            }],
        }
    }

    fn validated_intervals(&self, expected: u32) -> Result<ActiveIntervals, ModelError> {
        let mut lengths = BTreeMap::new();
        for run in &self.runs {
            if run.length == 0
                || run.length > expected
                || lengths.insert(run.id, run.length).is_some()
            {
                return Err(ModelError::new("invalid or duplicate axis run"));
            }
        }
        let mut total = 0u32;
        let mut intervals = BTreeMap::new();
        for segment in &self.segments {
            let Some(length) = lengths.get(&segment.run) else {
                return Err(ModelError::new("axis segment references a missing run"));
            };
            let end = segment
                .first
                .checked_add(segment.length)
                .ok_or_else(|| ModelError::new("axis interval overflow"))?;
            if segment.length == 0 || end > *length {
                return Err(ModelError::new("axis segment is outside its run"));
            }
            if intervals
                .insert((segment.run, segment.first), end)
                .is_some()
            {
                return Err(ModelError::new("duplicate axis segment start"));
            }
            total = total
                .checked_add(segment.length)
                .ok_or_else(|| ModelError::new("axis length overflow"))?;
        }
        let mut previous = None;
        for (&(run, start), &end) in &intervals {
            if previous.is_some_and(|(old_run, old_end)| old_run == run && old_end > start) {
                return Err(ModelError::new(
                    "one axis identity occurs at multiple coordinates",
                ));
            }
            previous = Some((run, end));
        }
        if total != expected {
            return Err(ModelError::new("wrong logical axis length"));
        }
        Ok(ActiveIntervals(intervals))
    }

    fn identity_at(&self, mut rank: u32) -> Option<(AxisRunId, u32)> {
        for segment in &self.segments {
            if rank < segment.length {
                let offset = segment.first.checked_add(rank)?;
                return self
                    .runs
                    .iter()
                    .find(|run| run.id == segment.run && offset < run.length)
                    .map(|run| (run.id, offset));
            }
            rank -= segment.length;
        }
        None
    }

    fn rank_of(&self, run: AxisRunId, offset: u32) -> Option<u32> {
        if !self
            .runs
            .iter()
            .any(|entry| entry.id == run && offset < entry.length)
        {
            return None;
        }
        let mut rank = 0u32;
        for segment in &self.segments {
            if segment.run == run
                && (segment.first..segment.first.checked_add(segment.length)?).contains(&offset)
            {
                return rank.checked_add(offset - segment.first);
            }
            rank = rank.checked_add(segment.length)?;
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CellInput {
    Text(String),
    Number(f64),
    Boolean(bool),
    /// Preserved source including its leading equals sign. Binding and evaluation belong to calc.
    Formula(String),
}
wire_variants!(CellInput { Text(String)=0, Number(f64)=1, Boolean(bool)=2, Formula(String)=3 });

impl Validate for CellInput {
    fn validate(&self) -> Result<(), ModelError> {
        match self {
            Self::Number(value) if !value.is_finite() => {
                Err(ModelError::new("nonfinite cell number"))
            }
            Self::Formula(source)
                if !source
                    .strip_prefix('=')
                    .is_some_and(|expr| !expr.trim().is_empty()) =>
            {
                Err(ModelError::new("formula needs an expression after '='"))
            }
            _ => Ok(()),
        }
    }
}

type CellMap = BTreeMap<(RowId, ColId), CellInput>;

impl Wire for CellMap {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        (self.len() as u64).write_to(w)?;
        for ((row, column), input) in self {
            row.write_to(w)?;
            column.write_to(w)?;
            input.write_to(w)?;
        }
        Ok(())
    }

    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        let count = u64::read_from(r)?;
        let mut cells = Self::new();
        for _ in 0..count {
            let key = (RowId::read_from(r)?, ColId::read_from(r)?);
            if cells.last_key_value().is_some_and(|(last, _)| key <= *last) {
                return Err(invalid("duplicate or unordered sparse cell"));
            }
            cells.insert(key, CellInput::read_from(r)?);
        }
        Ok(cells)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub id: SheetId,
    pub name: String,
    pub rows: Axis,
    pub columns: Axis,
    // Only occupied cells are materialized. Point updates never shift unrelated cells.
    cells: CellMap,
}
wire_struct!(Sheet {
    id,
    name,
    rows,
    columns,
    cells
});

impl Sheet {
    /// Reconstruct a sparse sheet from a consistent database revision.
    pub fn from_cells(
        id: SheetId,
        name: String,
        rows: Axis,
        columns: Axis,
        cells: BTreeMap<(RowId, ColId), CellInput>,
    ) -> Result<Self, ModelError> {
        let sheet = Self {
            id,
            name,
            rows,
            columns,
            cells,
        };
        sheet.validate()?;
        Ok(sheet)
    }

    pub fn new(
        id: SheetId,
        name: impl Into<String>,
        row_run: AxisRunId,
        col_run: AxisRunId,
    ) -> Result<Self, ModelError> {
        let sheet = Self {
            id,
            name: name.into(),
            rows: Axis::new(row_run, MAX_ROWS),
            columns: Axis::new(col_run, MAX_COLUMNS),
            cells: CellMap::new(),
        };
        sheet.validate()?;
        Ok(sheet)
    }

    pub fn ids_at(&self, address: Address) -> Option<(RowId, ColId)> {
        let (row, row_offset) = self.rows.identity_at(address.row)?;
        let (col, col_offset) = self.columns.identity_at(address.column)?;
        Some((
            RowId {
                run: row,
                offset: row_offset,
            },
            ColId {
                run: col,
                offset: col_offset,
            },
        ))
    }

    pub fn address_of(&self, row: RowId, column: ColId) -> Option<Address> {
        Address::new(
            self.rows.rank_of(row.run, row.offset)?,
            self.columns.rank_of(column.run, column.offset)?,
        )
        .ok()
    }

    pub fn cells(&self) -> &BTreeMap<(RowId, ColId), CellInput> {
        &self.cells
    }

    pub fn get(&self, address: Address) -> Option<&CellInput> {
        let key = self.ids_at(address)?;
        self.cells.get(&key)
    }

    pub fn set(&mut self, address: Address, input: Option<CellInput>) -> Result<(), ModelError> {
        let key = self
            .ids_at(address)
            .ok_or_else(|| ModelError::new("unmapped logical address"))?;
        if let Some(value) = input {
            value.validate()?;
            self.cells.insert(key, value);
        } else {
            self.cells.remove(&key);
        }
        Ok(())
    }

    fn entity_ids(&self) -> impl Iterator<Item = u128> + '_ {
        std::iter::once(self.id.get()).chain(
            self.rows
                .runs
                .iter()
                .chain(&self.columns.runs)
                .map(|r| r.id.get()),
        )
    }
}

impl Validate for Sheet {
    fn validate(&self) -> Result<(), ModelError> {
        if self.name.trim().is_empty()
            || self.name.encode_utf16().count() > 31
            || self
                .name
                .chars()
                .any(|c| c.is_control() || "[]:*?/\\".contains(c))
            || self.name.starts_with('\'')
            || self.name.ends_with('\'')
        {
            return Err(ModelError::new("invalid sheet name"));
        }
        let rows = self.rows.validated_intervals(MAX_ROWS)?;
        let columns = self.columns.validated_intervals(MAX_COLUMNS)?;
        let mut ids = BTreeSet::new();
        if !self.entity_ids().all(|id| ids.insert(id)) {
            return Err(ModelError::new("duplicate sheet or axis identity"));
        }
        for ((row, column), value) in &self.cells {
            if !rows.contains(row.run, row.offset) || !columns.contains(column.run, column.offset) {
                return Err(ModelError::new(
                    "sparse cell references a missing row or column",
                ));
            }
            value.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workbook {
    pub active: SheetId,
    pub sheets: Vec<Sheet>,
}
wire_struct!(Workbook { active, sheets });

impl Workbook {
    pub fn new(first: Sheet) -> Self {
        Self {
            active: first.id,
            sheets: vec![first],
        }
    }

    pub(crate) fn entity_ids(&self) -> Vec<u128> {
        self.sheets.iter().flat_map(Sheet::entity_ids).collect()
    }
}

impl Validate for Workbook {
    fn validate(&self) -> Result<(), ModelError> {
        if !self.sheets.iter().any(|sheet| sheet.id == self.active) {
            return Err(ModelError::new("missing active worksheet"));
        }
        let mut names = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for sheet in &self.sheets {
            sheet.validate()?;
            if !names.insert(sheet.name.to_lowercase())
                || !sheet.entity_ids().all(|id| ids.insert(id))
            {
                return Err(ModelError::new("duplicate worksheet name or entity ID"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(n: u128) -> AxisRunId {
        AxisRunId::from_u128(n).unwrap()
    }
    fn sheet() -> Sheet {
        Sheet::new(SheetId::from_u128(1).unwrap(), "预算", run(2), run(3)).unwrap()
    }

    #[test]
    fn a1_boundaries_and_sparse_roundtrip() {
        let mut sheet = sheet();
        for (source, canonical) in [
            ("$a$1", "A1"),
            ("Z35", "Z35"),
            ("AA1", "AA1"),
            ("XFD1048576", "XFD1048576"),
        ] {
            let address: Address = source.parse().unwrap();
            assert_eq!(address.to_string(), canonical);
            let (row, column) = sheet.ids_at(address).unwrap();
            assert_eq!(sheet.address_of(row, column), Some(address));
        }
        for invalid in [
            "",
            "0",
            "A0",
            "A01",
            "XFE1",
            "XFD1048577",
            "XFD99999999999999999999",
            "AA",
            "$$",
            "汉1",
            "A+1",
            "A1:B2",
        ] {
            assert!(invalid.parse::<Address>().is_err(), "{invalid}");
        }
        let last = "XFD1048576".parse().unwrap();
        sheet
            .set(last, Some(CellInput::Formula("=首表!$B$2".into())))
            .unwrap();
        assert_eq!(sheet.cells().len(), 1);
        assert_eq!(sheet.rows.segments.len(), 1);
        let book = Workbook::new(sheet);
        let mut bytes = Vec::new();
        crate::encode(&book, &mut bytes).unwrap();
        assert_eq!(crate::decode::<Workbook>(&bytes[..]).unwrap(), book);
        assert!(bytes.len() < 1024);
    }

    #[test]
    fn hidden_segments_keep_excel_coordinates_and_fragmented_offsets_survive() {
        let mut sheet = sheet();
        let second = "A2".parse().unwrap();
        let (row, column) = sheet.ids_at(second).unwrap();
        sheet
            .set(second, Some(CellInput::Text("旧行".into())))
            .unwrap();
        sheet.rows.runs.push(AxisRun {
            id: run(4),
            length: 1,
        });
        sheet.rows.segments = vec![
            AxisSegment {
                run: run(2),
                first: 0,
                length: 1,
                hidden: true,
            },
            AxisSegment {
                run: run(4),
                first: 0,
                length: 1,
                hidden: false,
            },
            AxisSegment {
                run: run(2),
                first: 1,
                length: MAX_ROWS - 2,
                hidden: false,
            },
        ];
        sheet.validate().unwrap();
        let third = "A3".parse().unwrap();
        assert_eq!(sheet.address_of(row, column), Some(third));
        assert_eq!(sheet.get(third), Some(&CellInput::Text("旧行".into())));
        assert_eq!(sheet.get(second), None);
        sheet.set(third, None).unwrap();
        assert!(sheet.cells().is_empty());
        sheet.rows.segments[2].first = 0;
        assert!(sheet.validate().is_err());
    }

    #[test]
    fn malformed_axes_and_cross_sheet_aliases_are_rejected() {
        let mut damaged = sheet();
        let second = "B2".parse().unwrap();
        damaged.rows.segments[0].first = u32::MAX;
        assert!(damaged.ids_at(second).is_none());
        assert!(damaged.set(second, Some(CellInput::Boolean(true))).is_err());
        assert!(damaged.validate().is_err());
        damaged.rows.segments[0].first = 0;
        damaged.rows.segments[0].run = run(42);
        assert!(damaged.ids_at(second).is_none());
        assert!(damaged.validate().is_err());

        let mut first = sheet();
        first.set(second, Some(CellInput::Number(12.0))).unwrap();
        assert!(
            first
                .set(second, Some(CellInput::Number(f64::NAN)))
                .is_err()
        );
        assert_eq!(first.get(second), Some(&CellInput::Number(12.0)));
        let mut book = Workbook::new(first);
        let other = Sheet::new(SheetId::from_u128(33).unwrap(), "第二页", run(2), run(34)).unwrap();
        book.sheets.push(other);
        assert!(book.validate().is_err());
    }
}
