use super::*;
use crate::database::read_page_content;
use serde_json::json;
use tempfile::tempdir;
use wenlan_model::{document::BlockContent, workspace::PageContent};

#[test]
fn native_database_requires_explicit_activation_and_finished_interrupted_import_can_resume() {
    let tmp = tempdir().unwrap();
    let old = tmp.path().join("old");
    let home = tmp.path().join("home");
    write_json(&old, &business(1, vec![page("original", "note")]));
    fs::create_dir_all(&home).unwrap();
    let native = Database::open(home.join("workspace.sqlite")).unwrap();
    native
        .connection()
        .execute(
            "INSERT INTO workspaces(ws_id,head_rev) VALUES(?,9)",
            [[1u8; 16]],
        )
        .unwrap();
    drop(native);
    assert!(migrate(&old, &home).is_err());
    assert!(active_workspace(&home).unwrap().is_none());
    let result = migrate_and_activate(&old, &home).unwrap();
    assert_eq!(
        Database::open(home.join("workspace.sqlite"))
            .unwrap()
            .connection()
            .query_row("SELECT head_rev FROM workspaces", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        9
    );
    let edited = Connection::open(&result.database_path).unwrap();
    edited
        .execute("UPDATE documents SET title='用户已改动'", [])
        .unwrap();
    drop(edited);
    let mut next = page("original", "note");
    next["title"] = "新的外部版本".into();
    write_json(&old, &business(1, vec![next]));
    INTERRUPT_BEFORE_PUBLISH.with(|flag| flag.set(true));
    let stopped = migrate_and_activate(&old, &home).unwrap_err();
    assert!(stopped.to_string().contains("interrupted after verifying"));
    assert_eq!(
        active_workspace(&home).unwrap().unwrap(),
        result.database_path
    );
    assert!(migrate(&old, &home).is_err());
    let again = migrate_and_activate(&old, &home).unwrap();
    assert!(again.reused);
    assert_ne!(again.database_path, result.database_path);
    assert_eq!(
        active_workspace(&home).unwrap().unwrap(),
        again.database_path
    );
    let prior = Connection::open(result.database_path).unwrap();
    assert_eq!(
        prior
            .query_row("SELECT title FROM documents", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "用户已改动"
    );
}

#[test]
fn historical_opaque_file_token_is_retained_without_authorizing_overwrite() {
    let tmp = tempdir().unwrap();
    let old = tmp.path().join("old");
    let home = tmp.path().join("home");
    let mut doc = page("legacy", "note");
    doc["disk"] =
        json!({"id":"file-1","name":"采购.md","extension":"md","revision":"abc","dirty":true});
    write_json(&old, &business(3, vec![doc]));
    let report = migrate(&old, &home).unwrap();
    let db = Connection::open(report.database_path).unwrap();
    let (raw, digest): (String, Option<Vec<u8>>) = db
        .query_row(
            "SELECT disk_json,base_sha256 FROM legacy_unlocated_files",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(digest.is_none());
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap()["revision"],
        "abc"
    );
}

fn page(id: &str, kind: &str) -> Value {
    json!({"id":id,"kind":kind,"title":id,"parentId":null,"favorite":false,"createdAt":"2026-01-01","updatedAt":"2026-01-01","deletedAt":null,"markdown":"","content":{}})
}
fn business(schema: u32, pages: Vec<Value>) -> Value {
    json!({"schemaVersion":schema,"revision":3,"activeId":pages.first().and_then(|p|p["id"].as_str()),"collapsedIds":[],"pages":pages})
}
fn write_json(profile: &Path, doc: &Value) {
    fs::create_dir_all(profile).unwrap();
    fs::write(
        profile.join("workspace.json"),
        serde_json::to_vec_pretty(doc).unwrap(),
    )
    .unwrap();
}
fn find(db: &Connection, key: &str) -> [u8; 16] {
    db.query_row(
        "SELECT entity_id FROM legacy_id_map WHERE kind='page' AND legacy_key=?",
        [key],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn v0_imports_every_page_kind_and_projects_real_native_entities() {
    let tmp = tempdir().unwrap();
    let old = tmp.path().join("YanYe");
    let dest = tmp.path().join("WenLan");
    let mut pages = Vec::new();
    for ty in ["note", "desk", "journal", "book", "inbox", "collection"] {
        let mut p = page(ty, ty);
        p["markdown"] = format!("# {ty}\r\n\0第一项").into();
        pages.push(p);
    }
    let mut word = page("word", "word");
    word["content"] = json!({"doc":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"宋体正文","marks":[{"type":"bold"}]}]},
        {"type":"image","attrs":{"src":"data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==","alt":"标记"}}]},"unknown":{"retained":true}});
    pages.push(word);
    let mut sheet = page("sheet", "spreadsheet");
    sheet["content"] = json!({"active":"s","sheets":[{"id":"s","name":"一","cells":{"XFD1048576":"=C2*2","C2":"21"},
        "merges":[{"top":1,"bottom":1,"left":1,"right":2}],"conditions":[{"ref":"C2 D5:D7","rules":[]}],
        "notes":{"C2":{"text":"备注","author":"甲"}},"styles":{"C2":{"bold":true}},"chart":{"title":"季度预算"}}]});
    pages.push(sheet);
    let mut base = page("table", "database");
    base["content"] = json!({"fields":[{"id":"title","name":"项目","type":"text"},{"id":"rel","name":"关联","type":"relation"}],
        "records":[{"id":"r1","cells":{"title":"预算","rel":"r2"}},{"id":"r2","cells":{"title":"批准"}}],"view":"看板"});
    pages.push(base);
    let mut ppt = page("ppt", "presentation");
    ppt["content"] = json!({"slides":[{"id":"p","title":"评审","notes":"备注","textBoxes":[{"id":"t","text":"合计"}],
        "animations":[{"id":"fx","target":"t","effect":"motion","dx":0.47,"dy":0.06}]}],"masters":[{"id":"m","name":"母版"}]});
    pages.push(ppt);
    let mut canvas = page("canvas", "canvas");
    canvas["content"] = json!({"nodes":[{"id":"a","type":"process","w":80,"h":64},{"id":"b","type":"decision","w":40,"h":40}],
        "edges":[{"id":"e","from":"a","to":"b","label":"是"}],"strokes":[{"id":"ink","points":[[1,2],[4,8]]}]});
    pages.push(canvas);
    let mut txt = page("txt", "txt");
    txt["content"] =
        json!({"text":"甲\n乙\n","eol":"n","lineMap":"wn","encoding":"utf-16be","bom":true});
    pages.push(txt);
    let mut pdf = page("pdf", "pdf");
    pdf["content"] = json!({"pdfPages":[{"source":2,"rotation":90,"notes":[{"id":"note","text":"复核","x":4,"y":7}]}]});
    pages.push(pdf);
    let mut v = business(3, pages);
    v["collapsedIds"] = json!(["sheet"]);
    v["pages"][4]["deletedAt"] = "2026-01-02".into();
    v["pages"][5]["parentId"] = "note".into();
    write_json(&old, &v);
    let before = fs::read(old.join("workspace.json")).unwrap();
    let done = migrate(&old, &dest).unwrap();
    assert_eq!(done.pages, 13);
    let db = Connection::open(&done.database_path).unwrap();
    let PageContent::Spreadsheet(book) = read_page_content(&db, &find(&db, "sheet")).unwrap()
    else {
        panic!("spreadsheet projected as wrong kind")
    };
    assert_eq!(book.sheets[0].cells().len(), 2);
    let spans:usize=db.query_row("SELECT count(*) FROM sheet_ranges r JOIN axis_runs a ON a.run_id=r.first_row_run AND a.sheet_id=r.sheet_id AND a.axis=0 JOIN axis_runs b ON b.run_id=r.first_col_run AND b.sheet_id=r.sheet_id AND b.axis=1",[],|r|r.get(0)).unwrap();
    assert_eq!(spans, 5);
    assert_eq!(
        db.query_row(
            "SELECT search_text FROM sheet_objects WHERE kind='chart'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "季度预算"
    );
    let PageContent::Document(document) = read_page_content(&db, &find(&db, "word")).unwrap()
    else {
        panic!("Word content must be a document")
    };
    let image = document
        .blocks
        .iter()
        .find_map(|b| match &b.content {
            BlockContent::Image(image) => Some(image.asset),
            _ => None,
        })
        .unwrap();
    let asset_sha: [u8; 32] = db
        .query_row(
            "SELECT sha256 FROM migrated_assets WHERE asset_id=?",
            [image.to_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    let center = crate::files::FileCenter::open(&done.workspace_dir, &db).unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut center.read_blob(image, "image", asset_sha).unwrap(),
        &mut bytes,
    )
    .unwrap();
    assert!(bytes.starts_with(b"GIF89a"));
    let PageContent::Presentation(deck) = read_page_content(&db, &find(&db, "ppt")).unwrap() else {
        panic!("deck missing")
    };
    assert_eq!(deck.slides[0].notes, "备注");
    assert_eq!(deck.slides[0].effects.len(), 1);
    let PageContent::Database(b) = read_page_content(&db, &find(&db, "table")).unwrap() else {
        panic!("base missing")
    };
    assert_eq!(b.records.len(), 2);
    assert_eq!(b.views.len(), 3);
    let PageContent::Board(b) = read_page_content(&db, &find(&db, "canvas")).unwrap() else {
        panic!("board missing")
    };
    assert_eq!((b.nodes.len(), b.edges.len(), b.strokes.len()), (2, 1, 1));
    let stored: String = db
        .query_row(
            "SELECT resolved_json FROM legacy_pages WHERE doc_id=?",
            [find(&db, "word")],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&stored).unwrap()["content"]["unknown"]["retained"],
        true
    );
    assert_eq!(
        db.query_row("SELECT search_text FROM pdf_annotations", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "复核"
    );
    assert_eq!(
        db.query_row("SELECT line_map FROM text_file_formats", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "wn"
    );
    db.execute(
        "UPDATE documents SET title='新版编辑' WHERE doc_id=?",
        [find(&db, "word")],
    )
    .unwrap();
    drop(db);
    let again = migrate(&old, &dest).unwrap();
    assert!(again.reused);
    assert_eq!(fs::read(old.join("workspace.json")).unwrap(), before);
    assert_eq!(
        active_workspace(&dest).unwrap().unwrap(),
        done.database_path
    );
}
const OLD_DDL:&str="PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
CREATE TABLE workspace(id INTEGER PRIMARY KEY,meta TEXT,ordering TEXT,legacy_sha256 TEXT);
CREATE TABLE pages(id TEXT PRIMARY KEY,body TEXT,edits INTEGER);
CREATE TABLE fields(doc TEXT REFERENCES pages(id),name TEXT,value TEXT,PRIMARY KEY(doc,name));
CREATE TABLE text_edits(doc TEXT REFERENCES pages(id),revision INTEGER,splice TEXT,PRIMARY KEY(doc,revision));
CREATE TABLE commits(revision INTEGER PRIMARY KEY,operation_id TEXT,digest TEXT);";
fn setup_sqlite(dir: &Path, ver: u32) -> Connection {
    fs::create_dir_all(dir).unwrap();
    let conn = Connection::open(dir.join("workspace.sqlite")).unwrap();
    conn.execute_batch(OLD_DDL).unwrap();
    if ver == 2 {
        conn.execute_batch("CREATE TABLE txt_edits(doc TEXT REFERENCES pages(id),revision INTEGER,patch TEXT,PRIMARY KEY(doc,revision));").unwrap();
    }
    conn.pragma_update(None, "user_version", ver).unwrap();
    let mut p = page("p", if ver == 1 { "note" } else { "txt" });
    p["content"] = json!({"text":"甲\n乙","eol":"w","encoding":"utf-8","lineMap":"w","old":"删"});
    let mut v = business(if ver == 1 { 1 } else { 2 }, vec![p.clone()]);
    v.as_object_mut().unwrap().remove("pages");
    conn.execute(
        "INSERT INTO workspace VALUES(1,?,?,'original-json')",
        params![v.to_string(), r#"["p"]"#],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO pages VALUES('p',?,1)",
        [json!("甲\0😀乙").to_string()],
    )
    .unwrap();
    for (key, val) in p.as_object().unwrap() {
        if key != "id" && key != "markdown" {
            conn.execute(
                "INSERT INTO fields VALUES('p',?,?)",
                params![key, val.to_string()],
            )
            .unwrap();
        }
    }
    conn.execute(
        "INSERT INTO text_edits VALUES('p',3,?)",
        [r#"{"start":3,"removed":1,"inserted":"\ude01"}"#],
    )
    .unwrap();
    if ver == 2 {
        conn.execute("INSERT INTO txt_edits VALUES('p',3,?)",[r#"{"set":{"bom":true},"unset":["old"],"text":{"start":1,"removed":0,"inserted":"\n"},"lineMap":{"start":0,"removed":0,"inserted":"r"}}"#]).unwrap();
    }
    conn.execute(
        "INSERT INTO commits VALUES(3,'op-three','preserved-legacy-digest')",
        [],
    )
    .unwrap();
    conn
}
#[test]
fn online_backup_reads_live_wal_v1_v2_replays_raw_utf16_and_txt_diffs() {
    for ver in [1, 2] {
        let tmp = tempdir().unwrap();
        let source = tmp.path().join("old");
        let dest = tmp.path().join("new");
        let live = setup_sqlite(&source, ver);
        let original = source_files(&source);
        let report = migrate(&source, &dest).unwrap();
        assert_eq!(source_files(&source), original);
        assert!(source.join("workspace.sqlite-wal").is_file());
        assert_eq!(
            live.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
                .unwrap(),
            ver
        );
        let db = Connection::open(&report.database_path).unwrap();
        let raw: String = db
            .query_row("SELECT resolved_json FROM legacy_pages", [], |r| r.get(0))
            .unwrap();
        let doc: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(doc["markdown"], "甲\0😁乙");
        if ver == 2 {
            assert_eq!(doc["content"]["text"], "甲\n\n乙");
            assert_eq!(doc["content"]["lineMap"], "rw");
            assert_eq!(doc["content"]["bom"], true);
            assert!(doc["content"].get("old").is_none());
            let PageContent::Document(txt) = read_page_content(&db, &find(&db, "p")).unwrap()
            else {
                panic!("txt missing")
            };
            assert_eq!(
                txt.blocks[0].content,
                BlockContent::Source("甲\n\n乙".into())
            );
        }
        assert_eq!(
            db.query_row("SELECT operation_id FROM legacy_commits", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "op-three"
        );
        assert!(migrate(&source, &dest).unwrap().reused);
    }
}
fn source_files(src: &Path) -> BTreeMap<PathBuf, Option<[u8; 32]>> {
    fs::read_dir(src)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let hash = (path.is_file() && path.file_name().unwrap() != "workspace.sqlite-shm")
                .then(|| Sha256::digest(fs::read(&path).unwrap()).into());
            (path.strip_prefix(src).unwrap().to_owned(), hash)
        })
        .collect()
}

#[test]
fn quiescent_and_detached_wal_stay_untouched_and_checkpoint_recovers_originals() {
    let tmp = tempdir().unwrap();
    let live = tmp.path().join("live");
    let conn = setup_sqlite(&live, 2);
    let detached = tmp.path().join("detached");
    fs::create_dir(&detached).unwrap();
    // Model the on-disk state left by a stopped writer with WAL frames but no shared-memory index.
    for name in ["workspace.sqlite", "workspace.sqlite-wal"] {
        fs::copy(live.join(name), detached.join(name)).unwrap();
    }
    drop(conn);
    assert!(
        !live.join("workspace.sqlite-wal").exists() && !live.join("workspace.sqlite-shm").exists()
    );
    for (i, profile) in [live, detached].into_iter().enumerate() {
        let orphan = b"orphaned original file";
        fs::create_dir(profile.join("file-backups")).unwrap();
        fs::write(
            profile.join("file-backups").join("old-unindexed.bak"),
            orphan,
        )
        .unwrap();
        let before = source_files(&profile);
        let report = migrate(&profile, &tmp.path().join(format!("home-{i}"))).unwrap();
        assert_eq!(source_files(&profile), before);
        let captured =
            fs::read(report.workspace_dir.join("yanye-source/workspace.sqlite")).unwrap();
        let mut db = Database::open(&report.database_path).unwrap();
        let ws = db
            .connection()
            .query_row("SELECT ws_id FROM workspaces", [], |r| r.get(0))
            .unwrap();
        let snapshot = db
            .checkpoint(ws, &tmp.path().join(format!("checkpoint-{i}")))
            .unwrap();
        let restored_path = tmp.path().join(format!("restored-{i}"));
        let restored = snapshot.restore_to(&restored_path).unwrap();
        assert!(!restored_path.join("yanye-source").exists());
        let exported = tmp.path().join(format!("source-archive-{i}"));
        assert_eq!(
            restore_source_archive(
                restored.connection(),
                &restored_path,
                &report.source_sha256,
                &exported
            )
            .unwrap(),
            2
        );
        assert_eq!(
            fs::read(exported.join("file-backups/old-unindexed.bak")).unwrap(),
            orphan
        );
        assert_eq!(
            fs::read(exported.join("workspace.sqlite")).unwrap(),
            captured
        );
        let archive = Connection::open(exported.join("workspace.sqlite")).unwrap();
        assert_eq!(
            archive
                .query_row("SELECT count(*) FROM txt_edits", [], |r| r.get::<_, u64>(0))
                .unwrap(),
            1
        );
        assert!(
            restore_source_archive(
                restored.connection(),
                &restored_path,
                &report.source_sha256,
                &exported
            )
            .is_err()
        );
    }
}

#[test]
fn hot_rollback_journal_is_recovered_only_on_the_private_copy() {
    let tmp = tempdir().unwrap();
    let writer = tmp.path().join("writer");
    let live = setup_sqlite(&writer, 2);
    live.execute_batch(
        "PRAGMA journal_mode=DELETE; PRAGMA cache_size=2; PRAGMA cache_spill=ON;
        BEGIN IMMEDIATE; DELETE FROM text_edits; DELETE FROM txt_edits;
        CREATE TABLE scratch(data BLOB);
        INSERT INTO scratch VALUES(zeroblob(1024*1024));",
    )
    .unwrap();
    let old = tmp.path().join("old");
    fs::create_dir(&old).unwrap();
    for name in ["workspace.sqlite", "workspace.sqlite-journal"] {
        fs::copy(writer.join(name), old.join(name)).unwrap();
    }
    let journal = fs::read(old.join("workspace.sqlite-journal")).unwrap();
    assert_eq!(
        &journal[..8],
        &[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]
    );
    drop(live);
    let before = source_files(&old);
    let report = migrate(&old, &tmp.path().join("new")).unwrap();
    assert_eq!(source_files(&old), before);
    let repaired =
        Connection::open(report.workspace_dir.join("yanye-source/workspace.sqlite")).unwrap();
    assert_eq!(
        repaired
            .query_row("SELECT count(*) FROM txt_edits", [], |r| r.get::<_, u64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        repaired
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name='scratch'",
                [],
                |r| r.get::<_, u64>(0)
            )
            .unwrap(),
        0
    );
}
#[test]
fn bad_tree_or_unknown_db_never_replaces_last_good_pointer_and_can_retry() {
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("old");
    let dest = tmp.path().join("home");
    let mut v = business(1, vec![page("root", "note")]);
    write_json(&source, &v);
    let good = migrate(&source, &dest).unwrap();
    v["pages"][0]["parentId"] = "root".into();
    write_json(&source, &v);
    assert!(migrate_and_activate(&source, &dest).is_err());
    assert_eq!(
        active_workspace(&dest).unwrap().unwrap(),
        good.database_path
    );
    v["pages"][0]["parentId"] = Value::Null;
    v["pages"][0]["title"] = "改正".into();
    write_json(&source, &v);
    assert!(migrate(&source, &dest).is_err());
    let corrected = migrate_and_activate(&source, &dest).unwrap();
    assert_ne!(good.database_path, corrected.database_path);
    let conn = Connection::open(source.join("workspace.sqlite")).unwrap();
    conn.execute("CREATE TABLE unknown(x INTEGER)", []).unwrap();
    assert!(migrate_and_activate(&source, &dest).is_err());
    conn.pragma_update(None, "user_version", 9).unwrap();
    assert!(migrate_and_activate(&source, &dest).is_err());
    assert_eq!(
        active_workspace(&dest).unwrap().unwrap(),
        corrected.database_path
    );
}
#[test]
fn file_bindings_original_backups_and_missing_or_available_macro_bases_survive() {
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("old");
    let dest = tmp.path().join("new");
    let root = tmp.path().join("external");
    fs::create_dir_all(&root).unwrap();
    let key = "ca1cb69a-b2e5-4341-90f9-919afa565300";
    let sha = hex::encode(Sha256::digest(b"macro package"));
    let mut p = page("xlsm", "spreadsheet");
    p["disk"] = json!({"id":key,"name":"预算.xlsm","extension":"xlsm","revision":sha,"dirty":true,"closeAcknowledged":true});
    p["content"] = json!({"active":"detail","sheets":[{"id":"detail","name":"明细","cells":{"A1":"'旧值","B1":"3"}}],
            "preserved":{"base":{"id":key,"revision":sha},"edits":{"明细":{"A1":"未写回","B1":""}}}});
    write_json(&source, &business(3, vec![p]));
    let library = json!({"version":1,"root":root,"files":[{"id":key,"path":root.join("预算.xlsm"),"modifiedAt":"2026-01-01"}]});
    fs::write(source.join("file-library.json"), library.to_string()).unwrap();
    fs::create_dir(source.join("file-backups")).unwrap();
    fs::write(
        source.join("file-backups").join(format!("{key}.bak")),
        b"backup",
    )
    .unwrap();
    let missing = migrate(&source, &dest).unwrap();
    let db = Connection::open(missing.database_path).unwrap();
    assert_eq!(
        db.query_row("SELECT available FROM legacy_package_status", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(db);
    fs::create_dir(source.join("workbook-sources")).unwrap();
    fs::write(
        source
            .join("workbook-sources")
            .join(format!("{key}-{sha}.base")),
        b"macro package",
    )
    .unwrap();
    assert!(migrate(&source, &dest).is_err());
    let ready = migrate_and_activate(&source, &dest).unwrap();
    let db = Connection::open(&ready.database_path).unwrap();
    let PageContent::Spreadsheet(book) = read_page_content(&db, &find(&db, "xlsm")).unwrap() else {
        panic!("XLSM content must be a workbook")
    };
    assert_eq!(
        book.sheets[0].get("A1".parse().unwrap()),
        Some(&wenlan_model::sheet::CellInput::Text("未写回".into()))
    );
    assert!(book.sheets[0].get("B1".parse().unwrap()).is_none());
    assert_eq!(
        db.query_row("SELECT dirty,close_acknowledged FROM bindings", [], |r| Ok(
            (r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)
        ))
        .unwrap(),
        (true, true)
    );
    assert_eq!(
        db.query_row("SELECT available FROM legacy_package_status", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        fs::read(
            ready
                .workspace_dir
                .join("file-backups")
                .join(format!("{key}.bak"))
        )
        .unwrap(),
        b"backup"
    );
    assert!(!root.join("预算.xlsm").exists());
}
