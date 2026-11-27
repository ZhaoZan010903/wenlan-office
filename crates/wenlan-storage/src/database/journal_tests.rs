use super::*;
use sha2::Digest;
use tempfile::tempdir;
use wenlan_model::document::{Block, BlockContent};

fn id(n: u128) -> Id {
    n.to_be_bytes()
}
fn fresh(path: &Path) -> Result<Database> {
    let mut db = Database::open(path)?;
    db.create_workspace(id(1))?;
    db.commit(
        id(1),
        id(10),
        0,
        &[Change::CreateDocument {
            id: id(2),
            parent: None,
            title: "test".into(),
            order: 0,
            now: 0,
        }],
    )?;
    Ok(db)
}
fn put(text: String) -> Result<Change> {
    Change::block(
        id(2),
        &Block {
            id: BlockId::from_u128(3)?,
            parent: None,
            content: BlockContent::Source(text),
        },
        0,
    )
}

#[test]
fn compact_frames_stream_across_parts_and_hash_the_actual_log_bytes() -> Result<()> {
    let tmp = tempdir()?;
    let mut db = fresh(&tmp.path().join("workspace.sqlite"))?;
    let changes = [put("汉字".repeat(24_576))?];
    let Change::PutBlock { frame, .. } = &changes[0] else {
        unreachable!()
    };
    db.commit(id(1), id(11), 1, &changes)?;
    let (size, n): (usize, i64) = db.conn.query_row(
        "SELECT sum(length(data)),count(*) FROM operation_parts WHERE op_id=?",
        [id(11)],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert!(n > 1);
    let mut stmt = db
        .conn
        .prepare("SELECT data FROM operation_parts WHERE op_id=? ORDER BY ordinal")?;
    let mut bytes = Vec::new();
    for part in stmt.query_map([id(11)], |r| r.get::<_, Vec<u8>>(0))? {
        bytes.extend(part?);
    }
    drop(stmt);
    let legacy = serde_json::to_vec(&changes)?;
    assert_eq!(size, bytes.len());
    let encoded = 4 * frame.len().div_ceil(3);
    assert!(
        (encoded..encoded + 256).contains(&size),
        "raw={}, new={}, legacy={}",
        frame.len(),
        size,
        legacy.len()
    );
    assert!(size * 2 < legacy.len());
    eprintln!(
        "journal fixture: raw_frame={} v1_json={} stored_v2={} parts={n}",
        frame.len(),
        legacy.len(),
        size
    );
    let (ver, hash): (i64, [u8; 32]) = db.conn.query_row(
        "SELECT payload_version,payload_sha256 FROM operations WHERE op_id=?",
        [id(11)],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let expected: [u8; 32] = Sha256::new()
        .chain_update(id(1))
        .chain_update(1i64.to_be_bytes())
        .chain_update(&bytes)
        .finalize()
        .into();
    assert_eq!((ver, hash), (2, expected));
    let reread: Vec<Change> = serde_json::from_slice(&bytes)?;
    assert_eq!(serde_json::to_vec(&reread)?, legacy);
    assert_eq!(db.commit(id(1), id(11), 1, &reread)?, 2);
    Ok(())
}

#[test]
fn original_v1_frame_and_receipt_retry_even_after_compaction() -> Result<()> {
    // Pinned v1 payload and its original SHA-256, independent of the current encoder.
    const LOG:&[u8]=br#"[{"PutBlock":{"document":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,2],"block":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,3],"parent":null,"order":0,"frame":[87,76,77,70,1,0,201,0,12,0,0,0,0,0,0,0,9,3,0,0,0,0,0,0,0,111,108,100,26,160,57,194]}}]"#;
    let hash = hex::decode("a8c1c7b045604fa18762de05f02f1ef1750f0bdd2abf959a3910d635983145ec")?;
    let tmp = tempdir()?;
    let path = tmp.path().join("workspace.sqlite");
    let mut db = fresh(&path)?;
    let from_history: Vec<Change> = serde_json::from_slice(LOG)?;
    db.commit(id(1), id(11), 1, &from_history)?;
    assert_eq!(read_block_text(&db.conn, &id(3))?, "old");
    let tx = db
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "UPDATE operations SET payload_version=1,payload_sha256=? WHERE op_id=?",
        params![hash, id(11)],
    )?;
    tx.execute(
        "UPDATE operation_parts SET data=? WHERE op_id=? AND ordinal=0",
        params![LOG, id(11)],
    )?;
    tx.commit()?;
    drop(db);
    let mut db = Database::open(path)?;
    let changes = [put("old".into())?];
    assert_eq!(serde_json::to_vec(&changes)?, LOG);
    assert_eq!(db.commit(id(1), id(11), 1, &changes)?, 2);
    assert!(
        db.commit(id(1), id(11), 1, &[put("changed".into())?])
            .is_err()
    );
    db.conn
        .execute("DELETE FROM operation_parts WHERE op_id=?", [id(11)])?;
    assert_eq!(db.commit(id(1), id(11), 1, &changes)?, 2);
    Ok(())
}

#[test]
fn optional_frame_distinguishes_absent_empty_and_invalid_encodings() -> Result<()> {
    for frame in [None, Some(vec![]), Some(vec![0, 127, 128, 255])] {
        let changes = [Change::SetFieldValue {
            document: id(1),
            record: id(2),
            field: id(3),
            frame: frame.clone(),
        }];
        let mut compact = Vec::new();
        frames::write_journal(&mut compact, &changes)?;
        for input in [compact, serde_json::to_vec(&changes)?] {
            let parsed: Vec<Change> = serde_json::from_slice(&input)?;
            let Change::SetFieldValue {
                frame: restored, ..
            } = &parsed[0]
            else {
                unreachable!()
            };
            assert_eq!(restored, &frame);
        }
    }
    assert!(serde_json::from_str::<Change>(r#"{"PutLink":{"frame":"invalid*base64"}}"#).is_err());
    assert!(serde_json::from_str::<Change>(r#"{"PutLink":{"frame":[256]}}"#).is_err());
    Ok(())
}
