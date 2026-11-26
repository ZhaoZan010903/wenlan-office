use super::*;
use tempfile::NamedTempFile;

fn for_each_asset(
    conn: &Connection,
    mut visit: impl FnMut(&Path, Option<&Path>, Sha256Digest) -> Result<()>,
) -> Result<()> {
    let mut blobs = conn.prepare("SELECT sha256 FROM blobs ORDER BY sha256")?;
    for sha in blobs.query_map([], |r| r.get::<_, Sha256Digest>(0))? {
        let sha = sha?;
        let name = PathBuf::from("blobs").join(format!("{}.blob", hex::encode(sha)));
        visit(&name, None, sha)?;
    }
    let mut backups = conn.prepare("SELECT file_id,sha256 FROM file_backups ORDER BY file_id")?;
    for row in backups.query_map([], |r| {
        Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Sha256Digest>(1)?))
    })? {
        let (id, sha) = row?;
        let name = PathBuf::from("file-backups").join(format!("{}.bak", uuid(blob_id(id)?)));
        let stable = PathBuf::from("blobs").join(format!("{}.blob", hex::encode(sha)));
        visit(&name, Some(&stable), sha)?;
    }
    Ok(())
}
fn verified_copy(source: &Path, target: &Path, sha: Sha256Digest) -> Result<()> {
    let dir = target.parent().context("asset without directory")?;
    fs::create_dir_all(dir)?;
    let _pin = DirectoryGuard::acquire(dir)?;
    let mut temp = NamedTempFile::new_in(dir)?;
    ensure!(
        stream_hash(read_file(source, true)?, temp.as_file_mut())?.0 == sha,
        "snapshot source checksum mismatch: {}",
        source.display()
    );
    temp.as_file().sync_all()?;
    temp.persist(target)?;
    Ok(())
}
fn pending_sources(conn: &Connection) -> Result<Vec<(Uuid, PathBuf, Sha256Digest)>> {
    let mut q =
        conn.prepare("SELECT intent_id,path,after_sha FROM write_intents ORDER BY intent_id")?;
    let mut rows = Vec::new();
    for row in q.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?))
    })? {
        let (id, path, sha) = row?;
        rows.push((Uuid::parse_str(&id)?, PathBuf::from(path), sha));
    }
    Ok(rows)
}
pub fn snapshot_assets(
    snapshot: &Connection,
    profile: &Path,
    snapshot_asset_dir: &Path,
) -> Result<()> {
    for_each_asset(snapshot, |path, immutable, sha| {
        verified_copy(
            &profile.join(immutable.unwrap_or(path)),
            &snapshot_asset_dir.join(path),
            sha,
        )
    })?;
    for (id, path, sha) in pending_sources(snapshot)? {
        let part = path.with_file_name(format!(".wenlan-{id}.part"));
        let dst = snapshot_asset_dir
            .join("pending")
            .join(format!("{id}.part"));
        if part.try_exists()? {
            verified_copy(&part, &dst, sha)?;
        } else {
            verified_copy(&path, &dst, sha)?;
        }
        let displaced = path.with_file_name(format!(".wenlan-{id}.displaced"));
        if displaced.try_exists()? {
            let actual = revision(&mut read_file(&displaced, true)?)?.0;
            verified_copy(
                &displaced,
                &dst.with_extension(format!("{}.displaced", hex::encode(actual))),
                actual,
            )?;
        }
    }
    verify_snapshot_assets(snapshot, snapshot_asset_dir)
}
pub fn verify_snapshot_assets(snapshot: &Connection, snapshot_asset_dir: &Path) -> Result<()> {
    let check = |path: &Path, sha: Sha256Digest| -> Result<()> {
        ensure!(
            revision(&mut read_file(path, true)?)?.0 == sha,
            "snapshot asset checksum mismatch: {}",
            path.display()
        );
        Ok(())
    };
    for_each_asset(snapshot, |path, _, sha| {
        check(&snapshot_asset_dir.join(path), sha)
    })?;
    let pending = snapshot_asset_dir.join("pending");
    for (id, _, sha) in pending_sources(snapshot)? {
        check(&pending.join(format!("{id}.part")), sha)?;
    }
    if pending.try_exists()? {
        let _pin = DirectoryGuard::acquire(&pending)?;
        for entry in fs::read_dir(pending)? {
            let p = entry?.path();
            if p.extension().is_some_and(|e| e == "displaced") {
                let name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .context("invalid pending evidence name")?;
                let (id, digest) = name
                    .split_once('.')
                    .context("invalid pending evidence digest")?;
                Uuid::parse_str(id)?;
                let mut sha = [0; 32];
                hex::decode_to_slice(digest, &mut sha)?;
                check(&p, sha)?;
            }
        }
    }
    Ok(())
}
