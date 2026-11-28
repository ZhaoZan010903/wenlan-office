//! Import an immutable snapshot of a YanYe profile into a new WenLan workspace directory.
//! The source is read-only. FileCenter uses the published database's parent directory as its profile.
mod archive;
mod graphics;
mod model;
mod replay;
mod resources;
mod sheet_extras;
mod snapshot;
#[cfg(test)]
mod tests;
pub use archive::restore_source_archive;

use crate::database::{Database, put_page_content, read_page_content};
use anyhow::{Context, Result, bail, ensure};
use model::{IdMap, required};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{BufReader, Write},
    path::{Path, PathBuf},
};
use tempfile::{Builder, NamedTempFile};
use wenlan_model::Validate;

#[derive(Clone, Debug)]
pub struct MigrationReport {
    pub workspace_dir: PathBuf,
    pub database_path: PathBuf,
    pub source_sha256: String,
    pub pages: usize,
    pub reused: bool,
}

const ADAPTER_VERSION: i64 = 1;
const POINTER: &str = "active-workspace";
#[cfg(test)]
thread_local! { static INTERRUPT_BEFORE_PUBLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// Return the active database path. A missing pointer denotes a new WenLan profile.
pub fn active_workspace(profile: &Path) -> Result<Option<PathBuf>> {
    let path = profile.join(POINTER);
    match fs::symlink_metadata(&path) {
        Ok(m) => {
            snapshot::ordinary(&path)?;
            ensure!(m.len() <= 128, "active workspace pointer is too large");
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let raw = fs::read_to_string(&path)?;
    let directory = raw.trim_end_matches(['\r', '\n']);
    let digest = directory
        .strip_prefix("workspace-")
        .context("invalid active workspace pointer")?;
    ensure!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "invalid active workspace directory"
    );
    let db = profile.join(directory).join("workspace.sqlite");
    snapshot::ordinary(&db)?;
    Ok(Some(dunce::canonicalize(db)?))
}

fn publish(profile: &Path, name: &str) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(profile)?;
    writeln!(tmp, "{name}")?;
    tmp.as_file().sync_all()?;
    tmp.persist(profile.join(POINTER))?;
    #[cfg(unix)]
    File::open(profile)?.sync_all()?;
    Ok(())
}

/// Snapshot, project, verify, and publish. Replaying an identical source keeps the edits already made in WenLan.
/// Input and output profile trees must be distinct. The original application is never invoked.
pub fn migrate(source_profile: &Path, wenlan_profile: &Path) -> Result<MigrationReport> {
    migrate_profile(source_profile, wenlan_profile, false)
}

/// Explicitly activate the new import even when another native or migrated workspace is active.
/// The former database and its content-addressed files remain at their original location.
/// Existing sessions keep their opened generation. The new pointer selects the generation for subsequent opens.
pub fn migrate_and_activate(
    source_profile: &Path,
    wenlan_profile: &Path,
) -> Result<MigrationReport> {
    migrate_profile(source_profile, wenlan_profile, true)
}

fn migrate_profile(
    source_profile: &Path,
    wenlan_profile: &Path,
    switch_workspace: bool,
) -> Result<MigrationReport> {
    snapshot::separate(source_profile, wenlan_profile)?;
    fs::create_dir_all(wenlan_profile)?;
    let source = dunce::canonicalize(source_profile)?;
    let home = dunce::canonicalize(wenlan_profile)?;
    if home.join(".migration.lock").try_exists()? {
        snapshot::ordinary(&home.join(".migration.lock"))?;
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join(".migration.lock"))?;
    lock.try_lock()
        .context("another profile import is in progress")?;
    let stage = Builder::new().prefix(".wenlan-import-").tempdir_in(&home)?;
    let src = stage.path().join("yanye-source");
    let digest = snapshot::capture(&source, &src)?;
    let name = format!("workspace-{digest}");
    let directory = home.join(&name);
    let database_path = directory.join("workspace.sqlite");
    let active = active_workspace(&home)?;
    if !switch_workspace {
        let occupied = match &active {
            Some(previous) => previous != &database_path,
            None => home.join("workspace.sqlite").try_exists()?,
        };
        ensure!(
            !occupied,
            "profile already has an active workspace; explicitly select the import to switch"
        );
    }
    if directory.try_exists()? {
        snapshot::ordinary(&database_path)?;
        let db = Connection::open_with_flags(
            &database_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let pages = db.query_row("SELECT count(*) FROM legacy_pages", [], |r| {
            r.get::<_, i64>(0)
        })?;
        let marker = fs::read_to_string(directory.join("migration.complete"))?;
        ensure!(
            marker == format!("{ADAPTER_VERSION} {digest}\n"),
            "unverified existing migration"
        );
        ensure!(
            db.query_row(
                "SELECT count(*) FROM migration_runs WHERE source_sha256=? AND adapter_version=?",
                params![digest, ADAPTER_VERSION],
                |r| r.get::<_, i64>(0)
            )? == 1,
            "migration provenance mismatch"
        );
        verify(&db)?;
        drop(db);
        publish(&home, &name)?;
        return Ok(MigrationReport {
            workspace_dir: directory,
            database_path,
            source_sha256: digest,
            pages: pages.try_into()?,
            reused: true,
        });
    }
    let sqlite = src.join("workspace.sqlite");
    let json = src.join("workspace.json");
    let legacy = replay::load(
        sqlite.try_exists()?.then_some(sqlite.as_path()),
        json.try_exists()?.then_some(json.as_path()),
    )?;
    let mut db = Database::open(stage.path().join("workspace.sqlite"))?;
    let count = legacy.pages.len();
    install(&legacy, &src, stage.path(), &digest, &source, &mut db)?;
    verify(db.connection())?;
    db.connection()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
    drop(db);
    let mut mark = File::create(stage.path().join("migration.complete"))?;
    writeln!(mark, "{ADAPTER_VERSION} {digest}")?;
    mark.sync_all()?;
    drop(mark);
    #[cfg(unix)]
    File::open(stage.path())?.sync_all()?;
    crate::files::move_exclusive(stage.path(), &directory)?;
    #[cfg(test)]
    if INTERRUPT_BEFORE_PUBLISH.with(|flag| flag.replace(false)) {
        bail!("interrupted after verifying and installing the new directory");
    }
    publish(&home, &name)?;
    Ok(MigrationReport {
        workspace_dir: directory,
        database_path,
        source_sha256: digest,
        pages: count,
        reused: false,
    })
}

fn verify(db: &Connection) -> Result<()> {
    ensure!(
        db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? == "ok",
        "destination integrity check failed"
    );
    ensure!(
        db.prepare("PRAGMA foreign_key_check")?
            .query([])?
            .next()?
            .is_none(),
        "destination foreign key mismatch"
    );
    Ok(())
}

fn timestamp(raw: &str) -> Result<i64> {
    if let Ok(date) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Ok(date.timestamp_millis());
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return Ok(date
            .and_time(chrono::NaiveTime::MIN)
            .and_utc()
            .timestamp_millis());
    }
    // Older schemas allowed arbitrary strings here. The exact value remains in legacy_pages.
    Ok(0)
}

fn check_tree(data: &replay::Legacy) -> Result<()> {
    let mut parents = BTreeMap::new();
    for p in &data.pages {
        let id = required(p, "id")?;
        ensure!(
            !id.is_empty()
                && id.len() <= 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "invalid legacy page ID"
        );
        ensure!(
            matches!(p.get("parentId"), Some(Value::Null | Value::String(_)))
                && matches!(p.get("deletedAt"), Some(Value::Null | Value::String(_))),
            "invalid legacy tree attributes"
        );
        ensure!(
            parents.insert(id, p["parentId"].as_str()).is_none(),
            "duplicate legacy page ID"
        );
    }
    let mut done = BTreeSet::new();
    for &k in parents.keys() {
        let mut chain = BTreeSet::new();
        let mut at = Some(k);
        while let Some(id) = at {
            if done.contains(id) {
                break;
            }
            ensure!(chain.insert(id), "cycle in legacy page tree");
            at = *parents.get(id).context("unknown legacy parent")?;
        }
        done.extend(chain);
    }
    ensure!(
        matches!(
            data.metadata.get("activeId"),
            Some(Value::Null | Value::String(_))
        ),
        "invalid active page"
    );
    let deleted: BTreeSet<_> = data
        .pages
        .iter()
        .filter(|p| !p["deletedAt"].is_null())
        .filter_map(|p| p["id"].as_str())
        .collect();
    let mut active = data.metadata["activeId"].as_str();
    while let Some(id) = active {
        ensure!(!deleted.contains(id), "active page is deleted");
        active = *parents.get(id).context("missing active page")?;
    }
    let mut seen = BTreeSet::new();
    for v in data.metadata["collapsedIds"]
        .as_array()
        .context("legacy collapsedIds missing")?
    {
        let id = v.as_str().context("invalid collapsed ID")?;
        ensure!(
            parents.contains_key(id) && seen.insert(id),
            "invalid collapsed page"
        );
    }
    Ok(())
}

fn install(
    data: &replay::Legacy,
    src: &Path,
    stage: &Path,
    digest: &str,
    source: &Path,
    db: &mut Database,
) -> Result<()> {
    use wenlan_model::workspace::PageContent;
    let schema = data.metadata["schemaVersion"]
        .as_u64()
        .context("invalid legacy business schema")?;
    ensure!(
        (1..=3).contains(&schema),
        "unsupported legacy business schema {schema}"
    );
    let rev = data.metadata["revision"]
        .as_i64()
        .filter(|n| *n >= 0)
        .context("invalid legacy revision")?;
    check_tree(data)?;
    let mut ids = IdMap::new(source.to_string_lossy().into_owned());
    let ws = ids.get("workspace", "", "workspace").to_be_bytes();
    for p in &data.pages {
        ids.get("page", "", required(p, "id")?);
    }
    let file = src.join("file-library.json");
    let library: Option<Value> = if file.try_exists()? {
        Some(serde_json::from_reader(BufReader::new(File::open(file)?))?)
    } else {
        None
    };
    let tx = db
        .connection_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO workspaces(ws_id,head_rev,active_doc_id) VALUES(?,?,?)",
        params![
            ws,
            rev,
            data.metadata["activeId"]
                .as_str()
                .map(|id| ids.get("page", "", id).to_be_bytes())
        ],
    )?;
    tx.execute(
        "INSERT INTO migration_runs VALUES(?,?,?,?,?,?,?,?)",
        params![
            digest,
            ADAPTER_VERSION,
            data.db_version,
            schema,
            rev,
            ws,
            data.metadata.to_string(),
            library.as_ref().map(Value::to_string)
        ],
    )?;
    for (order, p) in data.pages.iter().enumerate() {
        let id = ids.get("page", "", required(p, "id")?).to_be_bytes();
        let scope = hex::encode(id);
        let old = required(p, "kind")?;
        let markdown = required(p, "markdown")?;
        ensure!(
            markdown.encode_utf16().count() <= 2_000_000,
            "invalid legacy markdown length"
        );
        ensure!(
            required(p, "title")?.encode_utf16().count() <= 120,
            "invalid legacy title"
        );
        match old {
            "word" => ensure!(
                schema >= 3 && p["content"].is_object(),
                "invalid legacy Word page"
            ),
            "spreadsheet" | "database" | "presentation" | "canvas" | "pdf" | "txt" => ensure!(
                schema >= 2 && p["content"].is_object(),
                "invalid Office page"
            ),
            "note" | "desk" | "journal" | "book" | "inbox" | "collection" => (),
            _ => bail!("unknown legacy type"),
        }
        ensure!(
            p["disk"].is_null() || schema == 3,
            "unexpected file binding on older business schema"
        );
        let content = model::content(p, &scope, &mut ids)
            .with_context(|| format!("legacy page {} ({old})", required(p, "id").unwrap_or("?")))?;
        content.validate()?;
        let kind = match &content {
            PageContent::Document(_) => "document",
            PageContent::Spreadsheet(_) => "spreadsheet",
            PageContent::Database(_) => "database",
            PageContent::Board(_) => "board",
            PageContent::Presentation(_) => "presentation",
        };
        tx.execute("INSERT INTO documents(doc_id,ws_id,parent_id,kind,order_key,title,favorite,created_at,updated_at,deleted_at,doc_rev) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            params![id,ws,p["parentId"].as_str().map(|k|ids.get("page","",k).to_be_bytes()),kind,i64::try_from(order)?,required(p,"title")?,
                p["favorite"].as_bool().context("invalid favorite")?,timestamp(required(p,"createdAt")?)?,timestamp(required(p,"updatedAt")?)?,
                p["deletedAt"].as_str().map(timestamp).transpose()?,rev])?;
        put_page_content(&tx, &id, &content, rev)?;
        ensure!(
            read_page_content(&tx, &id)? == content,
            "native content readback disagrees with migrated projection"
        );
        let raw = p.to_string();
        tx.execute(
            "INSERT INTO legacy_pages VALUES(?,?,?,?)",
            params![id, old, raw, Sha256::digest(raw.as_bytes()).as_slice()],
        )?;
        resources::format_draft(&tx, p, id, &scope, &mut ids)?;
    }
    for id in data.metadata["collapsedIds"]
        .as_array()
        .context("invalid collapsedIds array")?
    {
        tx.execute(
            "INSERT INTO tree_state VALUES(?,?)",
            params![
                ws,
                ids.get(
                    "page",
                    "",
                    id.as_str().context("invalid collapsed page identifier")?
                )
                .to_be_bytes()
            ],
        )?;
    }
    for (r, op, hash) in &data.commits {
        ensure!(*r <= rev && *r >= 0, "legacy commit outside head");
        tx.execute(
            "INSERT INTO legacy_commits VALUES(?,?,?,?)",
            params![digest, r, op, hash],
        )?;
    }
    tx.commit()?;
    let tx = db
        .connection_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    // This connection belongs to the private staging generation. Install its
    // resource references, source archive and ID mapping as one unit.
    resources::import(src, stage, &tx, data, library.as_ref(), &mut ids)?;
    archive::install(src, stage, &tx, digest, &mut ids)?;
    for ((kind, scope, key), id) in ids.entries {
        tx.execute(
            "INSERT INTO legacy_id_map VALUES(?,?,?,?,?)",
            params![digest, kind, scope, key, id.to_be_bytes()],
        )?;
    }
    tx.commit()?;
    let total: i64 =
        db.connection()
            .query_row("SELECT count(*) FROM documents WHERE ws_id=?", [ws], |r| {
                r.get(0)
            })?;
    ensure!(
        usize::try_from(total)? == data.pages.len(),
        "migrated page count mismatch"
    );
    Ok(())
}
