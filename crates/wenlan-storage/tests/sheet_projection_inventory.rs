use anyhow::Result;
use std::collections::BTreeMap;
use wenlan_calc::{
    Rect,
    axis::AxisIndex,
    chart::{Chart, Kind},
    pivot::{Pivot, Slicer, Summary},
    print::PrintSetup,
    rules::{BoundRect, Rule, Rules},
    sort::Filter,
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{AxisPin, PinRole, Sheet, Workbook},
    workspace::PageContent,
};
use wenlan_storage::database::{
    Change, Database, ReclaimOutcome,
    axis::{ProjectionData, StoredProjection, read_projection},
};
fn id(n: u128) -> [u8; 16] {
    n.to_be_bytes()
}
#[test]
fn native_feature_payloads_reopen_and_pin_only_their_intersections() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("workspace.sqlite");
    let mut db = Database::open(&path)?;
    db.create_workspace(id(1))?;
    let sheet = Sheet::new(
        SheetId::from_u128(3)?,
        "明细",
        AxisRunId::from_u128(4)?,
        AxisRunId::from_u128(5)?,
    )?;
    let sheet_id = sheet.id.to_bytes();
    let mut changes = vec![
        Change::CreateDocument {
            id: id(2),
            parent: None,
            title: "引用清单".into(),
            order: 0,
            now: 1,
        },
        Change::content(
            id(2),
            &PageContent::Spreadsheet(Workbook::new(sheet.clone())),
        )?,
    ];
    let object = |owner, kind: &str, payload: Vec<u8>, pins: Vec<AxisPin>| StoredProjection {
        id: id(owner),
        sheet: sheet_id,
        data: ProjectionData::Object {
            kind: kind.into(),
            search_text: String::new(),
            payload,
        },
        pins,
    };
    let mut projections = Vec::new();
    let mut chart = Chart::new(&sheet, Rect::new(12, 0, 14, 2)?, Kind::Line)?;
    chart.place(&sheet, Rect::new(68, 3, 75, 8)?, (0, 0), (0, 0))?;
    projections.push(object(11, "chart", chart.encode()?, chart.pins(&sheet)?));
    let mut pivot = Pivot::from_sheet(
        &sheet,
        Rect::new(18, 0, 21, 3)?,
        vec![0, 1],
        2,
        Summary::Sum,
    )?;
    pivot.slicers = vec![Slicer {
        field: 3,
        selected: None,
    }];
    let pins = pivot.pins(&sheet)?;
    assert!(pins.iter().any(|p| p.role == PinRole::Slicer));
    projections.push(object(12, "pivot", pivot.encode()?, pins));
    let mut print = PrintSetup {
        areas: vec![Rect::new(26, 0, 30, 1)?],
        ..Default::default()
    };
    print.bind(&sheet)?;
    projections.push(object(13, "print", print.encode()?, print.pins(&sheet)?));
    let filter = Filter::new(
        &sheet,
        Rect::new(32, 0, 36, 2)?,
        BTreeMap::from([(2, vec!["甲".into()])]),
    )?;
    projections.push(object(14, "filter", filter.encode()?, filter.pins(&sheet)?));
    let list = Rule::List {
        choices: vec!["甲".into(), "乙".into()],
        allow_blank: true,
    };
    let area = Rect::new(40, 0, 45, 0)?;
    let bound = BoundRect::bind(&sheet, area)?;
    let mut rules = Rules::new(sheet.id);
    rules.apply(&sheet, area, list.clone())?;
    projections.push(StoredProjection {
        id: id(15),
        sheet: sheet_id,
        data: ProjectionData::Range {
            kind: "validation".into(),
            first_row: bound.first.0,
            last_row: bound.last.0,
            first_col: bound.first.1,
            last_col: bound.last.1,
            expansion: "interior".into(),
            payload: list.encode()?,
        },
        pins: rules.pins(&sheet)?,
    });
    for p in &projections {
        changes.push(Change::projection(id(2), p)?);
    }
    db.commit(id(1), id(20), 0, &changes)?;
    drop(db);
    let mut reopened = Database::open(&path)?;
    for p in &projections {
        let got = read_projection(reopened.connection(), p.id)?.unwrap();
        assert_eq!(got.data, p.data);
        for pin in &p.pins {
            assert!(got.pins.iter().any(|v| v.role == pin.role
                && v.slice.run == pin.slice.run
                && v.slice.first_offset <= pin.slice.first_offset
                && v.slice.end() >= pin.slice.end()));
        }
    }
    let mut axis = AxisIndex::from_model(&sheet.rows, 20)?;
    let edit = axis.delete(10, 40, AxisRunId::from_u128(9)?)?;
    reopened.commit(
        id(1),
        id(21),
        1,
        &[Change::axis_edit(id(2), sheet_id, 0, &edit.edit, false)?],
    )?;
    reopened.checkpoint(id(1), &dir.path().join("checkpoints"))?;
    reopened.retire_undo_through(id(1), 2)?;
    for r in [13, 19, 28, 34, 43] {
        assert_eq!(
            reopened.reclaim_axis_slice(id(1), id(4), r, 1)?,
            ReclaimOutcome::RemainsReferenced
        );
    }
    for r in [10, 16, 24, 31, 38, 48] {
        assert_eq!(
            reopened.reclaim_axis_slice(id(1), id(4), r, 1)?,
            ReclaimOutcome::Reclaimed
        );
    }
    Ok(())
}
