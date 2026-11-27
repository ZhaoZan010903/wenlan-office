use super::content::entity;
use super::{Database, Id, ImmediateWrite};
use anyhow::{Context, Result, ensure};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, backup::Backup,
    params,
};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Debug, Clone)]
pub struct Checkpoint {
    pub workspace: Id,
    pub revision: i64,
    pub path: PathBuf,
    pub sha256: [u8; 32],
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReclaimOutcome {
    RemainsReferenced,
    OutsideRecoveryBoundary,
    Reclaimed,
}

impl Checkpoint {
    /// Verify the snapshot and publish a separate profile, preserving external files as-is.
    pub fn restore_to(&self, target: &Path) -> Result<Database> {
        ensure!(
            !target.try_exists()?,
            "restore destination must be a new profile"
        );
        let parent = target
            .parent()
            .context("restore destination has no parent")?;
        let staging = tempfile::Builder::new()
            .prefix(".wenlan-restore-")
            .tempdir_in(parent)?;
        let working = staging.path().join("workspace.sqlite");
        copy_new(&self.path, &working)?;
        ensure!(
            file_hash(&working)? == self.sha256,
            "checkpoint SHA-256 mismatch"
        );
        let check = checked_snapshot(&working)?;
        let revision: i64 = check.query_row(
            "SELECT head_rev FROM workspaces WHERE ws_id=?",
            [self.workspace],
            |r| r.get(0),
        )?;
        ensure!(
            revision == self.revision,
            "checkpoint catalog revision mismatch"
        );
        let source_assets = self
            .path
            .parent()
            .context("checkpoint directory")?
            .join("assets");
        crate::files::verify_snapshot_assets(&check, &source_assets)?;
        for (table, col, folder, ext) in [
            ("blobs", "sha256", "blobs", "blob"),
            ("file_backups", "file_id", "file-backups", "bak"),
        ] {
            let mut q = check.prepare(&format!("SELECT {col} FROM {table}"))?;
            let mut rows = q.query([])?;
            while let Some(row) = rows.next()? {
                let key = row.get_ref(0)?.as_blob()?;
                let name = if table == "blobs" {
                    hex::encode(key)
                } else {
                    uuid::Uuid::from_slice(key)?.to_string()
                };
                let relative = PathBuf::from(folder).join(format!("{name}.{ext}"));
                copy_new(
                    &source_assets.join(&relative),
                    &staging.path().join(relative),
                )?;
            }
        }
        if source_assets.join("pending").try_exists()? {
            for entry in fs::read_dir(source_assets.join("pending"))? {
                let entry = entry?;
                ensure!(
                    entry.file_type()?.is_file(),
                    "unexpected pending recovery object"
                );
                let name = entry.file_name();
                let name = name.to_str().context("non-Unicode pending evidence name")?;
                let id = name.split('.').next().context("missing intent id")?;
                uuid::Uuid::parse_str(id)?;
                let known: bool = check.query_row(
                    "SELECT EXISTS(SELECT 1 FROM write_intents WHERE intent_id=?)",
                    [id],
                    |r| r.get(0),
                )?;
                ensure!(
                    known && (name == format!("{id}.part") || name.ends_with(".displaced")),
                    "invalid recovery evidence name"
                );
                copy_new(&entry.path(), &staging.path().join("pending").join(name))?;
            }
        }
        crate::files::verify_snapshot_assets(&check, staging.path())?;
        drop(check);
        // One same-volume, no-replace directory move publishes DB and assets together.
        crate::files::move_exclusive(staging.path(), target)?;
        Database::open(target.join("workspace.sqlite"))
    }
}

fn copy_new(from: &Path, to: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(from)?.is_file(),
        "checkpoint member must be a regular file"
    );
    fs::create_dir_all(to.parent().context("missing restore directory")?)?;
    let mut source = fs::File::open(from)?;
    let mut destination = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    io::copy(&mut source, &mut destination)?;
    destination.sync_all()?;
    Ok(())
}

fn file_hash(path: &Path) -> Result<[u8; 32]> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(hash.finalize().into())
}
fn checked_snapshot(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let result: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    ensure!(
        result == "ok",
        "checkpoint integrity_check failed: {result}"
    );
    let clean: bool = conn.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",
        [],
        |r| r.get(0),
    )?;
    ensure!(clean, "checkpoint foreign key mismatch");
    Ok(conn)
}
fn verified(db: &Connection, ws: Id) -> Result<Option<Checkpoint>> {
    let found=db.query_row("SELECT ws_rev,snapshot_path,sha256 FROM checkpoints WHERE ws_id=? ORDER BY ws_rev DESC LIMIT 1",[ws],|r|Ok(Checkpoint{workspace:ws,revision:r.get(0)?,path:PathBuf::from(r.get::<_,String>(1)?),sha256:r.get(2)?})).optional()?;
    if let Some(cp) = &found {
        ensure!(
            file_hash(&cp.path)? == cp.sha256,
            "checkpoint digest changed"
        );
        let source = checked_snapshot(&cp.path)?;
        let rev: i64 =
            source.query_row("SELECT head_rev FROM workspaces WHERE ws_id=?", [ws], |r| {
                r.get(0)
            })?;
        ensure!(rev == cp.revision, "checkpoint workspace revision mismatch");
        crate::files::verify_snapshot_assets(
            &source,
            &cp.path
                .parent()
                .context("checkpoint directory")?
                .join("assets"),
        )?;
    }
    Ok(found)
}
impl Database {
    /// Makes a consistent SQLite snapshot including committed WAL frames. The new directory
    /// is first owned by a temporary guard; only verified files are recorded in the live DB.
    pub fn checkpoint(&mut self, ws: Id, directory: &Path) -> Result<Checkpoint> {
        fs::create_dir_all(directory)?;
        let root = fs::canonicalize(directory)?;
        let staging = tempfile::Builder::new()
            .prefix("wenlan-checkpoint-")
            .tempdir_in(root)?;
        let path = staging.path().join("workspace.sqlite");
        {
            let mut dst = Connection::open(&path)?;
            dst.busy_timeout(super::BUSY_TIMEOUT)?;
            let backup = Backup::new(&self.conn, &mut dst)?;
            backup.run_to_completion(128, Duration::from_millis(5), None)?;
            drop(backup);
            dst.execute_batch("PRAGMA journal_mode=DELETE")?;
        }
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)?
            .sync_all()?;
        let check = checked_snapshot(&path)?;
        let revision: i64 =
            check.query_row("SELECT head_rev FROM workspaces WHERE ws_id=?", [ws], |r| {
                r.get(0)
            })?;
        let assets = staging.path().join("assets");
        crate::files::snapshot_assets(
            &check,
            self.path.parent().context("workspace profile")?,
            &assets,
        )?;
        crate::files::verify_snapshot_assets(&check, &assets)?;
        drop(check);
        let sha256 = file_hash(&path)?;
        // Preserve files before the row referencing them can become durable. A failure after
        // this point leaves a self-contained unregistered snapshot which may be verified again.
        let _dir = staging.keep();
        self.conn.execute_immediate("INSERT INTO checkpoints VALUES(?,?,?,?) ON CONFLICT(ws_id,ws_rev) DO UPDATE SET snapshot_path=excluded.snapshot_path,sha256=excluded.sha256",
            params![ws,revision,path.to_str().context("checkpoint path encoding")?,sha256])?;
        Ok(Checkpoint {
            workspace: ws,
            revision,
            path,
            sha256,
        })
    }

    /// The caller advances this watermark when its persisted undo stack retires the edits.
    /// An independently checked on-disk snapshot must still cover each reclaimed revision.
    pub fn retire_undo_through(&mut self, ws: Id, revision: i64) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let head: i64 =
            tx.query_row("SELECT head_rev FROM workspaces WHERE ws_id=?", [ws], |r| {
                r.get(0)
            })?;
        let previous: i64 = tx
            .query_row(
                "SELECT undo_floor FROM undo_watermarks WHERE ws_id=?",
                [ws],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        ensure!(
            revision >= previous && revision <= head,
            "invalid undo low-water mark"
        );
        tx.execute("INSERT INTO undo_watermarks VALUES(?,?) ON CONFLICT(ws_id) DO UPDATE SET undo_floor=excluded.undo_floor",params![ws,revision])?;
        tx.commit()?;
        Ok(())
    }

    pub fn compact(&mut self, ws: Id) -> Result<usize> {
        let Some(cp) = verified(&self.conn, ws)? else {
            return Ok(0);
        };
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let floor: i64 = tx
            .query_row(
                "SELECT undo_floor FROM undo_watermarks WHERE ws_id=?",
                [ws],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let dropped=tx.execute("DELETE FROM operation_parts WHERE op_id IN (SELECT op_id FROM operations WHERE ws_id=? AND commit_rev<=?)",params![ws,floor.min(cp.revision)])?;
        let retired = "SELECT h.entry FROM axis_history h JOIN sheets s ON s.sheet_id=h.sheet_id JOIN documents d ON d.doc_id=s.doc_id WHERE d.ws_id=?1 AND h.revision<=?2";
        let boundary = floor.min(cp.revision);
        tx.execute(
            &format!("UPDATE axis_heads SET head=NULL WHERE head IN ({retired})"),
            params![ws, boundary],
        )?;
        tx.execute(
            &format!("UPDATE axis_history SET parent=NULL WHERE parent IN ({retired})"),
            params![ws, boundary],
        )?;
        tx.execute(
            &format!("DELETE FROM axis_history WHERE entry IN ({retired})"),
            params![ws, boundary],
        )?;
        // Older chunks live inside the verified snapshot; live pieces still own their chunks.
        // Never sweep orphan data from other workspaces before their own recovery watermark.
        if tx.query_row("SELECT count(*) FROM workspaces", [], |r| {
            r.get::<_, i64>(0)
        })? == 1
            && floor >= cp.revision
            && tx.query_row("SELECT head_rev FROM workspaces WHERE ws_id=?", [ws], |r| {
                r.get::<_, i64>(0)
            })? == cp.revision
        {
            tx.execute("DELETE FROM text_chunks WHERE NOT EXISTS(SELECT 1 FROM text_pieces p WHERE p.chunk_id=text_chunks.chunk_id)",[])?;
        }
        tx.commit()?;
        self.conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE)")?;
        Ok(dropped)
    }

    /// A pin describes a retained formula/range/undo anchor in immutable run coordinates.
    pub fn pin_axis(
        &mut self,
        owner: Id,
        role: &str,
        run: Id,
        start: u32,
        count: u32,
    ) -> Result<()> {
        let end = start.checked_add(count).context("pin overflow")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let length: u32 =
            tx.query_row("SELECT length FROM axis_runs WHERE run_id=?", [run], |r| {
                r.get(0)
            })?;
        ensure!(
            count > 0 && end <= length && !role.is_empty() && !role.starts_with("typed:"),
            "invalid axis pin"
        );
        let retired:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM retired_axis_intervals WHERE run_id=? AND first_offset<? AND first_offset+count>?)",params![run,end,start],|r|r.get(0))?;
        ensure!(!retired, "cannot pin a physically retired interval");
        tx.execute("INSERT INTO axis_pins VALUES(?,?,?,?,?) ON CONFLICT(owner_id,role,run_id,first_offset) DO UPDATE SET count=excluded.count",params![owner,role,run,start,count])?;
        tx.commit()?;
        Ok(())
    }
    pub fn unpin_axis(&mut self, owner: Id, role: &str) -> Result<usize> {
        ensure!(
            !role.starts_with("typed:"),
            "replace retained projections transactionally"
        );
        Ok(self.conn.execute_immediate(
            "DELETE FROM axis_pins WHERE owner_id=? AND role=?",
            params![owner, role],
        )?)
    }

    pub fn reclaim_document(&mut self, ws: Id, doc: Id) -> Result<ReclaimOutcome> {
        let Some(cp) = verified(&self.conn, ws)? else {
            return Ok(ReclaimOutcome::OutsideRecoveryBoundary);
        };
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let deleted:i64=tx.query_row("SELECT t.deleted_rev FROM tombstones t JOIN documents d ON t.doc_id=d.doc_id WHERE d.doc_id=? AND d.ws_id=? AND d.deleted_at IS NOT NULL",params![doc,ws],|r|r.get(0))?;
        let floor: i64 = tx
            .query_row(
                "SELECT undo_floor FROM undo_watermarks WHERE ws_id=?",
                [ws],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if deleted > floor.min(cp.revision) {
            return Ok(ReclaimOutcome::OutsideRecoveryBoundary);
        }
        let pinned:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM documents WHERE parent_id=?1) OR
            EXISTS(SELECT 1 FROM doc_links WHERE target_doc=?1 OR source_doc=?1) OR EXISTS(SELECT 1 FROM block_page_targets WHERE target_doc=?1 AND doc_id!=?1) OR
            EXISTS(SELECT 1 FROM bindings WHERE doc_id=?1) OR EXISTS(SELECT 1 FROM write_intents WHERE doc_id=?1) OR
            EXISTS(SELECT 1 FROM legacy_pages WHERE doc_id=?1) OR EXISTS(SELECT 1 FROM migrated_assets WHERE doc_id=?1) OR
            EXISTS(SELECT 1 FROM axis_tombstones WHERE doc_id=?1) OR EXISTS(SELECT 1 FROM axis_pins p JOIN axis_runs a ON p.run_id=a.run_id WHERE a.doc_id=?1) OR
            EXISTS(SELECT 1 FROM blob_refs WHERE owner_id=?1 OR owner_id IN (SELECT entity_id FROM entities WHERE doc_id=?1))",[doc],|r|r.get(0))?;
        if pinned {
            return Ok(ReclaimOutcome::RemainsReferenced);
        }
        tx.execute("INSERT INTO retired_documents VALUES(?)", [doc])?;
        tx.execute(
            "INSERT OR IGNORE INTO retired_runs SELECT run_id FROM axis_runs WHERE doc_id=?",
            [doc],
        )?;
        tx.execute("DELETE FROM documents WHERE doc_id=?", [doc])?;
        tx.commit()?;
        Ok(ReclaimOutcome::Reclaimed)
    }

    pub fn reclaim_axis(&mut self, ws: Id, run: Id, first: u32) -> Result<ReclaimOutcome> {
        self.reclaim_interval(ws, run, first, None)
    }

    /// Release only a subinterval of a large deletion, retaining pins in adjacent offsets.
    pub fn reclaim_axis_slice(
        &mut self,
        ws: Id,
        run: Id,
        first: u32,
        count: u32,
    ) -> Result<ReclaimOutcome> {
        ensure!(count > 0, "empty reclaim interval");
        self.reclaim_interval(ws, run, first, Some(count))
    }
    fn reclaim_interval(
        &mut self,
        ws: Id,
        run: Id,
        first: u32,
        requested: Option<u32>,
    ) -> Result<ReclaimOutcome> {
        let Some(cp) = verified(&self.conn, ws)? else {
            return Ok(ReclaimOutcome::OutsideRecoveryBoundary);
        };
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (rev,original,total,sheet,doc,axis,replacement):(i64,u32,u32,Id,Id,u8,Id)=tx.query_row("SELECT t.deleted_rev,t.first_offset,t.count,a.sheet_id,t.doc_id,a.axis,t.replacement_run FROM axis_tombstones t JOIN axis_runs a ON a.run_id=t.run_id JOIN documents d ON d.doc_id=t.doc_id WHERE t.run_id=?1 AND t.first_offset<=?2 AND ?2<t.first_offset+t.count AND d.ws_id=?3",params![run,first,ws],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)))?;
        ensure!(
            requested.is_some() || original == first,
            "unknown tombstone start"
        );
        let count = requested.unwrap_or(total);
        let floor: i64 = tx
            .query_row(
                "SELECT undo_floor FROM undo_watermarks WHERE ws_id=?",
                [ws],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if rev > floor.min(cp.revision) {
            return Ok(ReclaimOutcome::OutsideRecoveryBoundary);
        }
        let end = first
            .checked_add(count)
            .context("invalid tombstone interval")?;
        let old_end = original
            .checked_add(total)
            .context("invalid persisted tombstone")?;
        ensure!(
            end <= old_end,
            "reclaim interval crosses tombstone boundary"
        );
        // A field/range format which has not yet produced precise axis pins is treated
        // conservatively. Such an object can carry a reference through an opaque binding.
        let used:bool=tx.query_row("SELECT
            EXISTS(SELECT 1 FROM axis_pins WHERE run_id=?1 AND first_offset<?3 AND ?2<first_offset+count) OR
            EXISTS(SELECT 1 FROM axis_segments WHERE run_id=?1 AND first_offset<?3 AND ?2<first_offset+count) OR
            EXISTS(SELECT 1 FROM projection_coverage WHERE bound_input IS NOT NULL AND ((row_run=?1 AND row_off>=?2 AND row_off<?3) OR (col_run=?1 AND col_off>=?2 AND col_off<?3))) OR
            EXISTS(SELECT 1 FROM cells WHERE (row_run=?1 AND row_off>=?2 AND row_off<?3) OR (col_run=?1 AND col_off>=?2 AND col_off<?3)) OR
            EXISTS(SELECT 1 FROM axis_undo_cells WHERE (run_id!=?1 OR first_offset!=?4) AND ((row_run=?1 AND row_off>=?2 AND row_off<?3) OR (col_run=?1 AND col_off>=?2 AND col_off<?3)))",
            params![run,first,end,original],|r|r.get(0))?;
        if used
            || super::axis::unclassified(&tx, &doc, &sheet)?
            || super::axis::linked(&tx, &doc, run, first, end)?
        {
            return Ok(ReclaimOutcome::RemainsReferenced);
        }
        let offset = if axis == 0 { "row_off" } else { "col_off" };
        if end < old_end {
            tx.execute(
                "INSERT INTO axis_tombstones VALUES(?,?,?,?,?,?)",
                params![run, end, old_end - end, doc, rev, replacement],
            )?;
            tx.execute(&format!("UPDATE axis_undo_cells SET first_offset=?3 WHERE run_id=?1 AND first_offset=?2 AND {offset}>=?3"),params![run,original,end])?;
        }
        if first == original {
            tx.execute(
                "DELETE FROM axis_tombstones WHERE run_id=? AND first_offset=?",
                params![run, first],
            )?;
        } else {
            tx.execute(
                "UPDATE axis_tombstones SET count=? WHERE run_id=? AND first_offset=?",
                params![first - original, run, original],
            )?;
            tx.execute(
                &format!(
                    "DELETE FROM axis_undo_cells WHERE run_id=? AND first_offset=? AND {offset}>=?"
                ),
                params![run, original, first],
            )?;
        }
        tx.execute(
            "INSERT INTO retired_axis_intervals VALUES(?,?,?)",
            params![run, first, count],
        )?;
        let remaining:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM axis_segments WHERE run_id=?1) OR EXISTS(SELECT 1 FROM axis_tombstones WHERE run_id=?1) OR EXISTS(SELECT 1 FROM axis_pins WHERE run_id=?1)",[run],|r|r.get(0))?;
        if !remaining {
            tx.execute("INSERT INTO retired_runs VALUES(?)", [run])?;
            tx.execute("DELETE FROM entities WHERE entity_id=?", [run])?;
            tx.execute("DELETE FROM retired_axis_intervals WHERE run_id=?", [run])?;
        }
        tx.commit()?;
        Ok(ReclaimOutcome::Reclaimed)
    }
}

pub(super) fn replace_axis_segment(
    tx: &Transaction<'_>,
    doc: &Id,
    sheet: &Id,
    axis: u8,
    order: i64,
    new_run: &Id,
    revision: i64,
) -> Result<()> {
    ensure!(*new_run != [0; 16], "zero replacement run ID");
    let (old,first,count,visible,geometry):(Id,u32,u32,bool,Option<Vec<u8>>)=tx.query_row("SELECT run_id,first_offset,count,visible,geometry_ref FROM axis_segments WHERE sheet_id=? AND axis=? AND order_key=?",params![sheet,axis,order],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    entity(tx, doc, new_run, "axis")?;
    tx.execute("INSERT INTO axis_runs(run_id,sheet_id,doc_id,axis,length,order_key) SELECT ?1,?2,?3,?4,?5,coalesce(max(order_key)+1,0) FROM axis_runs WHERE sheet_id=?2 AND axis=?4",params![new_run,sheet,doc,axis,count])?;
    archive_segment(tx, doc, sheet, axis, &old, first, count, new_run, revision)?;
    tx.execute(
        "DELETE FROM axis_segments WHERE sheet_id=? AND axis=? AND order_key=?",
        params![sheet, axis, order],
    )?;
    tx.execute("INSERT INTO axis_segments(sheet_id,axis,order_key,run_id,first_offset,count,visible,geometry_ref) VALUES(?,?,?,?,0,?,?,?)",params![sheet,axis,order,new_run,count,visible,geometry])?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn archive_segment(
    tx: &Transaction<'_>,
    doc: &Id,
    sheet: &Id,
    axis: u8,
    old: &Id,
    first: u32,
    count: u32,
    replacement: &Id,
    revision: i64,
) -> Result<()> {
    tx.execute("INSERT INTO axis_tombstones(run_id,first_offset,count,doc_id,deleted_rev,replacement_run) VALUES(?,?,?,?,?,?)",params![old,first,count,doc,revision,replacement])?;
    let (run, off) = if axis == 0 {
        ("row_run", "row_off")
    } else {
        ("col_run", "col_off")
    };
    let where_clause = format!(" WHERE sheet_id=?3 AND {run}=?1 AND {off}>=?2 AND {off}<?2+?4");
    tx.execute(&format!("INSERT INTO axis_undo_cells SELECT ?1,?2,row_run,row_off,col_run,col_off,kind,payload,search_text FROM cells{where_clause}"),params![old,first,sheet,count])?;
    tx.execute(
        &format!("DELETE FROM cells{where_clause}"),
        params![old, first, sheet, count],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn restore_axis_segment(
    tx: &Transaction<'_>,
    doc: &Id,
    sheet: &Id,
    axis: u8,
    order: i64,
    old: &Id,
    first: u32,
    revision: i64,
) -> Result<()> {
    let (rev,count,replacement,floor):(i64,u32,Id,i64)=tx.query_row("SELECT t.deleted_rev,t.count,t.replacement_run,coalesce(w.undo_floor,0) FROM axis_tombstones t JOIN documents d ON d.doc_id=t.doc_id LEFT JOIN undo_watermarks w ON w.ws_id=d.ws_id WHERE t.run_id=? AND t.first_offset=? AND t.doc_id=?",params![old,first,doc],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    ensure!(rev > floor, "axis undo history already retired");
    // A legacy restore addresses an entire segment by its order key. A later
    // structural edit can still have the same key and length but different
    // dimensions or visibility. Undo that edit before restoring its predecessor.
    let newer:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM axis_heads h JOIN axis_history v ON v.entry=h.head WHERE h.sheet_id=? AND h.axis=? AND v.revision>?)",params![sheet,axis,rev],|r|r.get(0))?;
    ensure!(
        !newer,
        "undo later axis edits before restoring this segment"
    );
    let (live,live_start,live_count):(Id,u32,u32)=tx.query_row("SELECT run_id,first_offset,count FROM axis_segments WHERE sheet_id=? AND axis=? AND order_key=?",params![sheet,axis,order],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    ensure!(
        live == replacement && live_count == count,
        "axis layout has changed since deletion"
    );
    let other_axis = if axis == 0 { "col" } else { "row" };
    let other_live:bool=tx.query_row(&format!("SELECT NOT EXISTS(SELECT 1 FROM axis_undo_cells c WHERE c.run_id=?1 AND c.first_offset=?2 AND NOT EXISTS(SELECT 1 FROM axis_segments s WHERE s.sheet_id=?3 AND s.axis=?4 AND s.run_id=c.{other_axis}_run AND s.first_offset<=c.{other_axis}_off AND s.first_offset+s.count>c.{other_axis}_off))"),params![old,first,sheet,1-axis],|r|r.get(0))?;
    ensure!(other_live, "restore dependent axis deletions first");
    archive_segment(
        tx, doc, sheet, axis, &live, live_start, count, old, revision,
    )?;
    tx.execute("UPDATE axis_segments SET run_id=?,first_offset=? WHERE sheet_id=? AND axis=? AND order_key=?",params![old,first,sheet,axis,order])?;
    tx.execute("INSERT INTO cells(sheet_id,row_run,row_off,col_run,col_off,kind,payload,search_text) SELECT ?1,row_run,row_off,col_run,col_off,kind,payload,search_text FROM axis_undo_cells WHERE run_id=?2 AND first_offset=?3",params![sheet,old,first])?;
    tx.execute(
        "DELETE FROM axis_tombstones WHERE run_id=? AND first_offset=?",
        params![old, first],
    )?;
    Ok(())
}
