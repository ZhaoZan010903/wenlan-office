use anyhow::Result;
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use uuid::Uuid;
use wenlan_model::{
    document::{Block, BlockContent},
    id::BlockId,
};
use wenlan_storage::{
    database::{Change, Database},
    search::{self, IndexWorker},
};

#[test]
fn sparse_last_cell_returns_stable_coordinates_before_and_after_indexing() -> Result<()> {
    use wenlan_model::{
        id::{AxisRunId, SheetId},
        sheet::{CellInput, Sheet, Workbook},
        workspace::PageContent,
    };
    let tmp = tempfile::tempdir()?;
    let mut db = Database::open(tmp.path().join("grid.sqlite"))?;
    let ws = Uuid::new_v4();
    db.create_workspace(*ws.as_bytes())?;
    let sheet = SheetId::from_bytes([3; 16])?;
    let row = AxisRunId::from_bytes([4; 16])?;
    let col = AxisRunId::from_bytes([5; 16])?;
    let mut model = Sheet::new(sheet, "清单", row, col)?;
    model.set(
        "XFD1048576".parse()?,
        Some(CellInput::Text("末格检索".into())),
    )?;
    let doc = [8; 16];
    db.commit(
        *ws.as_bytes(),
        [6; 16],
        0,
        &[
            Change::CreateDocument {
                id: doc,
                parent: None,
                title: "表".into(),
                order: 0,
                now: 0,
            },
            Change::content(doc, &PageContent::Spreadsheet(Workbook::new(model)))?,
        ],
    )?;
    for indexed in [false, true] {
        if indexed {
            search::index_pending(db.connection_mut(), 16)?;
        }
        let hits = search::search(db.connection_mut(), ws, "末格检索", 5)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, "cells");
        let key = &hits[0].entity;
        assert_eq!(key[..16], sheet.to_bytes());
        assert_eq!(key[16..32], row.to_bytes());
        assert_eq!(key[32..36], 1_048_575u32.to_be_bytes());
        assert_eq!(key[36..52], col.to_bytes());
        assert_eq!(key[52..], 16_383u32.to_be_bytes());
    }
    db.commit(
        *ws.as_bytes(),
        [7; 16],
        1,
        &[Change::SetCell {
            document: doc,
            sheet: sheet.to_bytes(),
            row_run: row.to_bytes(),
            row_off: 1_048_575,
            col_run: col.to_bytes(),
            col_off: 16_383,
            frame: None,
        }],
    )?;
    assert!(search::search(db.connection_mut(), ws, "末格检索", 5)?.is_empty());
    Ok(())
}

#[test]
fn trigram_and_short_postings_verify_original_text_across_two_types_of_boundary() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut db = Database::open(tmp.path().join("search.db"))?;
    let workspace = Uuid::now_v7();
    let ws = *workspace.as_bytes();
    db.create_workspace(ws)?;
    let doc = [2; 16];
    let id = [3; 16];
    db.commit(
        ws,
        [4; 16],
        0,
        &[Change::CreateDocument {
            id: doc,
            parent: None,
            title: "测试".into(),
            order: 0,
            now: 0,
        }],
    )?;
    // Put a physical piece split just before the index's 2048-scalar boundary.
    let first = format!("{}文", "a".repeat(2046));
    let second = "澜企业办公 ＦｏＯİ \0引\"号";
    let tx = db
        .connection_mut()
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute("INSERT INTO entities VALUES(?,?,'block')", params![id, doc])?;
    tx.execute(
        "INSERT INTO blocks(block_id,doc_id,kind) VALUES(?,?,'source')",
        params![id, doc],
    )?;
    for (i, s) in [first.as_str(), second].into_iter().enumerate() {
        let hash: [u8; 32] = Sha256::digest(s).into();
        tx.execute(
            "INSERT INTO text_chunks VALUES(?,?,?,?,0)",
            params![hash, s.as_bytes(), s.len(), s.chars().count()],
        )?;
        tx.execute(
            "INSERT INTO text_pieces VALUES(?,?,?,0,?)",
            params![id, i as i64, hash, s.len()],
        )?;
    }
    tx.commit()?;
    let raw = format!("{first}{second}");
    for indexed in [false, true] {
        if indexed {
            assert_eq!(search::index_pending(db.connection_mut(), 30)?, 2);
            let (engine,n):(bool,u32)=db.connection().query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5'),(SELECT count(*) FROM search_fts WHERE search_fts MATCH '澜企业')",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
            assert!(engine && n > 0);
        }
        for (q, s) in [
            ("澜", "澜"),
            ("文澜", "文澜"),
            ("文澜企业办公", "文澜企业办公"),
            ("foo", "ＦｏＯ"),
            ("i\u{307}", "İ"),
            ("\0引\"号", "\0引\"号"),
            ("引\"号", "引\"号"),
        ] {
            let hits = search::search(db.connection_mut(), workspace, q, 20)?;
            assert_eq!(hits.len(), 1, "{q:?}, indexed={indexed}");
            let hit = &hits[0];
            assert_eq!(hit.entity, id);
            assert_eq!(&raw[hit.start_byte as usize..hit.end_byte as usize], s);
            assert!(hit.is_current(db.connection(), workspace)?);
        }
        assert!(search::search(db.connection_mut(), workspace, "文澜企业不存在", 20)?.is_empty());
    }
    Ok(())
}

#[test]
fn pending_edits_recycling_ancestors_revision_and_background_worker() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("workspace.sqlite");
    let mut db = Database::open(&path)?;
    let workspace = Uuid::new_v4();
    let ws = *workspace.as_bytes();
    let parent = [6; 16];
    let doc = [7; 16];
    let block = [8; 16];
    db.create_workspace(ws)?;
    let page = |id, parent| Change::CreateDocument {
        id,
        parent,
        title: "页面".into(),
        order: 0,
        now: 0,
    };
    let b = Block {
        id: BlockId::from_bytes(block)?,
        parent: None,
        content: BlockContent::Source("旧文稿".into()),
    };
    db.commit(
        ws,
        [1; 16],
        0,
        &[
            page(parent, None),
            page(doc, Some(parent)),
            Change::block(doc, &b, 0)?,
        ],
    )?;
    let worker = IndexWorker::start(&path)?;
    let start = Instant::now();
    while db
        .connection()
        .query_row("SELECT count(*) FROM index_queue", [], |r| {
            r.get::<_, u64>(0)
        })?
        != 0
    {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "worker failed to drain index queue"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    worker.shutdown()?;
    let old = search::search(db.connection_mut(), workspace, "旧文稿", 5)?
        .pop()
        .unwrap();
    db.commit(
        ws,
        [2; 16],
        1,
        &[Change::Splice {
            document: doc,
            block,
            start: 0,
            removed: 9,
            inserted: "新文稿".into(),
        }],
    )?;
    assert!(!old.is_current(db.connection(), workspace)?);
    assert!(search::search(db.connection_mut(), workspace, "旧文稿", 5)?.is_empty());
    let new = search::search(db.connection_mut(), workspace, "新文稿", 5)?
        .pop()
        .unwrap();
    db.commit(
        ws,
        [3; 16],
        2,
        &[Change::Recycle {
            document: parent,
            deleted_at: Some(100),
        }],
    )?;
    assert!(!new.is_current(db.connection(), workspace)?);
    assert!(search::search(db.connection_mut(), workspace, "稿", 5)?.is_empty());
    db.commit(
        ws,
        [4; 16],
        3,
        &[Change::Recycle {
            document: parent,
            deleted_at: None,
        }],
    )?;
    search::index_pending(db.connection_mut(), 10)?;
    assert_eq!(
        search::search(db.connection_mut(), workspace, "新文稿", 5)?.len(),
        1
    );
    assert!(search::search(db.connection_mut(), Uuid::new_v4(), "新文稿", 5)?.is_empty());
    Ok(())
}

#[test]
fn oversized_blocks_stream_short_terms_across_pieces_and_return_to_postings_after_shrinking()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut db = Database::open(tmp.path().join("large.sqlite"))?;
    let ws = Uuid::new_v4();
    let document = [1; 16];
    let block = [2; 16];
    db.create_workspace(*ws.as_bytes())?;
    // Assemble separate physical pieces with full-width case folding and a multi-byte cross-piece pair.
    let prefix = "材料".repeat(12_000);
    let first = format!("{prefix}Ｆ");
    let second = "文İ末";
    let text = format!("{first}{second}");
    db.commit(
        *ws.as_bytes(),
        [5; 16],
        0,
        &[Change::CreateDocument {
            id: document,
            parent: None,
            title: "记录".into(),
            order: 0,
            now: 1,
        }],
    )?;
    let tx = db
        .connection_mut()
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO entities VALUES(?,?,'block')",
        params![block, document],
    )?;
    tx.execute(
        "INSERT INTO blocks(block_id,doc_id,kind) VALUES(?,?,'source')",
        params![block, document],
    )?;
    for (i, s) in [first.as_str(), second].into_iter().enumerate() {
        let hash: [u8; 32] = Sha256::digest(s).into();
        tx.execute(
            "INSERT INTO text_chunks VALUES(?,?,?,?,0)",
            params![hash, s.as_bytes(), s.len(), s.chars().count()],
        )?;
        tx.execute(
            "INSERT INTO text_pieces VALUES(?,?,?,0,?)",
            params![block, i as i64, hash, s.len()],
        )?;
    }
    tx.commit()?;
    for indexed in [false, true] {
        if indexed {
            search::index_pending(db.connection_mut(), 32)?;
        }
        for (q, original) in [("f文", "Ｆ文"), ("末", "末"), ("i\u{307}", "İ")] {
            let hits = search::search(db.connection_mut(), ws, q, 4)?;
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].entity, block);
            assert_eq!(
                &text[hits[0].start_byte as usize..hits[0].end_byte as usize],
                original
            );
        }
    }
    let counts = |db: &Database| -> rusqlite::Result<(u32, u32)> {
        db.connection().query_row(
            "SELECT (SELECT count(*) FROM search_short_scan WHERE block_id=?1),
           (SELECT count(*) FROM search_short WHERE kind='blocks' AND entity_id=?1)",
            [block],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    };
    assert_eq!(counts(&db)?, (1, 0));
    db.commit(
        *ws.as_bytes(),
        [6; 16],
        1,
        &[Change::Splice {
            document,
            block,
            start: 0,
            removed: first.len() as u64,
            inserted: String::new(),
        }],
    )?;
    search::index_pending(db.connection_mut(), 32)?;
    let (marked, postings) = counts(&db)?;
    assert_eq!(marked, 0);
    assert!(postings > 0);
    assert!(search::search(db.connection_mut(), ws, "f文", 3)?.is_empty());
    Ok(())
}

#[test]
fn opening_a_v1_database_replaces_only_oversized_short_postings_and_keeps_pending_searchable()
-> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("prior.sqlite");
    let mut db = Database::open(&path)?;
    let ws = Uuid::new_v4();
    db.create_workspace(*ws.as_bytes())?;
    let doc = [10; 16];
    let long = [11; 16];
    let short = [12; 16];
    let mut ops = vec![Change::CreateDocument {
        id: doc,
        parent: None,
        title: "索引".into(),
        order: 0,
        now: 0,
    }];
    for (id, s) in [
        (long, format!("{}锚点", "a".repeat(65536))),
        (short, "小段".into()),
    ] {
        ops.push(Change::block(
            doc,
            &Block {
                id: BlockId::from_bytes(id)?,
                parent: None,
                content: BlockContent::Source(s),
            },
            0,
        )?);
    }
    db.commit(*ws.as_bytes(), [1; 16], 0, &ops)?;
    search::index_pending(db.connection_mut(), 32)?;
    db.commit(
        *ws.as_bytes(),
        [2; 16],
        1,
        &[Change::Splice {
            document: doc,
            block: short,
            start: 0,
            removed: 0,
            inserted: "新".into(),
        }],
    )?;
    // Reproduce the complete v1 index state for this alphabet, including its queue and FTS fragments.
    let tx = db
        .connection_mut()
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch("DROP TRIGGER legacy_range_pins; DROP VIEW legacy_axis_ranges;
        DROP TABLE axis_redo; DROP TABLE axis_heads; DROP TABLE axis_history; DROP TABLE projection_coverage;
        DROP INDEX pins_by_interval; DROP TABLE search_short_scan; PRAGMA user_version=1")?;
    for term in ["a", "aa", "a锚", "锚", "锚点", "点"] {
        tx.execute(
            "INSERT INTO search_short VALUES(?,'blocks',?,?)",
            params![term, long, doc],
        )?;
    }
    tx.commit()?;
    drop(db);
    let mut db = Database::open(&path)?;
    assert_eq!(
        db.connection()
            .query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?,
        3
    );
    let counts: (u32, u32, u32) = db.connection().query_row(
        "SELECT
      (SELECT count(*) FROM search_short_scan WHERE block_id=?1),
      (SELECT count(*) FROM search_short WHERE kind='blocks' AND entity_id=?1),
      (SELECT count(*) FROM search_short WHERE kind='blocks' AND entity_id=?2)",
        params![long, short],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    assert_eq!((counts.0, counts.1), (1, 0));
    assert!(counts.2 > 0);
    for indexed in [false, true] {
        if indexed {
            search::index_pending(db.connection_mut(), 32)?;
        }
        for (q, id, offset) in [
            ("锚点", long, 65536),
            ("aa锚点", long, 65534),
            ("新小", short, 0),
        ] {
            let hits = search::search(db.connection_mut(), ws, q, 2)?;
            assert_eq!(hits.len(), 1);
            assert_eq!((&hits[0].entity[..], hits[0].start_byte), (&id[..], offset));
        }
    }
    Ok(())
}
