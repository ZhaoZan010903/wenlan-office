//! Stable rule, reference, and object projections. Legacy opaque payloads may be
//! read without declaring their reference inventory complete.
use super::{Id, content::entity};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use wenlan_model::{
    id::AxisRunId,
    sheet::{AxisPin, AxisSlice, CellInput, ColId, FormulaProjection, PinRole, RowId},
};

#[derive(Clone, Debug, PartialEq)]
pub struct StoredProjection {
    pub id: Id,
    pub sheet: Id,
    pub data: ProjectionData,
    pub pins: Vec<AxisPin>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ProjectionData {
    /// No complete reference inventory is available for this payload.
    Unclassified(Box<ProjectionData>),
    LegacyFormula {
        source: String,
        syntax_version: u32,
        bindings: Vec<u8>,
    },
    Object {
        kind: String,
        payload: Vec<u8>,
        search_text: String,
    },
    Range {
        kind: String,
        first_row: RowId,
        last_row: RowId,
        first_col: ColId,
        last_col: ColId,
        expansion: String,
        payload: Vec<u8>,
    },
    Formula {
        source: String,
        syntax_version: u32,
        bindings: Vec<u8>,
        row: RowId,
        column: ColId,
    },
}
/// Row-coordinate fields are separate from opaque payloads so the journal can
/// stream both byte frames with the same versioned formatter as other changes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectionRow {
    id: Id,
    sheet: Id,
    kind: String,
    category: String,
    text: String,
    syntax: u32,
    unclassified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current_source: Option<String>,
    coordinates: Vec<(Id, u32)>,
    #[serde(with = "super::frames")]
    payload: Vec<u8>,
    #[serde(with = "super::frames")]
    pins: Vec<u8>,
}
pub(super) fn pack(p: &StoredProjection) -> Result<ProjectionRow> {
    let (data, unclassified) = match &p.data {
        ProjectionData::Unclassified(data) => (data.as_ref(), true),
        data => (data, false),
    };
    let (category, kind, text, syntax, coordinates, payload) = match data {
        ProjectionData::Unclassified(_) => bail!("nested unclassified projection"),
        ProjectionData::LegacyFormula {
            source,
            syntax_version,
            bindings,
        } => (
            "formula",
            "formula".into(),
            source.clone(),
            *syntax_version,
            vec![],
            bindings,
        ),
        ProjectionData::Object {
            kind,
            payload,
            search_text,
        } => (
            "object",
            kind.clone(),
            search_text.clone(),
            0,
            vec![],
            payload,
        ),
        ProjectionData::Range {
            kind,
            first_row: a,
            last_row: b,
            first_col: c,
            last_col: d,
            expansion,
            payload,
        } => (
            "range",
            kind.clone(),
            expansion.clone(),
            0,
            vec![
                (a.run.to_bytes(), a.offset),
                (b.run.to_bytes(), b.offset),
                (c.run.to_bytes(), c.offset),
                (d.run.to_bytes(), d.offset),
            ],
            payload,
        ),
        ProjectionData::Formula {
            source,
            syntax_version,
            bindings,
            row,
            column,
        } => (
            "formula",
            "formula".into(),
            source.clone(),
            *syntax_version,
            vec![
                (row.run.to_bytes(), row.offset),
                (column.run.to_bytes(), column.offset),
            ],
            bindings,
        ),
    };
    Ok(ProjectionRow {
        id: p.id,
        sheet: p.sheet,
        kind,
        category: category.into(),
        text,
        syntax,
        coordinates,
        unclassified: unclassified || matches!(data, ProjectionData::LegacyFormula { .. }),
        current_source: None,
        payload: payload.clone(),
        pins: super::content::packed(&wenlan_model::sheet::AxisPins(p.pins.clone()))?,
    })
}
pub(super) fn bound(
    sheet: Id,
    id: Id,
    row: RowId,
    column: ColId,
    p: &FormulaProjection,
) -> Result<ProjectionRow> {
    let projection = StoredProjection {
        id,
        sheet,
        pins: p.pins.clone(),
        data: ProjectionData::Formula {
            source: p.source.clone(),
            syntax_version: p.syntax_version,
            bindings: p.bindings.clone(),
            row,
            column,
        },
    };
    let mut value = pack(&projection)?;
    value.current_source = Some(p.current_source.clone());
    Ok(value)
}
const ROLES: [PinRole; 15] = [
    PinRole::Formula,
    PinRole::Range,
    PinRole::LocalStyle,
    PinRole::Merge,
    PinRole::Comment,
    PinRole::Anchor,
    PinRole::Chart,
    PinRole::Pivot,
    PinRole::Validation,
    PinRole::ConditionalFormat,
    PinRole::Print,
    PinRole::Filter,
    PinRole::Slicer,
    PinRole::Navigation,
    PinRole::DefaultStyle,
];
fn role_name(role: PinRole) -> String {
    format!("typed:{}", role as u8)
}
pub(super) fn write_pin(tx: &Transaction<'_>, doc: &Id, owner: &Id, pin: AxisPin) -> Result<()> {
    let run = pin.slice.run.to_bytes();
    let end = pin.slice.end().context("invalid pinned interval")?;
    let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM axis_runs WHERE doc_id=?1 AND run_id=?2 AND length>=?3) AND NOT EXISTS(SELECT 1 FROM retired_axis_intervals WHERE run_id=?2 AND first_offset<?3 AND first_offset+count>?4)",params![doc,run,end,pin.slice.first_offset],|r|r.get(0))?;
    ensure!(valid, "pin is outside workbook, beyond run, or retired");
    tx.execute("INSERT INTO axis_pins(owner_id,role,run_id,first_offset,count) VALUES(?,?,?,?,?) ON CONFLICT(owner_id,role,run_id,first_offset) DO UPDATE SET count=max(count,excluded.count)",params![owner,role_name(pin.role),run,pin.slice.first_offset,pin.slice.count])?;
    Ok(())
}
pub(super) fn put(tx: &Transaction<'_>, doc: &Id, p: &ProjectionRow) -> Result<()> {
    super::check_sheet(tx, doc, &p.sheet)?;
    let table = match p.category.as_str() {
        "object" => "sheet_object",
        "range" => "sheet_range",
        "formula" => "sheet_formula",
        _ => bail!("unknown spreadsheet projection"),
    };
    let current: Option<(Id, String)> = tx
        .query_row(
            "SELECT doc_id,kind FROM entities WHERE entity_id=?",
            [p.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if current.is_some() {
        let own:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sheet_objects WHERE object_id=?1 AND sheet_id=?2 AND ?3='object' UNION ALL SELECT 1 FROM sheet_ranges WHERE range_id=?1 AND sheet_id=?2 AND ?3='range' UNION ALL SELECT 1 FROM formula_defs WHERE formula_id=?1 AND sheet_id=?2 AND ?3='formula')",params![p.id,p.sheet,p.category],|r|r.get(0))?;
        ensure!(
            own,
            "projection ID already belongs to another object or sheet"
        );
    } else {
        entity(tx, doc, &p.id, table)?;
    }
    let mut pins =
        wenlan_model::parts::decode::<wenlan_model::sheet::AxisPins>(p.pins.as_slice())?.0;
    let pin_at = |coord: (Id, u32), axis: i64, role: PinRole| -> Result<AxisPin> {
        let known:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM axis_runs WHERE run_id=? AND sheet_id=? AND axis=? AND length>?)",params![coord.0,p.sheet,axis,coord.1],|r|r.get(0))?;
        ensure!(known, "bad projection endpoint");
        Ok(AxisPin {
            role,
            slice: AxisSlice {
                run: AxisRunId::from_bytes(coord.0)?,
                first_offset: coord.1,
                count: 1,
            },
        })
    };
    let mut formula_location = None;
    let mut bound_input: Option<String> = None;
    match p.category.as_str() {
        "object" => {
            ensure!(
                !p.kind.is_empty() && p.coordinates.is_empty(),
                "invalid sheet object"
            );
            tx.execute("INSERT INTO sheet_objects VALUES(?,?,?,?,?) ON CONFLICT(object_id) DO UPDATE SET kind=excluded.kind,payload=excluded.payload,search_text=excluded.search_text",params![p.id,p.sheet,p.kind,p.payload,p.text])?;
        }
        "range" => {
            let [a, b, c, d] = p.coordinates[..] else {
                bail!("range needs four endpoints")
            };
            ensure!(!p.kind.is_empty(), "missing range kind");
            // A full-axis inherited style is registered explicitly by its caller.
            let role = match p.kind.as_str() {
                "default_style" => PinRole::DefaultStyle,
                "merge" | "merges" => PinRole::Merge,
                "style" | "styles" | "local_style" => PinRole::LocalStyle,
                "note" | "notes" | "comment" => PinRole::Comment,
                "anchor" => PinRole::Anchor,
                _ => PinRole::Range,
            };
            for (coord, axis) in [(a, 0), (b, 0), (c, 1), (d, 1)] {
                pins.push(pin_at(coord, axis, role)?);
            }
            tx.execute("INSERT INTO sheet_ranges VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(range_id) DO UPDATE SET kind=excluded.kind,first_row_run=excluded.first_row_run,first_row_off=excluded.first_row_off,last_row_run=excluded.last_row_run,last_row_off=excluded.last_row_off,first_col_run=excluded.first_col_run,first_col_off=excluded.first_col_off,last_col_run=excluded.last_col_run,last_col_off=excluded.last_col_off,expansion=excluded.expansion,payload=excluded.payload",params![p.id,p.sheet,p.kind,a.0,a.1,b.0,b.1,c.0,c.1,d.0,d.1,p.text,p.payload])?;
        }
        "formula" => {
            if let [r, c] = p.coordinates[..] {
                ensure!(
                    p.text.starts_with('=') && p.syntax > 0,
                    "invalid formula definition"
                );
                pin_at(r, 0, PinRole::Formula)?;
                pin_at(c, 1, PinRole::Formula)?;
                if let Some(current) = &p.current_source {
                    let row = RowId {
                        run: AxisRunId::from_bytes(r.0)?,
                        offset: r.1,
                    };
                    let col = ColId {
                        run: AxisRunId::from_bytes(c.0)?,
                        offset: c.1,
                    };
                    super::spreadsheets::put_cell(
                        tx,
                        &p.sheet,
                        row,
                        col,
                        Some(&CellInput::Formula(current.clone())),
                    )?;
                }
                bound_input=tx.query_row("SELECT search_text FROM cells WHERE sheet_id=? AND row_run=? AND row_off=? AND col_run=? AND col_off=? AND kind='formula'",params![p.sheet,r.0,r.1,c.0,c.1],|r|r.get(0)).optional()?;
                formula_location = Some((r, c));
            } else {
                ensure!(
                    p.unclassified && p.coordinates.is_empty(),
                    "formula needs a stable cell"
                );
            }
            tx.execute("INSERT INTO formula_defs VALUES(?,?,?,?,?) ON CONFLICT(formula_id) DO UPDATE SET source=excluded.source,syntax_version=excluded.syntax_version,bindings=excluded.bindings",params![p.id,p.sheet,p.text,p.syntax,p.payload])?;
        }
        _ => bail!("unknown projection kind"),
    }
    tx.execute("DELETE FROM axis_pins WHERE owner_id=?", [p.id])?;
    if p.unclassified {
        tx.execute("DELETE FROM projection_coverage WHERE owner_id=?", [p.id])?;
        return Ok(());
    }
    tx.execute("INSERT INTO projection_coverage VALUES(?,?,?,?,?,?) ON CONFLICT(owner_id) DO UPDATE SET row_run=excluded.row_run,row_off=excluded.row_off,col_run=excluded.col_run,col_off=excluded.col_off,bound_input=excluded.bound_input",params![p.id,formula_location.map(|v|v.0.0),formula_location.map(|v|v.0.1),formula_location.map(|v|v.1.0),formula_location.map(|v|v.1.1),bound_input])?;
    for pin in pins {
        write_pin(tx, doc, &p.id, pin)?;
    }
    Ok(())
}
pub(super) fn remove(tx: &Transaction<'_>, doc: &Id, id: Id) -> Result<()> {
    ensure!(tx.execute("DELETE FROM entities WHERE entity_id=? AND doc_id=? AND (EXISTS(SELECT 1 FROM sheet_objects WHERE object_id=entity_id) OR EXISTS(SELECT 1 FROM sheet_ranges WHERE range_id=entity_id) OR EXISTS(SELECT 1 FROM formula_defs WHERE formula_id=entity_id))",params![id,doc])?==1,"unknown projection in document");
    Ok(())
}
pub fn read_projection(conn: &Connection, id: Id) -> Result<Option<StoredProjection>> {
    if conn.is_autocommit() {
        let tx = conn.unchecked_transaction()?;
        let value = read_projection(&tx, id)?;
        tx.commit()?;
        return Ok(value);
    }
    let object = conn
        .query_row(
            "SELECT sheet_id,kind,payload,search_text FROM sheet_objects WHERE object_id=?",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    ProjectionData::Object {
                        kind: r.get(1)?,
                        payload: r.get(2)?,
                        search_text: r.get(3)?,
                    },
                ))
            },
        )
        .optional()?;
    let data = if let Some(obj) = object {
        obj
    } else {
        let row = |r: Id, o: u32| -> Result<RowId> {
            Ok(RowId {
                run: AxisRunId::from_bytes(r)?,
                offset: o,
            })
        };
        let col = |r: Id, o: u32| -> Result<ColId> {
            Ok(ColId {
                run: AxisRunId::from_bytes(r)?,
                offset: o,
            })
        };
        let mut q = conn.prepare("SELECT * FROM sheet_ranges WHERE range_id=?")?;
        let mut ranges = q.query([id])?;
        if let Some(r) = ranges.next()? {
            (
                r.get(1)?,
                ProjectionData::Range {
                    kind: r.get(2)?,
                    first_row: row(r.get(3)?, r.get(4)?)?,
                    last_row: row(r.get(5)?, r.get(6)?)?,
                    first_col: col(r.get(7)?, r.get(8)?)?,
                    last_col: col(r.get(9)?, r.get(10)?)?,
                    expansion: r.get(11)?,
                    payload: r.get(12)?,
                },
            )
        } else {
            let mut q=conn.prepare("SELECT f.sheet_id,f.source,f.syntax_version,f.bindings,c.row_run,c.row_off,c.col_run,c.col_off FROM formula_defs f LEFT JOIN projection_coverage c ON c.owner_id=f.formula_id WHERE f.formula_id=?")?;
            let mut rs = q.query([id])?;
            let Some(r) = rs.next()? else { return Ok(None) };
            let data = if let Some(run) = r.get::<_, Option<Id>>(4)? {
                ProjectionData::Formula {
                    source: r.get(1)?,
                    syntax_version: r.get(2)?,
                    bindings: r.get(3)?,
                    row: row(run, r.get(5)?)?,
                    column: col(r.get(6)?, r.get(7)?)?,
                }
            } else {
                ProjectionData::LegacyFormula {
                    source: r.get(1)?,
                    syntax_version: r.get(2)?,
                    bindings: r.get(3)?,
                }
            };
            (r.get(0)?, data)
        }
    };
    let mut pins = vec![];
    let mut q=conn.prepare("SELECT role,run_id,first_offset,count FROM axis_pins WHERE owner_id=? ORDER BY role,run_id,first_offset")?;
    let mut rs = q.query([id])?;
    while let Some(r) = rs.next()? {
        let name: String = r.get(0)?;
        let Some(index) = name.strip_prefix("typed:") else {
            continue;
        };
        pins.push(AxisPin {
            role: *ROLES
                .get(index.parse::<usize>()?)
                .context("unknown pin role")?,
            slice: AxisSlice {
                run: AxisRunId::from_bytes(r.get(1)?)?,
                first_offset: r.get(2)?,
                count: r.get(3)?,
            },
        });
    }
    let classified: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM projection_coverage WHERE owner_id=?)",
        [id],
        |r| r.get(0),
    )?;
    Ok(Some(StoredProjection {
        id,
        sheet: data.0,
        data: if classified {
            data.1
        } else {
            ProjectionData::Unclassified(Box::new(data.1))
        },
        pins,
    }))
}

/// A standalone cell rewrite invalidates its old binding even if the user
/// subsequently types the old A1 text again. Structural undo restores the
/// archived cell through its original identity.
pub fn read_bound_formula(conn: &Connection, id: Id) -> Result<Option<FormulaProjection>> {
    if conn.is_autocommit() {
        let tx = conn.unchecked_transaction()?;
        let p = read_bound_formula(&tx, id)?;
        tx.commit()?;
        return Ok(p);
    }
    let current:Option<String>=conn.query_row("SELECT p.bound_input FROM projection_coverage p JOIN cells c ON c.row_run=p.row_run AND c.row_off=p.row_off AND c.col_run=p.col_run AND c.col_off=p.col_off AND c.kind='formula' AND c.search_text=p.bound_input WHERE p.owner_id=?",[id],|r|r.get(0)).optional()?;
    let Some(current_source) = current else {
        return Ok(None);
    };
    let Some(p) = read_projection(conn, id)? else {
        return Ok(None);
    };
    let ProjectionData::Formula {
        source,
        syntax_version,
        bindings,
        ..
    } = p.data
    else {
        return Ok(None);
    };
    Ok(Some(FormulaProjection {
        source,
        current_source,
        syntax_version,
        bindings,
        pins: p.pins,
    }))
}
