//! Sparse SpreadsheetML exchange. Opened packages retain a cryptographic source
//! identity; saving an authored document and patching an original are distinct operations.
use crate::{
    objects::Objects,
    opc::{Package, Parts},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Seek, Write},
};
use wenlan_calc::{FormulaBook, FormulaError, Rect, Scalar, print::PrintSetup, style::CellStyle};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{Address, CellInput, Sheet, Workbook},
};
mod book;
mod comments;
mod projection;
mod save;
use sha2::{Digest, Sha256};
use wenlan_model::id::FileId;
fn stable(domain: &[u8], source: &[u8], value: &[u8]) -> u128 {
    let mut hash = Sha256::new();
    hash.update(domain);
    hash.update(source);
    hash.update(value);
    u128::from_be_bytes(hash.finalize()[..16].try_into().expect("SHA-256 prefix"))
}
mod sheet;
mod strings;
mod styles;
pub(crate) mod xml;
pub use styles::Xf;
use xml::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub value: Scalar,
    pub formula: Option<String>,
    pub style: usize,
}
impl Cell {
    pub fn new(value: Scalar) -> Self {
        Self {
            value,
            formula: None,
            style: 0,
        }
    }
    pub fn formula(text: impl Into<String>, cache: Scalar) -> Self {
        Self {
            value: cache,
            formula: Some(text.into()),
            style: 0,
        }
    }
    fn input(&self) -> Option<CellInput> {
        if let Some(f) = &self.formula {
            return Some(CellInput::Formula(f.clone()));
        }
        match &self.value {
            Scalar::Blank => None,
            Scalar::Number(n) => Some(CellInput::Number(*n)),
            Scalar::Boolean(b) => Some(CellInput::Boolean(*b)),
            Scalar::Text(s) => Some(CellInput::Text(s.clone())),
            Scalar::Error(e) => Some(CellInput::Formula(format!("={e}"))),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowLayout {
    pub height: Option<f64>,
    pub hidden: bool,
    pub style: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnLayout {
    pub first: u32,
    pub last: u32,
    pub width: Option<f64>,
    pub hidden: bool,
    pub style: Option<usize>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrozenPane {
    pub rows: u32,
    pub columns: u32,
    pub top_left: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Validation {
    pub ranges: Vec<Rect>,
    pub kind: String,
    pub operator: Option<String>,
    pub allow_blank: bool,
    pub formula1: Option<String>,
    pub formula2: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Conditional {
    pub ranges: Vec<Rect>,
    pub kind: String,
    pub operator: Option<String>,
    pub priority: u32,
    pub dxf: Option<usize>,
    pub formulas: Vec<String>,
    pub stop_if_true: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub area: Rect,
    pub values: BTreeMap<u32, Vec<String>>,
    pub blanks: BTreeSet<u32>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub author: String,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct Worksheet {
    pub id: SheetId,
    pub name: String,
    pub part: String,
    source_number: Option<u32>,
    source_relation: Option<String>,
    pub cells: BTreeMap<(u32, u32), Cell>,
    pub rows: BTreeMap<u32, RowLayout>,
    pub columns: Vec<ColumnLayout>,
    pub merges: Vec<Rect>,
    pub pane: Option<FrozenPane>,
    pub validations: Vec<Validation>,
    pub conditions: Vec<Conditional>,
    pub filter: Option<Filter>,
    pub notes: BTreeMap<(u32, u32), Note>,
    pub print: PrintSetup,
    pub first_page: Option<u32>,
    pub header_margin: f64,
    pub footer_margin: f64,
    pub default_row_height: Option<f64>,
    pub default_column_width: Option<f64>,
}
impl Worksheet {
    pub fn new(id: SheetId, name: impl Into<String>, part: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            part: part.into(),
            source_number: None,
            source_relation: None,
            cells: BTreeMap::new(),
            rows: BTreeMap::new(),
            columns: vec![],
            merges: vec![],
            pane: None,
            validations: vec![],
            conditions: vec![],
            filter: None,
            notes: BTreeMap::new(),
            print: PrintSetup::default(),
            first_page: None,
            header_margin: 0.3,
            footer_margin: 0.3,
            default_row_height: None,
            default_column_width: None,
        }
    }
    pub fn cell(&self, addr: &str) -> io::Result<Option<&Cell>> {
        Ok(self.cells.get(&coord(addr)?))
    }
    pub fn set(&mut self, addr: &str, cell: Cell) -> io::Result<()> {
        self.cells.insert(coord(addr)?, cell);
        Ok(())
    }
}
pub struct Spreadsheet {
    pub sheets: Vec<Worksheet>,
    pub active: usize,
    pub styles: Vec<Xf>,
    pub differential_styles: Vec<CellStyle>,
    pub objects: Objects,
    original: Option<[u8; 32]>,
    restricted: bool,
    binding: Option<FileId>,
}
impl Spreadsheet {
    pub fn new(first: Worksheet) -> Self {
        Self {
            sheets: vec![first],
            active: 0,
            styles: vec![Xf::default()],
            differential_styles: vec![],
            objects: Objects::default(),
            original: None,
            restricted: false,
            binding: None,
        }
    }
    pub fn source_sha256(&self) -> Option<[u8; 32]> {
        self.original
    }
    pub fn read<R: Read + Seek>(pkg: &mut Package<R>) -> io::Result<Self> {
        book::read(pkg, None)
    }
    /// Use a stable local file binding when opening externally authored workbooks
    /// whose sheetId attributes survive changes to the package bytes.
    pub fn read_bound<R: Read + Seek>(pkg: &mut Package<R>, binding: FileId) -> io::Result<Self> {
        book::read(pkg, Some(binding))
    }
    pub fn write(&self, out: impl Write) -> io::Result<()> {
        if self.original.is_some() {
            return Err(bad(
                "imported workbook requires its original package; use save_original or explicit export_new",
            ));
        }
        self.export_new(out)
    }
    /// Export a newly authored OOXML representation. Callers choose this explicitly
    /// when converting an imported document to a new workbook.
    pub fn export_new(&self, out: impl Write) -> io::Result<()> {
        if self.restricted {
            return Err(bad("signed or macro-enabled source cannot be rebuilt"));
        }
        book::write(self, out)
    }
    /// Write verified source bytes with only the specified constant changes.
    pub fn save_original<R: Read + Seek>(
        &self,
        source: &mut Package<R>,
        changes: &[crate::preserve::CellEdit],
        out: impl Write,
    ) -> io::Result<()> {
        let digest = self
            .original
            .ok_or_else(|| bad("missing original workbook"))?;
        crate::preserve::patch_constants(source, digest, changes, out)
    }
    pub fn model(&self) -> io::Result<Workbook> {
        self.project_model(true)
    }
    fn project_model(&self, include_cells: bool) -> io::Result<Workbook> {
        let mut ids: BTreeSet<u128> = self.sheets.iter().map(|s| s.id.get()).collect();
        let mut axis = |ws: SheetId, tag: &[u8]| -> io::Result<AxisRunId> {
            let v = stable(b"wenlan.ooxml.axis.v1", &ws.to_bytes(), tag);
            if !ids.insert(v) {
                return Err(bad("axis identity collision"));
            }
            AxisRunId::from_u128(v).map_err(bad)
        };
        let mut sheets = vec![];
        for ws in &self.sheets {
            let mut s = Sheet::new(
                ws.id,
                ws.name.clone(),
                axis(ws.id, b"rows")?,
                axis(ws.id, b"columns")?,
            )
            .map_err(bad)?;
            if include_cells {
                for (&(r, c), cell) in &ws.cells {
                    if let Some(v) = cell.input() {
                        s.set(Address::new(r, c).map_err(bad)?, Some(v))
                            .map_err(bad)?
                    }
                }
            }
            projection::visibility(&mut s, ws)?;
            sheets.push(s)
        }
        let active = sheets
            .get(self.active)
            .ok_or_else(|| bad("invalid active worksheet"))?
            .id;
        Ok(Workbook { active, sheets })
    }
    pub fn formula_book(&self) -> io::Result<FormulaBook> {
        let mut b = FormulaBook::from_excel_model(&self.model()?).map_err(bad)?;
        for s in &self.sheets {
            projection::metrics(&mut b, s)?
        }
        b.recalculate();
        Ok(b)
    }
    /// A read-only viewer needs native axes and cached values without evaluating formulas.
    pub fn preview_axes(&self) -> io::Result<FormulaBook> {
        let mut axes = FormulaBook::from_excel_model(&self.project_model(false)?).map_err(bad)?;
        for sheet in &self.sheets {
            projection::metrics(&mut axes, sheet)?;
        }
        Ok(axes)
    }
}
