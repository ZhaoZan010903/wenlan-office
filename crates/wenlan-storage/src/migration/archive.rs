use super::{model::IdMap, snapshot};
use crate::files::{DirectoryGuard, FileCenter, move_exclusive, valid_name};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};
use wenlan_model::id::AssetId;

const ROLE: &str = "migration-source";

pub(super) fn install(
    src: &Path,
    profile: &Path,
    db: &Connection,
    digest: &str,
    ids: &mut IdMap,
) -> Result<()> {
    let files = FileCenter::open(profile, db)?;
    let mut paths = snapshot::members(src)?;
    if src.join("workspace.sqlite").is_file() {
        paths.push("workspace.sqlite".into());
    }
    let mut entries = BTreeMap::new();
    for path in paths {
        let key = path
            .to_str()
            .context("invalid archive path")?
            .replace('\\', "/");
        let owner = AssetId::from_u128(ids.get("archive-file", digest, &key))?;
        let sha = files.put_blob(owner, ROLE, fs::File::open(src.join(&path))?)?;
        db.execute(
            "INSERT INTO legacy_archive_files VALUES(?,?,?,?,?)",
            params![digest, key, owner.to_bytes(), ROLE, sha],
        )?;
        entries.insert(path, sha);
    }
    ensure!(
        snapshot::digest_members(&entries)? == digest,
        "source archive capture disagrees with manifest"
    );
    Ok(())
}

fn member(key: &str) -> Result<PathBuf> {
    match key {
        "workspace.sqlite" | "workspace.json" | "file-library.json" => Ok(PathBuf::from(key)),
        _ => {
            let (folder, name) = key.split_once('/').context("invalid source archive path")?;
            valid_name(name)?;
            ensure!(
                (folder == "file-backups" && name.ends_with(".bak"))
                    || (folder == "workbook-sources" && name.ends_with(".base")),
                "invalid source archive member"
            );
            Ok(Path::new(folder).join(name))
        }
    }
}

/// Reconstruct the verified YanYe source snapshot from a live or restored WenLan database and its blob store.
/// Pass the directory containing this WenLan database as `profile`. The destination must be a new directory.
/// SQLite pages include committed WAL transactions as of capture. Transient SQLite journals are never exported.
pub fn restore_source_archive(
    db: &Connection,
    profile: &Path,
    source_sha256: &str,
    destination: &Path,
) -> Result<usize> {
    ensure!(snapshot::valid_sha(source_sha256), "invalid source digest");
    let absolute = std::path::absolute(destination)?;
    let parent = absolute.parent().context("invalid archive destination")?;
    let _pin = DirectoryGuard::acquire(parent)?;
    valid_name(
        absolute
            .file_name()
            .and_then(|s| s.to_str())
            .context("invalid archive destination")?,
    )?;
    ensure!(
        !absolute.try_exists()?,
        "archive destination already exists"
    );
    let stage = tempfile::Builder::new()
        .prefix(".wenlan-source-")
        .tempdir_in(parent)?;
    let transaction = db.unchecked_transaction()?;
    let files = FileCenter::open(profile, &transaction)?;
    ensure!(
        transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM migration_runs WHERE source_sha256=?)",
            [source_sha256],
            |r| r.get::<_, bool>(0)
        )?,
        "unknown migration source"
    );
    let mut entries = BTreeMap::new();
    {
        let mut q = transaction.prepare(
            "SELECT relative_path,asset_id,sha256 FROM legacy_archive_files WHERE source_sha256=?",
        )?;
        let mut rows = q.query([source_sha256])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let path = member(&key)?;
            let sha: [u8; 32] = row.get(2)?;
            let mut input = files.read_blob(AssetId::from_bytes(row.get(1)?)?, ROLE, sha)?;
            let output = stage.path().join(&path);
            fs::create_dir_all(output.parent().context("invalid archive member")?)?;
            let mut dest = fs::File::create_new(&output)?;
            io::copy(&mut input, &mut dest)?;
            dest.sync_all()?;
            entries.insert(path, sha);
        }
    }
    ensure!(
        snapshot::digest_members(&entries)? == source_sha256,
        "restored source manifest disagrees with capture"
    );
    transaction.commit()?;
    move_exclusive(stage.path(), &absolute)?;
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    Ok(entries.len())
}
