use anyhow::{Context, Result, bail, ensure};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

fn safe_component(path: &Path) -> Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        !meta.file_type().is_symlink(),
        "linked migration path: {}",
        path.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "reparse point in migration path: {}",
            path.display()
        );
    }
    Ok(meta)
}
pub(super) fn ordinary(path: &Path) -> Result<()> {
    for p in path.ancestors() {
        if !p.as_os_str().is_empty() {
            safe_component(p)?;
        }
    }
    ensure!(fs::metadata(path)?.is_file(), "expected a regular file");
    Ok(())
}

pub(super) fn separate(source: &Path, dest: &Path) -> Result<()> {
    ensure!(source.is_dir(), "missing legacy profile");
    let abs = std::path::absolute(dest)?;
    ensure!(
        !abs.components().any(|c| matches!(c, Component::ParentDir)),
        "ambiguous destination"
    );
    let src = fs::canonicalize(source)?;
    for base in [std::path::absolute(source)?, abs.clone()] {
        for p in base.ancestors() {
            if p.try_exists()? {
                safe_component(p)?;
            }
        }
    }
    let existing = abs
        .ancestors()
        .find(|p| p.exists())
        .context("missing destination ancestor")?;
    let dest = fs::canonicalize(existing)?.join(abs.strip_prefix(existing)?);
    #[cfg(windows)]
    let (src, dest) = (
        PathBuf::from(src.to_string_lossy().to_lowercase()),
        PathBuf::from(dest.to_string_lossy().to_lowercase()),
    );
    ensure!(
        !dest.starts_with(&src) && !src.starts_with(&dest),
        "source and destination profiles overlap"
    );
    Ok(())
}

fn backup(src: &Connection, output: &Path) -> Result<()> {
    let mut dst = Connection::open(output)?;
    dst.busy_timeout(crate::database::BUSY_TIMEOUT)?;
    let start = Instant::now();
    {
        let backup = Backup::new(src, &mut dst)?;
        loop {
            match backup.step(128)? {
                StepResult::Done => break,
                StepResult::More => (),
                StepResult::Busy | StepResult::Locked => {
                    ensure!(
                        start.elapsed() < Duration::from_secs(30),
                        "legacy database remained locked"
                    );
                    std::thread::sleep(Duration::from_millis(15));
                }
                _ => bail!("unrecognized SQLite backup state"),
            }
        }
    }
    dst.execute_batch("PRAGMA journal_mode=DELETE")?;
    drop(dst);
    fs::OpenOptions::new()
        .write(true)
        .open(output)?
        .sync_all()?;
    Ok(())
}
pub(super) fn members(source: &Path) -> Result<Vec<PathBuf>> {
    let mut keys = vec![];
    for key in ["workspace.json", "file-library.json"] {
        if source.join(key).try_exists()? {
            keys.push(PathBuf::from(key));
        }
    }
    for (dir, ext) in [("file-backups", "bak"), ("workbook-sources", "base")] {
        let folder = source.join(dir);
        if !folder.try_exists()? {
            continue;
        }
        ensure!(
            safe_component(&folder)?.is_dir(),
            "invalid sidecar directory"
        );
        for f in fs::read_dir(folder)? {
            let f = f?;
            let name = PathBuf::from(f.file_name());
            if name.extension().and_then(|e| e.to_str()) != Some(ext) {
                continue;
            }
            let stem = name
                .file_stem()
                .and_then(|s| s.to_str())
                .context("invalid sidecar name")?;
            if ext == "base" {
                let (id, h) = stem
                    .rsplit_once('-')
                    .context("invalid OOXML base filename")?;
                ensure!(
                    Uuid::parse_str(id).is_ok() && valid_sha(h),
                    "invalid OOXML base filename"
                );
            }
            ensure!(
                safe_component(&f.path())?.is_file(),
                "sidecar is not a regular file"
            );
            keys.push(Path::new(dir).join(name));
        }
    }
    keys.sort();
    Ok(keys)
}
pub(super) fn valid_sha(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn hash_file(path: &Path, copy: Option<&Path>) -> Result<[u8; 32]> {
    ordinary(path)?;
    let mut input = File::open(path)?;
    let mut output = copy
        .map(|p| {
            fs::create_dir_all(p.parent().context("invalid snapshot path")?)?;
            Ok::<_, anyhow::Error>(File::create(p)?)
        })
        .transpose()?;
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        if let Some(o) = &mut output {
            o.write_all(&buf[..n])?;
        }
    }
    if let Some(o) = output {
        o.sync_all()?;
    }
    Ok(hash.finalize().into())
}
pub(super) fn capture(source: &Path, target: &Path) -> Result<String> {
    for attempt in 0..3 {
        let scratch = tempfile::Builder::new()
            .prefix(".capture-")
            .tempdir_in(target.parent().context("invalid snapshot destination")?)?;
        match capture_once(source, scratch.path()) {
            Ok(sha) => {
                fs::rename(scratch.path(), target)?;
                return Ok(sha);
            }
            Err(error) if attempt < 2 && error.downcast_ref::<SourceChanged>().is_some() => {
                continue;
            }
            Err(error) => return Err(error),
        }
    }
    bail!("source kept changing during capture")
}
#[derive(Debug)]
struct SourceChanged;
impl std::fmt::Display for SourceChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("legacy profile changed during capture")
    }
}
impl std::error::Error for SourceChanged {}

fn database_files(root: &Path, copy_to: Option<&Path>) -> Result<BTreeMap<PathBuf, [u8; 32]>> {
    let mut hashes = BTreeMap::new();
    for name in [
        "workspace.sqlite",
        "workspace.sqlite-wal",
        "workspace.sqlite-journal",
    ] {
        let path = root.join(name);
        if !path.try_exists()? {
            continue;
        }
        let dest = copy_to.map(|dir| dir.join(name));
        let digest = hash_file(&path, dest.as_deref()).map_err(|e| {
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                anyhow::Error::from(SourceChanged)
            } else {
                e
            }
        })?;
        hashes.insert(name.into(), digest);
    }
    Ok(hashes)
}
fn capture_once(source: &Path, target: &Path) -> Result<String> {
    let path = source.join("workspace.sqlite");
    let mut items = BTreeMap::new();
    let exists = path.try_exists()?;
    let wal = source.join("workspace.sqlite-wal");
    let shm = source.join("workspace.sqlite-shm");
    let journal = source.join("workspace.sqlite-journal");
    // Opening a quiescent WAL database can create shared-memory files, even with a read-only SQLite connection.
    // Only attach directly when the live WAL and WAL-index are already present. Replay a hot rollback journal privately.
    let live_wal = exists && wal.try_exists()? && shm.try_exists()? && !journal.try_exists()?;
    let mut private_capture = None;
    let conn = if live_wal {
        for entry in [&path, &wal, &shm] {
            ordinary(entry)?;
        }
        Some(Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?)
    } else if exists {
        let scratch = tempfile::tempdir_in(target.parent().context("missing snapshot parent")?)?;
        let hashes = database_files(source, Some(scratch.path()))?;
        if !hashes.contains_key(Path::new("workspace.sqlite"))
            || hashes != database_files(source, None)?
        {
            return Err(SourceChanged.into());
        }
        let copy = Connection::open_with_flags(
            scratch.path().join("workspace.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        copy.busy_timeout(crate::database::BUSY_TIMEOUT)?;
        private_capture = Some((scratch, hashes));
        Some(copy)
    } else {
        None
    };
    let data_version =
        |db: &Connection| db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0));
    let before = conn.as_ref().map(data_version).transpose()?;
    if let Some(db) = &conn {
        let copy = target.join("workspace.sqlite");
        backup(db, &copy)?;
        items.insert(PathBuf::from("workspace.sqlite"), hash_file(&copy, None)?);
    }
    let names = members(source)?;
    for key in &names {
        items.insert(
            key.clone(),
            hash_file(&source.join(key), Some(&target.join(key)))?,
        );
    }
    if names != members(source)? {
        return Err(SourceChanged.into());
    }
    for key in &names {
        if items[key] != hash_file(&source.join(key), None)? {
            return Err(SourceChanged.into());
        }
    }
    if conn.is_some() != path.try_exists()?
        || before != conn.as_ref().map(data_version).transpose()?
    {
        return Err(SourceChanged.into());
    }
    if let Some((_, captured)) = &private_capture {
        if database_files(source, None)? != *captured {
            return Err(SourceChanged.into());
        }
    }
    drop(conn);
    drop(private_capture);
    digest_members(&items)
}
pub(super) fn digest_members(items: &BTreeMap<PathBuf, [u8; 32]>) -> Result<String> {
    let mut digest = Sha256::new();
    for (p, h) in items {
        let key = p
            .to_str()
            .context("invalid sidecar filename")?
            .replace('\\', "/");
        digest.update((key.len() as u64).to_le_bytes());
        digest.update(key.as_bytes());
        digest.update(h);
    }
    Ok(hex::encode(digest.finalize()))
}
