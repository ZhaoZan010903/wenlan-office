use anyhow::Result;
use rusqlite::params;
use std::{
    fs,
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

#[test]
fn two_connections_resolve_revision_races_and_confirm_duplicate_delivery_once() -> Result<()> {
    use std::sync::Barrier;

    let tmp = tempdir()?;
    let path = tmp.path().join("workspace.sqlite");
    // First-start can race too. Perform this stage separately so a failed open cannot leave a
    // worker waiting for a commit barrier that the other worker will never reach.
    let opening = Barrier::new(2);
    let (left, right) = thread::scope(|scope| {
        let open = || {
            opening.wait();
            Database::open(&path)
        };
        let a = scope.spawn(open);
        let b = scope.spawn(open);
        (a.join().unwrap(), b.join().unwrap())
    });
    let mut left = left?;
    let mut right = right?;
    left.create_workspace(id(1))?;

    let first = Barrier::new(2);
    let retry = Barrier::new(2);
    let work = |db: &mut Database, number: u128| {
        let batch = [
            page(number),
            Change::Rename {
                document: id(number),
                title: format!("提交{number}"),
            },
        ];
        first.wait();
        let result = db.commit(id(1), id(number + 20), 0, &batch);
        retry.wait();
        let duplicate = db.commit(id(1), id(90), 1, &[page(91)]);
        (result, duplicate)
    };
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| work(&mut left, 2));
        let b = scope.spawn(|| work(&mut right, 3));
        (a.join().unwrap(), b.join().unwrap())
    });
    let winner = match (a.0, b.0) {
        (Ok(1), Err(e)) => {
            assert!(
                e.to_string().contains("workspace revision conflict"),
                "{e:#}"
            );
            2
        }
        (Err(e), Ok(1)) => {
            assert!(
                e.to_string().contains("workspace revision conflict"),
                "{e:#}"
            );
            3
        }
        other => panic!("expected one revision-1 commit and one stale writer: {other:?}"),
    };
    assert_eq!(a.1?, 2);
    assert_eq!(b.1?, 2);
    drop((left, right));
    let reopened = Database::open(&path)?;
    assert_eq!(reopened.revision(id(1))?, 2);
    let mut q = reopened
        .connection()
        .prepare("SELECT doc_id,title,doc_rev FROM documents ORDER BY doc_id")?;
    let docs = q
        .query_map([], |r| {
            Ok((
                r.get::<_, Id>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(
        docs,
        vec![
            (id(winner), format!("提交{winner}"), 1),
            (id(91), "页面91".into(), 2)
        ]
    );
    let mut q = reopened
        .connection()
        .prepare("SELECT op_id,commit_rev FROM operations ORDER BY commit_rev")?;
    let receipts = q
        .query_map([], |r| Ok((r.get::<_, Id>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(receipts, vec![(id(winner + 20), 1), (id(90), 2)]);
    Ok(())
}

#[test]
fn sqlite_full_mid_batch_keeps_previous_revision_and_allows_same_operation_to_retry() -> Result<()>
{
    let tmp = tempdir()?;
    let mut db = Database::open(tmp.path().join("db"))?;
    db.create_workspace(id(1))?;
    db.commit(
        id(1),
        id(3),
        0,
        &[page(2), Change::block(id(2), &block(5, "已确认"), 0)?],
    )?;
    let pages: i64 = db
        .connection()
        .pragma_query_value(None, "page_count", |r| r.get(0))?;
    db.connection()
        .pragma_update(None, "max_page_count", pages)?;
    let actions = [
        Change::Rename {
            document: id(2),
            title: "重试".into(),
        },
        Change::Splice {
            document: id(2),
            block: id(5),
            start: 0,
            removed: 0,
            inserted: "写盘".repeat(100000),
        },
    ];
    let err = db.commit(id(1), id(4), 1, &actions).unwrap_err();
    assert!(format!("{err:#}").contains("full"), "{err:#}");
    assert_eq!(db.revision(id(1))?, 1);
    assert_eq!(read_block_text(db.connection(), &id(5))?, "已确认");
    db.connection()
        .pragma_update(None, "max_page_count", pages + 4096)?;
    assert_eq!(db.commit(id(1), id(4), 1, &actions)?, 2);
    assert!(read_block_text(db.connection(), &id(5))?.ends_with("已确认"));
    Ok(())
}

#[test]
fn record_slide_and_canvas_updates_touch_only_addressed_objects() -> Result<()> {
    use wenlan_model::base::{Field, FieldKind, Record, Value};
    use wenlan_model::board::{Node, Shape};
    use wenlan_model::deck::{ObjectKind, Slide, SlideObject, TextRole};
    use wenlan_model::drawing::Rect;
    let tmp = tempdir()?;
    let mut db = Database::open(tmp.path().join("db"))?;
    db.create_workspace(id(1))?;
    let mut base = Base::new(FieldId::from_u128(70)?, ViewId::from_u128(71)?);
    base.fields.push(Field {
        id: FieldId::from_u128(72)?,
        name: "负责人".into(),
        kind: FieldKind::Person,
    });
    base.records.push(Record {
        id: RecordId::from_u128(73)?,
        values: vec![],
    });
    let rect = Rect {
        x: 0.,
        y: 0.,
        width: 64.,
        height: 32.,
    };
    let mut object = SlideObject {
        id: SlideObjectId::from_u128(80)?,
        kind: ObjectKind::Text(TextRole::Title),
        bounds: rect,
        rotation_degrees: 0.,
        fill: None,
        paragraphs: vec![],
    };
    let mut deck = Deck::default();
    deck.slides.push(Slide {
        id: SlideId::from_u128(81)?,
        master: None,
        background: None,
        objects: vec![object.clone()],
        notes: "原备注".into(),
        transition: Default::default(),
        effects: vec![],
    });
    let board = Board {
        nodes: vec![Node {
            id: NodeId::from_u128(90)?,
            shape: Shape::Process,
            label: "原节点".into(),
            bounds: rect,
            ports: vec![],
            lane: None,
            group: None,
            locked: false,
            fill: None,
        }],
        ..Board::default()
    };
    db.commit(
        id(1),
        id(10),
        0,
        &[
            page(2),
            Change::content(id(2), &PageContent::Database(base))?,
            page(3),
            Change::content(id(3), &PageContent::Presentation(deck))?,
            page(4),
            Change::content(id(4), &PageContent::Board(board))?,
        ],
    )?;
    object.paragraphs = vec![vec![TextRun {
        text: "新标题".into(),
        ..Default::default()
    }]];
    let field = Change::field_value(id(2), id(73), id(72), Some(&Value::Person("陈".into())))?;
    let slide = Change::slide_object(id(3), &object)?;
    let node = Change::PositionNode {
        document: id(4),
        node: id(90),
        x: 12.,
        y: 24.,
        label: "新节点".into(),
    };
    db.commit(id(1), id(11), 1, &[field, slide, node])?;
    let PageContent::Database(base) = read_page_content(db.connection(), &id(2))? else {
        panic!("wrong base type")
    };
    assert_eq!(base.records[0].values[0].value, Value::Person("陈".into()));
    let PageContent::Presentation(deck) = read_page_content(db.connection(), &id(3))? else {
        panic!("wrong deck type")
    };
    assert_eq!(deck.slides[0].objects[0], object);
    assert_eq!(deck.slides[0].notes, "原备注");
    let PageContent::Board(board) = read_page_content(db.connection(), &id(4))? else {
        panic!("wrong board type")
    };
    assert_eq!(board.nodes[0].bounds.x, 12.);
    assert_eq!(board.nodes[0].label, "新节点");
    let invalid = Change::field_value(id(2), id(73), id(72), Some(&Value::Number(42.0)))?;
    assert!(db.commit(id(1), id(12), 2, &[invalid]).is_err());
    assert_eq!(db.revision(id(1))?, 2);
    Ok(())
}
use wenlan_model::{
    base::Base,
    board::Board,
    deck::Deck,
    document::{Block, BlockContent, Document, TextRun},
    id::*,
    sheet::{CellInput, Sheet, Workbook},
    workspace::PageContent,
};
use wenlan_storage::database::{
    Change, Database, Id, ReclaimOutcome, read_block_text, read_page_content,
    replace_block_text_from,
};

#[test]
fn deferred_child_links_and_parent_cycles_roll_back_without_disturbing_reader_snapshots()
-> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("db");
    let mut db = Database::open(&path)?;
    db.create_workspace(id(1))?;
    let mut link = block(20, "");
    link.content = BlockContent::ChildPage(DocumentId::from_u128(4)?);
    db.commit(
        id(1),
        id(30),
        0,
        &[page(2), Change::block(id(2), &link, 0)?, page(4)],
    )?;
    let copy = Database::open(&path)?;
    let snapshot = copy.connection().unchecked_transaction()?;
    let was = read_page_content(&snapshot, &id(2))?;
    let mut a = block(21, "a");
    let mut b = block(22, "b");
    a.parent = Some(b.id);
    b.parent = Some(a.id);
    assert!(
        db.commit(
            id(1),
            id(31),
            1,
            &[Change::block(id(2), &a, 1)?, Change::block(id(2), &b, 2)?]
        )
        .is_err()
    );
    let mut bad = link.clone();
    bad.content = BlockContent::ChildPage(DocumentId::from_u128(999)?);
    assert!(
        db.commit(id(1), id(32), 1, &[Change::block(id(2), &bad, 0)?])
            .is_err()
    );
    db.create_workspace(id(90))?;
    db.commit(id(90), id(91), 0, &[page(92)])?;
    bad.content = BlockContent::ChildPage(DocumentId::from_u128(92)?);
    assert!(
        db.commit(id(1), id(32), 1, &[Change::block(id(2), &bad, 0)?])
            .is_err()
    );
    db.commit(
        id(1),
        id(33),
        1,
        &[Change::block(id(2), &block(20, "替换"), 0)?],
    )?;
    assert_eq!(read_page_content(&snapshot, &id(2))?, was);
    snapshot.commit()?;
    assert_ne!(read_page_content(copy.connection(), &id(2))?, was);
    Ok(())
}

#[test]
fn undo_detached_axis_recovers_original_cell_identity_and_input() -> Result<()> {
    let dir = tempdir()?;
    let mut db = Database::open(dir.path().join("db"))?;
    db.create_workspace(id(1))?;
    let mut sheet = Sheet::new(
        SheetId::from_u128(11)?,
        "库存",
        AxisRunId::from_u128(12)?,
        AxisRunId::from_u128(13)?,
    )?;
    let last = "XFD1048576".parse()?;
    sheet.set(last, Some(CellInput::Text("末格".into())))?;
    let ids = sheet.ids_at(last);
    db.commit(
        id(1),
        id(40),
        0,
        &[
            page(2),
            Change::content(id(2), &PageContent::Spreadsheet(Workbook::new(sheet)))?,
        ],
    )?;
    db.commit(
        id(1),
        id(41),
        1,
        &[Change::ReplaceAxisSegment {
            document: id(2),
            sheet: id(11),
            axis: 0,
            order: 0,
            new_run: id(14),
        }],
    )?;
    db.commit(
        id(1),
        id(42),
        2,
        &[Change::RestoreAxisSegment {
            document: id(2),
            sheet: id(11),
            axis: 0,
            order: 0,
            old_run: id(12),
            first: 0,
        }],
    )?;
    let PageContent::Spreadsheet(w) = read_page_content(db.connection(), &id(2))? else {
        panic!("wrong content kind")
    };
    assert_eq!(w.sheets[0].ids_at(last), ids);
    assert_eq!(w.sheets[0].get(last), Some(&CellInput::Text("末格".into())));
    Ok(())
}

#[test]
fn promoted_checkpoint_restores_verified_blob_and_presave_backup_to_new_profile() -> Result<()> {
    use sha2::{Digest, Sha256};
    let dir = tempdir()?;
    let profile = dir.path().join("source");
    fs::create_dir(&profile)?;
    let mut db = Database::open(profile.join("workspace.sqlite"))?;
    db.create_workspace(id(1))?;
    let content = b"immutable package snapshot";
    let sha: [u8; 32] = Sha256::digest(content).into();
    fs::create_dir(profile.join("blobs"))?;
    let relative = format!("blobs/{}.blob", hex::encode(sha));
    fs::write(profile.join(&relative), content)?;
    db.connection().execute(
        "INSERT INTO blobs VALUES(?,?)",
        params![sha, content.len() as i64],
    )?;
    db.connection().execute(
        "INSERT INTO files(file_id,path,path_key,recent) VALUES(?,?,?,0)",
        params![id(7), "budget.xlsm", "budget.xlsm"],
    )?;
    db.connection()
        .execute("INSERT INTO file_backups VALUES(?,?)", params![id(7), sha])?;
    let cp = db.checkpoint(id(1), &dir.path().join("copies"))?;
    let new = dir.path().join("restored");
    cp.restore_to(&new)?;
    assert_eq!(fs::read(new.join(&relative))?, content);
    assert_eq!(
        fs::read(
            new.join("file-backups")
                .join(format!("{}.bak", uuid::Uuid::from_bytes(id(7))))
        )?,
        content
    );
    fs::write(
        cp.path.parent().unwrap().join("assets").join(&relative),
        b"broken",
    )?;
    let invalid = dir.path().join("invalid");
    assert!(cp.restore_to(&invalid).is_err());
    assert!(!invalid.exists());
    Ok(())
}

fn id(n: u128) -> Id {
    n.to_be_bytes()
}
fn page(n: u128) -> Change {
    Change::CreateDocument {
        id: id(n),
        parent: None,
        title: format!("页面{n}"),
        order: n as i64,
        now: 1,
    }
}
fn block(n: u128, s: &str) -> Block {
    Block {
        id: BlockId::from_u128(n).unwrap(),
        parent: None,
        content: BlockContent::Source(s.into()),
    }
}

#[test]
fn partial_failure_and_duplicate_retries_preserve_one_confirmed_revision() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("db");
    let mut db = Database::open(&path)?;
    db.create_workspace(id(1))?;
    let batch = vec![page(2), Change::block(id(2), &block(3, "甲😀乙"), 0)?];
    db.commit(id(1), id(10), 0, &batch)?;
    let bad = vec![
        Change::Rename {
            document: id(2),
            title: "未确认".into(),
        },
        Change::Splice {
            document: id(2),
            block: id(3),
            start: 4,
            removed: 1,
            inserted: "x".into(),
        },
    ];
    assert!(db.commit(id(1), id(11), 1, &bad).is_err());
    assert_eq!(db.revision(id(1))?, 1);
    assert_eq!(read_block_text(db.connection(), &id(3))?, "甲😀乙");
    assert_eq!(
        db.connection()
            .query_row("SELECT title FROM documents", [], |r| r.get::<_, String>(0))?,
        "页面2"
    );
    drop(db);
    let mut db = Database::open(path)?;
    assert_eq!(db.commit(id(1), id(10), 0, &batch)?, 1);
    assert!(db.commit(id(1), id(10), 0, &[page(4)]).is_err());
    assert!(db.commit(id(1), id(12), 0, &[page(5)]).is_err());
    assert_eq!(
        db.connection()
            .query_row("SELECT count(*) FROM operations", [], |r| r
                .get::<_, i64>(0))?,
        1
    );
    Ok(())
}

#[test]
fn operating_system_kill_recovers_prior_wal_commit_only() -> Result<()> {
    const CHILD: &str = "WENLAN_STORAGE_TX_CHILD_DIR";
    if let Some(dir) = std::env::var_os(CHILD) {
        let path = std::path::PathBuf::from(dir);
        let mut db = Database::open(path.join("workspace.sqlite"))?;
        db.create_workspace(id(1))?;
        db.connection()
            .pragma_update(None, "wal_autocheckpoint", 0)?;
        db.commit(id(1), id(2), 0, &[page(3)])?;
        let tx = db
            .connection_mut()
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute("UPDATE documents SET title='未确认'", [])?;
        fs::write(path.join("in-flight"), "ready")?;
        // The parent terminates this process with the real SQLite connection open.
        loop {
            thread::park_timeout(Duration::from_secs(1));
        }
    }
    let dir = tempdir()?;
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "operating_system_kill_recovers_prior_wal_commit_only",
            "--nocapture",
        ])
        .env(CHILD, dir.path())
        .stdout(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dir.path().join("in-flight").exists()
        && Instant::now() < deadline
        && child.try_wait()?.is_none()
    {
        thread::sleep(Duration::from_millis(20));
    }
    let ready = dir.path().join("in-flight").exists();
    let _ = child.kill();
    let _ = child.wait()?;
    assert!(ready, "child never entered the second transaction");
    let mut db = Database::open(dir.path().join("workspace.sqlite"))?;
    assert_eq!(db.revision(id(1))?, 1);
    let title: String = db
        .connection()
        .query_row("SELECT title FROM documents", [], |r| r.get(0))?;
    assert_eq!(title, "页面3");
    db.commit(
        id(1),
        id(4),
        1,
        &[Change::Rename {
            document: id(3),
            title: "恢复后可编辑".into(),
        }],
    )?;
    Ok(())
}

#[test]
fn chunked_text_over_legacy_limit_keeps_one_character_edit_small() -> Result<()> {
    let tmp = tempdir()?;
    let mut db = Database::open(tmp.path().join("db"))?;
    db.create_workspace(id(1))?;
    db.commit(
        id(1),
        id(5),
        0,
        &[page(2), Change::block(id(2), &block(3, ""), 0)?],
    )?;
    let length = 25 * 1024 * 1024;
    let tx = db
        .connection_mut()
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    replace_block_text_from(&tx, &id(3), std::io::repeat(b'a').take(length))?;
    tx.commit()?;
    db.commit(
        id(1),
        id(6),
        1,
        &[Change::Splice {
            document: id(2),
            block: id(3),
            start: length - 1,
            removed: 1,
            inserted: "字".into(),
        }],
    )?;
    let log_bytes: i64 = db.connection().query_row(
        "SELECT sum(length(data)) FROM operation_parts WHERE op_id=?",
        [id(6)],
        |r| r.get(0),
    )?;
    assert!(log_bytes < 1024);
    let unique: i64 = db
        .connection()
        .query_row("SELECT count(*) FROM text_chunks", [], |r| r.get(0))?;
    assert_eq!(unique, 2);
    let text = read_block_text(db.connection(), &id(3))?;
    assert_eq!(text.len() as u64, length + 2);
    assert!(text.ends_with("a字"));
    Ok(())
}

#[test]
fn independently_framed_normalized_content_reopens_for_each_editor() -> Result<()> {
    let temp = tempdir()?;
    let dbpath = temp.path().join("db");
    let mut db = Database::open(&dbpath)?;
    db.create_workspace(id(1))?;
    let mut tab = Sheet::new(
        SheetId::from_u128(70)?,
        "甲",
        AxisRunId::from_u128(71)?,
        AxisRunId::from_u128(72)?,
    )?;
    tab.set("XFD1048576".parse()?, Some(CellInput::Number(42.0)))?;
    let docs = vec![
        PageContent::Document(Document {
            blocks: vec![Block {
                id: BlockId::from_u128(75)?,
                parent: None,
                content: BlockContent::Paragraph(vec![
                    TextRun {
                        text: "汉".into(),
                        bold: true,
                        ..TextRun::default()
                    },
                    TextRun {
                        text: "字".into(),
                        ..TextRun::default()
                    },
                ]),
            }],
        }),
        PageContent::Spreadsheet(Workbook::new(tab)),
        PageContent::Database(Base::new(FieldId::from_u128(80)?, ViewId::from_u128(81)?)),
        PageContent::Presentation(Deck::default()),
        PageContent::Board(Board::default()),
    ];
    let mut actions = vec![];
    for (i, d) in docs.iter().enumerate() {
        actions.push(page(i as u128 + 3));
        actions.push(Change::content(id(i as u128 + 3), d)?);
    }
    db.commit(id(1), id(2), 0, &actions)?;
    drop(db);
    let mut db = Database::open(dbpath)?;
    for (i, d) in docs.iter().enumerate() {
        assert_eq!(&read_page_content(db.connection(), &id(i as u128 + 3))?, d);
    }
    db.commit(
        id(1),
        id(90),
        1,
        &[Change::Splice {
            document: id(3),
            block: id(75),
            start: 3,
            removed: 3,
            inserted: "乙".into(),
        }],
    )?;
    let PageContent::Document(updated) = read_page_content(db.connection(), &id(3))? else {
        panic!("wrong content kind")
    };
    let BlockContent::Paragraph(runs) = &updated.blocks[0].content else {
        panic!("wrong block kind")
    };
    assert_eq!(runs[0].text, "汉乙");
    assert!(runs[0].bold);
    assert!(runs[1].text.is_empty());
    Ok(())
}

#[test]
fn malformed_parent_graph_rolls_back_and_future_foreign_databases_are_preserved() -> Result<()> {
    let tmp = tempdir()?;
    let mut db = Database::open(tmp.path().join("db"))?;
    db.create_workspace(id(1))?;
    let moves = [
        page(2),
        page(3),
        Change::Move {
            document: id(2),
            parent: Some(id(3)),
            order: 0,
        },
        Change::Move {
            document: id(3),
            parent: Some(id(2)),
            order: 1,
        },
    ];
    assert!(db.commit(id(1), id(7), 0, &moves).is_err());
    assert_eq!(db.revision(id(1))?, 0);
    let foreign = tmp.path().join("foreign");
    let conn = rusqlite::Connection::open(&foreign)?;
    conn.execute_batch(
        "CREATE TABLE foreign_rows(x);INSERT INTO foreign_rows VALUES(7);PRAGMA user_version=11;",
    )?;
    drop(conn);
    let before = fs::read(&foreign)?;
    assert!(Database::open(&foreign).is_err());
    assert_eq!(before, fs::read(&foreign)?);
    Ok(())
}

#[test]
fn snapshot_compaction_and_axis_reclamation_require_watermark_reference_check_and_integrity()
-> Result<()> {
    let tmp = tempdir()?;
    let mut db = Database::open(tmp.path().join("db"))?;
    db.create_workspace(id(1))?;
    let mut tab = Sheet::new(
        SheetId::from_u128(10)?,
        "预算",
        AxisRunId::from_u128(11)?,
        AxisRunId::from_u128(12)?,
    )?;
    tab.set("A1".parse()?, Some(CellInput::Number(9.0)))?;
    let content = PageContent::Spreadsheet(Workbook::new(tab));
    let make = vec![page(2), Change::content(id(2), &content)?];
    db.commit(id(1), id(90), 0, &make)?;
    let change = Change::ReplaceAxisSegment {
        document: id(2),
        sheet: id(10),
        axis: 0,
        order: 0,
        new_run: id(13),
    };
    db.commit(id(1), id(91), 1, &[change])?;
    assert_eq!(
        db.reclaim_axis(id(1), id(11), 0)?,
        ReclaimOutcome::OutsideRecoveryBoundary
    );
    let cp = db.checkpoint(id(1), &tmp.path().join("copies"))?;
    assert_eq!(
        db.reclaim_axis(id(1), id(11), 0)?,
        ReclaimOutcome::OutsideRecoveryBoundary
    );
    db.retire_undo_through(id(1), 2)?;
    db.pin_axis(id(99), "bookmark", id(11), 0, 1)?;
    assert_eq!(
        db.reclaim_axis(id(1), id(11), 0)?,
        ReclaimOutcome::RemainsReferenced
    );
    db.unpin_axis(id(99), "bookmark")?;
    assert_eq!(
        db.reclaim_axis(id(1), id(11), 0)?,
        ReclaimOutcome::Reclaimed
    );
    assert_eq!(
        db.connection()
            .query_row("SELECT count(*) FROM axis_undo_cells", [], |r| r
                .get::<_, i64>(0))?,
        0
    );
    assert!(db.compact(id(1))? > 0);
    assert_eq!(db.commit(id(1), id(90), 0, &make)?, 1);
    let target = tmp.path().join("restored");
    let mut restored = cp.restore_to(&target)?;
    assert_eq!(restored.revision(id(1))?, 2);
    restored.commit(
        id(1),
        id(93),
        2,
        &[Change::Rename {
            document: id(2),
            title: "恢复副本".into(),
        }],
    )?;
    assert_eq!(db.revision(id(1))?, 2);
    assert!(cp.restore_to(&target).is_err());
    let archive: i64 = restored.connection().query_row(
        "SELECT count(*) FROM axis_undo_cells WHERE run_id=?",
        params![id(11)],
        |r| r.get(0),
    )?;
    assert_eq!(archive, 1);
    fs::OpenOptions::new()
        .append(true)
        .open(&cp.path)?
        .write_all(b"tampered")?;
    assert!(db.compact(id(1)).is_err());
    assert!(cp.restore_to(&tmp.path().join("invalid")).is_err());
    Ok(())
}
