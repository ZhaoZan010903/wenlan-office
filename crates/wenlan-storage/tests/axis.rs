use anyhow::{Context, Result};
use rusqlite::params;
use tempfile::{TempDir, tempdir};
use wenlan_calc::{FormulaBook, axis::AxisIndex};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{AxisPin, AxisSlice, CellInput, MAX_ROWS, PinRole, Sheet, Workbook},
    workspace::PageContent,
};
use wenlan_storage::database::{
    Change, Database, Id, ReclaimOutcome,
    axis::{self, ProjectionData, StoredProjection},
};
fn id(n: u128) -> Id {
    n.to_be_bytes()
}

#[test]
fn still_undoable_legacy_formula_with_unknown_targets_pins_the_earlier_deletion() -> Result<()> {
    let (dir, mut db, _, mut axis) = setup(|sheet| {
        sheet.set("A5".parse()?, Some(CellInput::Number(19.0)))?;
        sheet.set("B25".parse()?, Some(CellInput::Formula("=A5".into())))?;
        Ok(())
    })?;
    let change =
        |e: &wenlan_calc::axis::AxisChange, undo| Change::axis_edit(id(2), id(3), 0, &e.edit, undo);
    let target = axis.delete(4, 1, run(6))?;
    db.commit(id(1), id(11), 1, &[change(&target, false)?])?;
    let formula = axis.delete(23, 1, run(7))?;
    db.commit(id(1), id(12), 2, &[change(&formula, false)?])?;
    db.retire_undo_through(id(1), 2)?;
    db.checkpoint(id(1), &dir.path().join("snapshots"))?;
    assert_eq!(
        db.connection()
            .query_row("SELECT count(*) FROM cells WHERE kind='formula'", [], |r| r
                .get::<_, u32>(0))?,
        0
    );
    assert_eq!(
        db.reclaim_axis(id(1), id(4), 4)?,
        ReclaimOutcome::RemainsReferenced
    );
    db.commit(id(1), id(13), 3, &[change(&formula, true)?])?;
    assert_eq!(
        db.connection().query_row(
            "SELECT search_text FROM cells WHERE kind='formula'",
            [],
            |r| r.get::<_, String>(0)
        )?,
        "=A5"
    );
    db.commit(id(1), id(14), 4, &[change(&formula, false)?])?;
    db.retire_undo_through(id(1), 5)?;
    db.checkpoint(id(1), &dir.path().join("latest"))?;
    assert_eq!(db.reclaim_axis(id(1), id(4), 4)?, ReclaimOutcome::Reclaimed);
    Ok(())
}

#[test]
fn compatibility_replacement_and_restore_keep_resized_hidden_geometry() -> Result<()> {
    let (dir, mut db, _, mut axis) = setup(|_| Ok(()))?;
    let metric = axis.resize(3, 2, 73)?;
    let hide = axis.set_hidden(3, 2, true)?;
    let change = |axis: &wenlan_calc::axis::AxisChange, undo| {
        Change::axis_edit(id(2), id(3), 0, &axis.edit, undo)
    };
    db.commit(
        id(1),
        id(11),
        1,
        &[change(&metric, false)?, change(&hide, false)?],
    )?;
    let key: i64 = db.connection().query_row(
        "SELECT order_key FROM axis_segments WHERE sheet_id=? AND axis=0 AND first_offset=3",
        [id(3)],
        |r| r.get(0),
    )?;
    db.commit(
        id(1),
        id(12),
        2,
        &[Change::ReplaceAxisSegment {
            document: id(2),
            sheet: id(3),
            axis: 0,
            order: key,
            new_run: id(6),
        }],
    )?;
    let restore = Change::RestoreAxisSegment {
        document: id(2),
        sheet: id(3),
        axis: 0,
        order: key,
        old_run: id(4),
        first: 3,
    };
    let (runs, spans) = axis::read_layout(db.connection(), id(3), 0)?;
    let replaced = spans.iter().find(|s| s.slice.run == run(6)).unwrap();
    assert_eq!((replaced.pixels, replaced.hidden), (Some(73), true));
    let mut edited = AxisIndex::from_spans(&runs, &spans, 20)?;
    let resize = edited.resize(3, 2, 88)?;
    db.commit(id(1), id(13), 3, &[change(&resize, false)?])?;
    assert!(db.commit(id(1), id(14), 4, &[restore.clone()]).is_err());
    db.commit(id(1), id(15), 4, &[change(&resize, true)?, restore])?;
    drop(db);
    let db = Database::open(dir.path().join("data.sqlite"))?;
    let (_, live) = axis::read_layout(db.connection(), id(3), 0)?;
    let restored = live
        .iter()
        .find(|s| s.slice.run == run(4) && s.slice.first_offset == 3)
        .unwrap();
    assert_eq!((restored.pixels, restored.hidden), (Some(73), true));
    Ok(())
}

#[test]
fn v3_schema_upgrade_failure_rolls_back_all_ddl_and_can_be_retried() -> Result<()> {
    let (dir, db, _, _) = setup(|_| Ok(()))?;
    let path = dir.path().join("data.sqlite");
    db.connection().execute_batch("DROP TRIGGER legacy_range_pins; DROP VIEW legacy_axis_ranges;
    DROP TABLE axis_redo; DROP TABLE axis_heads; DROP TABLE axis_history; DROP TABLE projection_coverage; DROP INDEX pins_by_interval;
    CREATE TRIGGER legacy_range_pins AFTER INSERT ON sheet_ranges BEGIN SELECT 1; END;
    PRAGMA user_version=2")?;
    drop(db);
    assert!(Database::open(&path).is_err());
    let old = rusqlite::Connection::open(&path)?;
    assert_eq!(
        old.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))?,
        2
    );
    assert_eq!(old.query_row("SELECT count(*) FROM sqlite_schema WHERE name IN ('axis_redo','projection_coverage','legacy_axis_ranges','axis_heads','axis_history','pins_by_interval')",[],|r|r.get::<_,i32>(0))?,0);
    old.execute_batch("DROP TRIGGER legacy_range_pins")?;
    drop(old);
    let upgraded = Database::open(&path)?;
    assert_eq!(
        upgraded
            .connection()
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))?,
        3
    );
    assert_eq!(upgraded.revision(id(1))?, 1);
    assert_eq!(
        upgraded.connection().query_row(
            "SELECT count(*) FROM pragma_foreign_key_check",
            [],
            |r| r.get::<_, u32>(0)
        )?,
        0
    );
    Ok(())
}

#[test]
fn edited_a1_formula_and_original_binding_survive_reopen_with_correct_reclamation() -> Result<()> {
    let (dir, mut db, model, _) = setup(|s| {
        s.set("A1".parse()?, Some(CellInput::Formula("=B12".into())))?;
        s.set("B12".parse()?, Some(CellInput::Number(56.0)))?;
        Ok(())
    })?;
    let mut calc = FormulaBook::from_model(&model)?;
    let sheet = model.active;
    let (row, col) = calc.ids_at(sheet, 0, 0).unwrap();
    let edit = calc.insert_rows(sheet, 5, 1, run(6))?;
    let bound = calc.formula_projection(sheet, 0, 0)?.context("formula")?;
    assert_eq!(bound.source, "=B12");
    assert_eq!(bound.current_source, "=B13");
    db.commit(
        id(1),
        id(11),
        1,
        &[
            Change::axis_edit(id(2), id(3), 0, &edit.axis.edit, false)?,
            Change::bound_formula(id(2), id(3), id(15), row, col, &bound)?,
        ],
    )?;
    drop(db);
    let mut db = Database::open(dir.path().join("data.sqlite"))?;
    let stored = axis::read_bound_formula(db.connection(), id(15))?.context("bound cell")?;
    assert_eq!(stored, bound);
    let PageContent::Spreadsheet(model) =
        wenlan_storage::database::read_page_content(db.connection(), &id(2))?
    else {
        anyhow::bail!("expected workbook")
    };
    let mut reopened = FormulaBook::from_model(&model)?;
    reopened.restore_formula(sheet, 0, 0, &stored)?;
    assert_eq!(
        reopened.cell_input(sheet, 0, 0),
        Some(CellInput::Formula("=B13".into()))
    );
    db.retire_undo_through(id(1), 2)?;
    db.checkpoint(id(1), &dir.path().join("snapshot"))?;
    assert_eq!(
        db.reclaim_axis(id(1), id(4), MAX_ROWS - 1)?,
        ReclaimOutcome::Reclaimed
    );
    let update = |source: &str| -> Result<Change> {
        let mut bytes = Vec::new();
        wenlan_model::parts::encode(&CellInput::Formula(source.into()), &mut bytes)?;
        Ok(Change::SetCell {
            document: id(2),
            sheet: id(3),
            row_run: id(4),
            row_off: 0,
            col_run: id(5),
            col_off: 0,
            frame: Some(bytes),
        })
    };
    db.commit(id(1), id(12), 2, &[update("=C19")?, update("=B13")?])?;
    assert!(axis::read_bound_formula(db.connection(), id(15))?.is_none());
    db.commit(
        id(1),
        id(13),
        3,
        &[Change::bound_formula(
            id(2),
            id(3),
            id(15),
            row,
            col,
            &bound,
        )?],
    )?;
    assert_eq!(
        axis::read_bound_formula(db.connection(), id(15))?,
        Some(bound)
    );
    Ok(())
}
fn run(n: u128) -> AxisRunId {
    AxisRunId::from_u128(n).unwrap()
}
fn setup(
    mutator: impl FnOnce(&mut Sheet) -> Result<()>,
) -> Result<(TempDir, Database, Workbook, AxisIndex)> {
    let dir = tempdir()?;
    let mut db = Database::open(dir.path().join("data.sqlite"))?;
    let mut s = Sheet::new(SheetId::from_u128(3)?, "经营报表", run(4), run(5))?;
    mutator(&mut s)?;
    let index = AxisIndex::from_model(&s.rows, 21)?;
    let book = Workbook::new(s);
    db.create_workspace(id(1))?;
    db.commit(
        id(1),
        id(10),
        0,
        &[
            Change::CreateDocument {
                id: id(2),
                parent: None,
                title: "报表".into(),
                order: 0,
                now: 0,
            },
            Change::content(id(2), &PageContent::Spreadsheet(book.clone()))?,
        ],
    )?;
    Ok((dir, db, book, index))
}
fn object(owner: u128, role: PinRole, off: u32) -> StoredProjection {
    StoredProjection {
        id: id(owner),
        sheet: id(3),
        data: ProjectionData::Object {
            kind: "chart".into(),
            payload: vec![0x35, 0xe9],
            search_text: "一季度".into(),
        },
        pins: vec![AxisPin {
            role,
            slice: AxisSlice {
                run: run(4),
                first_offset: off,
                count: 1,
            },
        }],
    }
}
#[test]
fn inserting_checks_only_real_tail_occupancy_and_rolls_back_the_whole_batch() -> Result<()> {
    let (_dir, mut db, _, mut axis) = setup(|_| Ok(()))?;
    let insert = axis.insert(15, 1, run(6))?;
    let change = Change::axis_edit(id(2), id(3), 0, &insert.edit, false)?;
    for (j, role) in [
        PinRole::Merge,
        PinRole::Comment,
        PinRole::Anchor,
        PinRole::LocalStyle,
    ]
    .into_iter()
    .enumerate()
    {
        let at = object(11, role, MAX_ROWS - 1);
        assert!(
            db.commit(
                id(1),
                id(30 + j as u128),
                1,
                &[Change::projection(id(2), &at)?, change.clone()]
            )
            .is_err()
        );
        assert_eq!(db.revision(id(1))?, 1);
        assert!(axis::read_projection(db.connection(), id(11))?.is_none());
    }
    let mut frame = Vec::new();
    wenlan_model::parts::encode(&CellInput::Text("末行".into()), &mut frame)?;
    assert!(
        db.commit(
            id(1),
            id(39),
            1,
            &[
                Change::SetCell {
                    document: id(2),
                    sheet: id(3),
                    row_run: id(4),
                    row_off: MAX_ROWS - 1,
                    col_run: id(5),
                    col_off: 0,
                    frame: Some(frame)
                },
                change.clone()
            ]
        )
        .is_err()
    );
    let mut tx = vec![];
    for (j, role) in [
        PinRole::DefaultStyle,
        PinRole::Formula,
        PinRole::Validation,
        PinRole::Chart,
    ]
    .into_iter()
    .enumerate()
    {
        tx.push(Change::projection(
            id(2),
            &object(45 + j as u128, role, MAX_ROWS - 1),
        )?);
    }
    tx.push(change);
    db.commit(id(1), id(50), 1, &tx)?;
    let (runs, spans) = axis::read_layout(db.connection(), id(3), 0)?;
    let persisted = AxisIndex::from_spans(&runs, &spans, 21)?;
    assert_eq!(persisted.id_at(15), Some((run(6), 0)));
    assert_eq!(persisted.rank(run(4), MAX_ROWS - 1), None);
    Ok(())
}
#[test]
fn deletion_resize_sort_undo_redo_survive_reopen_without_shifting_sparse_cells() -> Result<()> {
    let (dir, mut db, _, mut axis) = setup(|s| {
        s.set("B5".parse()?, Some(CellInput::Number(42.0)))?;
        s.set("A1000000".parse()?, Some(CellInput::Boolean(true)))?;
        Ok(())
    })?;
    let metric = axis.resize(3, 7, 61)?;
    let hide = axis.set_hidden(4, 2, true)?;
    let sort = axis.reorder_ranks(3, &[5, 4, 3])?;
    let del = axis.delete(3, 4, run(6))?;
    let change =
        |e: &wenlan_calc::axis::AxisChange, undo| Change::axis_edit(id(2), id(3), 0, &e.edit, undo);
    db.commit(
        id(1),
        id(11),
        1,
        &[
            change(&metric, false)?,
            change(&hide, false)?,
            change(&sort, false)?,
            change(&del, false)?,
        ],
    )?;
    assert_eq!(
        db.connection()
            .query_row("SELECT count(*) FROM cells", [], |r| r.get::<_, u32>(0))?,
        1
    );
    drop(db);
    let mut db = Database::open(dir.path().join("data.sqlite"))?;
    let (runs, spans) = axis::read_layout(db.connection(), id(3), 0)?;
    let loaded = AxisIndex::from_spans(&runs, &spans, 21)?;
    for rank in [0, 3, 7, 999_999, MAX_ROWS - 1] {
        assert_eq!(loaded.id_at(rank), axis.id_at(rank));
        assert_eq!(loaded.pixel_at(rank), axis.pixel_at(rank));
    }
    db.commit(id(1), id(12), 2, &[change(&del, true)?])?;
    axis.undo(&del)?;
    let row: Vec<u8> = db.connection().query_row(
        "SELECT payload FROM cells WHERE row_run=? AND row_off=4 AND col_run=? AND col_off=1",
        params![id(4), id(5)],
        |r| r.get(0),
    )?;
    assert_eq!(
        wenlan_model::parts::decode::<CellInput>(&row[..])?,
        CellInput::Number(42.0)
    );
    let (runs, spans) = axis::read_layout(db.connection(), id(3), 0)?;
    assert_eq!(
        AxisIndex::from_spans(&runs, &spans, 21)?.spans(),
        axis.spans()
    );
    db.commit(id(1), id(13), 3, &[change(&del, false)?])?;
    assert_eq!(
        db.connection()
            .query_row("SELECT count(*) FROM cells", [], |r| r.get::<_, u32>(0))?,
        1
    );
    assert!(
        db.commit(id(1), id(14), 4, &[change(&sort, true)?])
            .is_err()
    );
    Ok(())
}
#[test]
fn persistent_formula_reference_inventory_keeps_only_intersecting_tombstones_then_retires_ids()
-> Result<()> {
    let (dir, mut db, book, mut axis) = setup(|s| {
        s.set("A1".parse()?, Some(CellInput::Formula("=B12*3".into())))?;
        s.set("B12".parse()?, Some(CellInput::Number(8.0)))?;
        Ok(())
    })?;
    let calc = FormulaBook::from_model(&book)?;
    let sid = book.sheets[0].id;
    let p = calc
        .formula_projection(sid, 0, 0)?
        .context("A1 must have a real bound formula")?;
    let (row, column) = calc.ids_at(sid, 0, 0).unwrap();
    let at = StoredProjection {
        id: id(16),
        sheet: id(3),
        data: ProjectionData::Formula {
            source: p.source,
            syntax_version: p.syntax_version,
            bindings: p.bindings,
            row,
            column,
        },
        pins: p.pins,
    };
    let del = axis.delete(8, 8, run(6))?;
    let changes = [
        Change::projection(id(2), &at)?,
        Change::axis_edit(id(2), id(3), 0, &del.edit, false)?,
    ];
    db.commit(id(1), id(11), 1, &changes)?;
    let restored = axis::read_projection(db.connection(), id(16))?.unwrap();
    assert_eq!(restored.data, at.data);
    assert!(restored.pins.iter().any(|p| p.slice.run == run(4)
        && p.slice.first_offset <= 11
        && p.slice.end().unwrap() > 11));
    assert_eq!(
        db.reclaim_axis_slice(id(1), id(4), 8, 2)?,
        ReclaimOutcome::OutsideRecoveryBoundary
    );
    db.checkpoint(id(1), &dir.path().join("snapshots"))?;
    db.retire_undo_through(id(1), 2)?;
    assert_eq!(
        db.reclaim_axis_slice(id(1), id(4), 8, 2)?,
        ReclaimOutcome::Reclaimed
    );
    assert_eq!(
        db.reclaim_axis_slice(id(1), id(4), 11, 1)?,
        ReclaimOutcome::RemainsReferenced
    );
    assert_eq!(
        db.reclaim_axis_slice(id(1), id(4), 12, 4)?,
        ReclaimOutcome::Reclaimed
    );
    // Removing the formula value and the corresponding binding is one immutable revision.
    db.commit(
        id(1),
        id(12),
        2,
        &[
            Change::SetCell {
                document: id(2),
                sheet: id(3),
                row_run: id(4),
                row_off: 0,
                col_run: id(5),
                col_off: 0,
                frame: None,
            },
            Change::RemoveProjection {
                document: id(2),
                id: id(16),
            },
        ],
    )?;
    assert_eq!(
        db.reclaim_axis(id(1), id(4), 10)?,
        ReclaimOutcome::Reclaimed
    );
    drop(db);
    let mut db = Database::open(dir.path().join("data.sqlite"))?;
    assert!(
        db.commit(
            id(1),
            id(13),
            3,
            &[Change::axis_edit(id(2), id(3), 0, &del.edit, true)?]
        )
        .is_err()
    );
    assert!(
        db.connection()
            .execute(
                "INSERT INTO axis_segments VALUES(?,0,42,?,11,1,1,NULL)",
                params![id(3), id(4)]
            )
            .is_err()
    );
    assert!(db.pin_axis(id(78), "older-format", id(4), 11, 1).is_err());
    Ok(())
}

#[test]
fn unknown_v2_projection_remains_conservative_after_read_edit_write_and_recognized_notes_are_precise()
-> Result<()> {
    let (dir, db, _, mut index) = setup(|_| Ok(()))?;
    // Drop the additive v3 objects and populate the original v2 tables exactly
    // as the YanYe importer did, then open the profile using the normal upgrade.
    let c = db.connection();
    c.execute_batch("DROP TRIGGER legacy_range_pins; DROP VIEW legacy_axis_ranges; DROP TABLE axis_redo; DROP TABLE axis_heads; DROP TABLE axis_history; DROP TABLE projection_coverage; DROP INDEX pins_by_interval; PRAGMA user_version=2")?;
    for (n, k) in [(13, "sheet_object"), (14, "sheet_range")] {
        c.execute(
            "INSERT INTO entities VALUES(?,?,?)",
            params![id(n), id(2), k],
        )?;
    }
    c.execute(
        "INSERT INTO sheet_objects VALUES(?,?,'unparsed-v2',?, '')",
        params![id(13), id(3), vec![7u8, 31, 91]],
    )?;
    c.execute(
        "INSERT INTO sheet_ranges VALUES(?,?,'notes',?,6,?,6,?,2,?,2,'fixed',?)",
        params![id(14), id(3), id(4), id(4), id(5), id(5), br#""my note""#],
    )?;
    drop(db);
    let mut db = Database::open(dir.path().join("data.sqlite"))?;
    let unknown = axis::read_projection(db.connection(), id(13))?.unwrap();
    assert!(
        matches!(&unknown.data,ProjectionData::Unclassified(value) if matches!(value.as_ref(),ProjectionData::Object{payload,..} if payload==&[7,31,91]))
    );
    let note = axis::read_projection(db.connection(), id(14))?.unwrap();
    assert!(
        note.pins
            .iter()
            .any(|p| p.role == PinRole::Comment && p.slice.first_offset == 6)
    );
    let del = index.delete(5, 3, run(6))?;
    db.commit(
        id(1),
        id(15),
        1,
        &[
            Change::projection(id(2), &unknown)?,
            Change::axis_edit(id(2), id(3), 0, &del.edit, false)?,
        ],
    )?;
    db.retire_undo_through(id(1), 2)?;
    db.checkpoint(id(1), &dir.path().join("snapshots"))?;
    assert_eq!(
        db.reclaim_axis_slice(id(1), id(4), 5, 1)?,
        ReclaimOutcome::RemainsReferenced
    );
    db.commit(
        id(1),
        id(16),
        2,
        &[Change::RemoveProjection {
            document: id(2),
            id: id(13),
        }],
    )?;
    assert_eq!(
        db.reclaim_axis_slice(id(1), id(4), 5, 1)?,
        ReclaimOutcome::Reclaimed
    );
    assert_eq!(
        db.reclaim_axis_slice(id(1), id(4), 6, 1)?,
        ReclaimOutcome::RemainsReferenced
    );
    Ok(())
}
#[test]
fn purged_workbook_and_reclaimed_entire_run_never_supply_fresh_ids() -> Result<()> {
    let (dir, mut db, _, mut axis) = setup(|_| Ok(()))?;
    let change = axis.delete(0, MAX_ROWS, run(6))?;
    db.commit(
        id(1),
        id(11),
        1,
        &[Change::axis_edit(id(2), id(3), 0, &change.edit, false)?],
    )?;
    db.retire_undo_through(id(1), 2)?;
    db.checkpoint(id(1), &dir.path().join("snapshots"))?;
    db.compact(id(1))?;
    assert_eq!(db.reclaim_axis(id(1), id(4), 0)?, ReclaimOutcome::Reclaimed);
    drop(db);
    let mut db = Database::open(dir.path().join("data.sqlite"))?;
    let (runs, spans) = axis::read_layout(db.connection(), id(3), 0)?;
    let mut recovered = AxisIndex::from_spans(&runs, &spans, 21)?;
    // The live index no longer knows the reclaimed run. SQLite's permanent
    // retirement marker detects even an externally supplied stale allocator ID.
    let forged = recovered.delete(1, 1, run(4))?;
    assert!(
        db.commit(
            id(1),
            id(12),
            2,
            &[Change::axis_edit(id(2), id(3), 0, &forged.edit, false)?]
        )
        .is_err()
    );
    db.commit(
        id(1),
        id(13),
        2,
        &[Change::Recycle {
            document: id(2),
            deleted_at: Some(70),
        }],
    )?;
    db.retire_undo_through(id(1), 3)?;
    db.checkpoint(id(1), &dir.path().join("copies"))?;
    assert_eq!(
        db.reclaim_document(id(1), id(2))?,
        ReclaimOutcome::Reclaimed
    );
    let alien = Sheet::new(SheetId::from_u128(20)?, "新表", run(6), run(21))?;
    assert!(
        db.commit(
            id(1),
            id(14),
            3,
            &[
                Change::CreateDocument {
                    id: id(22),
                    parent: None,
                    title: "后继".into(),
                    order: 0,
                    now: 0
                },
                Change::content(id(22), &PageContent::Spreadsheet(Workbook::new(alien)))?
            ]
        )
        .is_err()
    );
    Ok(())
}
