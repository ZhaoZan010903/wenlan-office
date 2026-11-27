//! Persistent structural edits. The operation journal contains only the affected
//! spans. Segment order keys leave gaps; stable cells outside the edit retain
//! their primary keys and are never rewritten.
pub use super::projections::{
    ProjectionData, StoredProjection, read_bound_formula, read_projection,
};
use super::{Id, content::entity};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use wenlan_model::{
    id::AxisRunId,
    links::{LocalLink, Target},
    parts,
    sheet::{AxisEdit, AxisRun, AxisSlice, AxisSpan, MAX_COLUMNS, MAX_ROWS},
};

type Layout = Vec<(i64, AxisSpan)>;
fn layout(c: &Connection, sheet: &Id, axis: u8) -> Result<Layout> {
    let mut q=c.prepare("SELECT order_key,run_id,first_offset,count,visible,geometry_ref FROM axis_segments WHERE sheet_id=? AND axis=? ORDER BY order_key")?;
    let mut rows = q.query(params![sheet, axis])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let bytes: Option<Vec<u8>> = r.get(5)?;
        let pixels = bytes
            .map(|b| {
                Ok::<_, anyhow::Error>(u32::from_le_bytes(
                    b.as_slice()
                        .try_into()
                        .context("unknown physical axis metric")?,
                ))
            })
            .transpose()?;
        out.push((
            r.get(0)?,
            AxisSpan {
                slice: AxisSlice {
                    run: AxisRunId::from_bytes(r.get(1)?)?,
                    first_offset: r.get(2)?,
                    count: r.get(3)?,
                },
                hidden: !r.get::<_, bool>(4)?,
                pixels,
            },
        ));
    }
    Ok(out)
}
/// Consistent input for the calculator's AxisIndex::from_spans, including custom dimensions.
pub fn read_layout(c: &Connection, sheet: Id, axis: u8) -> Result<(Vec<AxisRun>, Vec<AxisSpan>)> {
    if c.is_autocommit() {
        let tx = c.unchecked_transaction()?;
        let value = read_layout(&tx, sheet, axis)?;
        tx.commit()?;
        return Ok(value);
    }
    let mut q = c.prepare(
        "SELECT run_id,length FROM axis_runs WHERE sheet_id=? AND axis=? ORDER BY order_key,run_id",
    )?;
    let mut rows = q.query(params![sheet, axis])?;
    let mut runs = Vec::new();
    while let Some(r) = rows.next()? {
        runs.push(AxisRun {
            id: AxisRunId::from_bytes(r.get(0)?)?,
            length: r.get(1)?,
        });
    }
    ensure!(!runs.is_empty(), "unknown worksheet axis");
    Ok((
        runs,
        layout(c, &sheet, axis)?
            .into_iter()
            .map(|(_, s)| s)
            .collect(),
    ))
}
pub(super) fn unclassified(tx: &Connection, doc: &Id, sheet: &Id) -> Result<bool> {
    Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM formula_defs f JOIN sheets s ON s.sheet_id=f.sheet_id WHERE s.doc_id=?1 AND NOT EXISTS(SELECT 1 FROM projection_coverage p WHERE p.owner_id=f.formula_id))
     OR EXISTS(SELECT 1 FROM cells c JOIN sheets s ON s.sheet_id=c.sheet_id WHERE s.doc_id=?1 AND c.kind='formula' AND NOT EXISTS(SELECT 1 FROM projection_coverage p WHERE p.row_run=c.row_run AND p.row_off=c.row_off AND p.col_run=c.col_run AND p.col_off=c.col_off AND p.bound_input=c.search_text))
     OR EXISTS(SELECT 1 FROM axis_tombstones t JOIN documents d ON d.doc_id=t.doc_id
        JOIN axis_undo_cells c ON c.run_id=t.run_id AND c.first_offset=t.first_offset
        LEFT JOIN undo_watermarks w ON w.ws_id=d.ws_id
        WHERE t.doc_id=?1 AND t.deleted_rev>coalesce(w.undo_floor,0) AND c.kind='formula'
        AND NOT EXISTS(SELECT 1 FROM projection_coverage p WHERE p.row_run=c.row_run AND p.row_off=c.row_off
            AND p.col_run=c.col_run AND p.col_off=c.col_off AND p.bound_input=c.search_text))
     OR EXISTS(SELECT 1 FROM sheet_ranges r WHERE r.sheet_id=?2 AND NOT EXISTS(SELECT 1 FROM projection_coverage p WHERE p.owner_id=r.range_id))
     OR EXISTS(SELECT 1 FROM sheet_objects o JOIN sheets os ON os.sheet_id=o.sheet_id WHERE os.doc_id=?1 AND NOT EXISTS(SELECT 1 FROM projection_coverage p WHERE p.owner_id=o.object_id))",params![doc,sheet],|r|r.get(0))?)
}
pub(super) fn linked(tx: &Connection, doc: &Id, run: Id, first: u32, end: u32) -> Result<bool> {
    let mut q =
        tx.prepare("SELECT kind,payload FROM doc_links WHERE source_doc=?1 OR target_doc=?1")?;
    let mut rows = q.query([doc])?;
    while let Some(r) = rows.next()? {
        if r.get::<_, String>(0)? != "navigation" {
            return Ok(true);
        }
        let link: LocalLink = parts::decode(r.get_ref(1)?.as_blob()?)?;
        for t in [link.source, link.target] {
            if let Target::Range(a) = t {
                for (id, off) in [
                    (a.first_row.run, a.first_row.offset),
                    (a.last_row.run, a.last_row.offset),
                    (a.first_col.run, a.first_col.offset),
                    (a.last_col.run, a.last_col.offset),
                ] {
                    if id.to_bytes() == run && (first..end).contains(&off) {
                        return Ok(true);
                    }
                }
            }
        }
    }
    Ok(false)
}
fn length(spans: &[AxisSpan]) -> Result<u32> {
    spans.iter().try_fold(0u32, |n, s| {
        ensure!(
            s.slice.end().is_some() && s.pixels != Some(0),
            "invalid geometry or overflowing span"
        );
        n.checked_add(s.slice.count).context("axis extent overflow")
    })
}
fn normalized(spans: &[AxisSpan]) -> Vec<AxisSpan> {
    let mut out = Vec::<AxisSpan>::new();
    for &s in spans {
        if let Some(last) = out.last_mut()
            && last.hidden == s.hidden
            && last.pixels == s.pixels
            && last.slice.run == s.slice.run
            && last.slice.end() == Some(s.slice.first_offset)
        {
            last.slice.count += s.slice.count;
        } else {
            out.push(s);
        }
    }
    out
}
fn boundary(spans: &mut Vec<AxisSpan>, at: u32) -> Result<usize> {
    let mut start = 0;
    for i in 0..spans.len() {
        if start == at {
            return Ok(i);
        }
        let s = spans[i];
        let end = start + s.slice.count;
        if at < end {
            spans[i] = s.part(0, at - start);
            spans.insert(i + 1, s.part(at - start, end - at));
            return Ok(i + 1);
        }
        start = end;
    }
    ensure!(at == start, "splice boundary outside axis");
    Ok(spans.len())
}
fn reflow(
    current: &mut Vec<AxisSpan>,
    at: u32,
    from: &[AxisSpan],
    to: &[AxisSpan],
    max: u32,
) -> Result<()> {
    let n = length(from)?;
    let m = length(to)?;
    let orig = length(current)?;
    ensure!(
        orig >= n && orig - n <= max && m <= max - (orig - n),
        "invalid edit extent"
    );
    let first = boundary(current, at)?;
    let last = boundary(
        current,
        at.checked_add(n).context("splice offset overflow")?,
    )?;
    ensure!(
        normalized(&current[first..last]) == normalized(from),
        "axis changed since operation was authored"
    );
    current.splice(first..last, to.iter().copied());
    Ok(())
}
/// Map identities to their live interval union. Physical metric boundaries do
/// not split a tombstone; a reordered disjoint offset remains independent.
fn intervals(spans: &[AxisSpan]) -> Result<BTreeMap<AxisRunId, Vec<(u32, u32)>>> {
    let mut map = BTreeMap::<_, Vec<_>>::new();
    for s in spans {
        map.entry(s.slice.run).or_default().push((
            s.slice.first_offset,
            s.slice.end().context("invalid interval")?,
        ));
    }
    for values in map.values_mut() {
        values.sort_unstable();
        let mut merged = Vec::<(u32, u32)>::new();
        for &(a, b) in values.iter() {
            if let Some(last) = merged.last_mut() {
                ensure!(last.1 <= a, "aliased active axis identities");
                if last.1 == a {
                    last.1 = b;
                    continue;
                }
            }
            merged.push((a, b));
        }
        *values = merged;
    }
    Ok(map)
}
fn difference(
    a: &BTreeMap<AxisRunId, Vec<(u32, u32)>>,
    b: &BTreeMap<AxisRunId, Vec<(u32, u32)>>,
) -> Vec<AxisSlice> {
    let mut out = Vec::new();
    for (&run, rs) in a {
        let other = b.get(&run).map(Vec::as_slice).unwrap_or_default();
        let mut j = 0;
        for &(start, end) in rs {
            let mut x = start;
            while j < other.len() && other[j].1 <= x {
                j += 1;
            }
            let mut k = j;
            while k < other.len() && other[k].0 < end {
                let (left, right) = other[k];
                if x < left {
                    out.push(AxisSlice {
                        run,
                        first_offset: x,
                        count: left - x,
                    });
                }
                x = x.max(right);
                if x >= end {
                    break;
                }
                k += 1;
            }
            if x < end {
                out.push(AxisSlice {
                    run,
                    first_offset: x,
                    count: end - x,
                });
            }
        }
    }
    out
}
/// Keep existing order keys for the increasing subsequence of unaffected
/// segments. New/sorted spans receive evenly spaced keys within each gap.
fn assign_keys(old: &Layout, next: &[AxisSpan]) -> Vec<i64> {
    let keys: BTreeMap<_, _> = old.iter().map(|(k, s)| (*s, *k)).collect();
    let n = next.len();
    let mut prev = vec![None; n];
    let mut tails = Vec::<(i64, usize)>::new();
    for (i, s) in next.iter().enumerate() {
        if let Some(&k) = keys.get(s) {
            let j = tails.partition_point(|x| x.0 < k);
            if j > 0 {
                prev[i] = Some(tails[j - 1].1);
            }
            if j == tails.len() {
                tails.push((k, i));
            } else {
                tails[j] = (k, i);
            }
        }
    }
    let mut pinned = vec![None; n];
    let mut cursor = tails.last().map(|&(_, i)| i);
    while let Some(i) = cursor {
        pinned[i] = keys.get(&next[i]).copied();
        cursor = prev[i];
    }
    let mut out = vec![0; n];
    let mut left = i128::from(i64::MIN);
    let mut at = 0;
    for i in 0..=n {
        let right = if i == n {
            i128::from(i64::MAX)
        } else if let Some(k) = pinned[i] {
            i128::from(k)
        } else {
            continue;
        };
        let step = (right - left) / (i - at + 1) as i128;
        if step == 0 {
            let step = u64::MAX as i128 / (n + 1) as i128;
            return (0..n)
                .map(|j| (i128::from(i64::MIN) + step * (j + 1) as i128) as i64)
                .collect();
        }
        for (j, key) in out[at..i].iter_mut().enumerate() {
            *key = (left + step * (j + 1) as i128) as i64;
        }
        if i < n {
            out[i] = right as i64;
        }
        left = right;
        at = i + 1;
    }
    out
}
fn publish(
    tx: &Transaction<'_>,
    sheet: &Id,
    axis: u8,
    old: &Layout,
    next: &[AxisSpan],
) -> Result<()> {
    let keys = assign_keys(old, next);
    let next_by_key: BTreeMap<_, _> = keys.into_iter().zip(next.iter().copied()).collect();
    let old_by_key: BTreeMap<_, _> = old.iter().copied().collect();
    for &(key, s) in old {
        if next_by_key.get(&key) != Some(&s) {
            tx.execute(
                "DELETE FROM axis_segments WHERE sheet_id=? AND axis=? AND order_key=?",
                params![sheet, axis, key],
            )?;
        }
    }
    for (key, s) in &next_by_key {
        if old_by_key.get(key) != Some(s) {
            tx.execute(
                "INSERT INTO axis_segments VALUES(?,?,?,?,?,?,?,?)",
                params![
                    sheet,
                    axis,
                    key,
                    s.slice.run.to_bytes(),
                    s.slice.first_offset,
                    s.slice.count,
                    !s.hidden,
                    s.pixels.map(u32::to_le_bytes)
                ],
            )?;
        }
    }
    Ok(())
}

/// The history stack is per sheet and axis. A digest alone cannot grant the
/// right to resurrect an identity: only the current undo/redo entry may do so.
pub(super) fn apply(
    tx: &Transaction<'_>,
    doc: &Id,
    sheet: &Id,
    axis: u8,
    undo: bool,
    frame: &[u8],
    revision: i64,
) -> Result<()> {
    super::check_sheet(tx, doc, sheet)?;
    ensure!(axis <= 1, "invalid axis direction");
    let max = if axis == 0 { MAX_ROWS } else { MAX_COLUMNS };
    let edit: AxisEdit = parts::decode(frame)?;
    ensure!(!edit.splices.is_empty(), "empty operation");
    let digest: [u8; 32] = Sha256::digest(frame).into();
    let (floor,head):(i64,Option<i64>)=tx.query_row("SELECT coalesce((SELECT undo_floor FROM undo_watermarks WHERE ws_id=d.ws_id),0),(SELECT head FROM axis_heads WHERE sheet_id=?2 AND axis=?3) FROM documents d WHERE doc_id=?1",params![doc,sheet,axis],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let redo:Option<(i64,i64)>=tx.query_row("SELECT position,entry FROM axis_redo WHERE sheet_id=? AND axis=? ORDER BY position DESC LIMIT 1",params![sheet,axis],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let candidate = if undo { head } else { redo.map(|v| v.1) };
    let historic = if let Some(id) = candidate {
        let (parent,old_hash,rev):(Option<i64>,Vec<u8>,i64)=tx.query_row("SELECT parent,digest,revision FROM axis_history WHERE sheet_id=? AND axis=? AND entry=?",params![sheet,axis,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        (old_hash == digest && rev > floor && (undo || parent == head)).then_some((id, parent))
    } else {
        None
    };
    ensure!(
        !undo || historic.is_some(),
        "axis undo is stale or beyond the recovery boundary"
    );
    let old = layout(tx, sheet, axis)?;
    let original: Vec<_> = old.iter().map(|&(_, s)| s).collect();
    let mut current = original.clone();
    if undo {
        for p in edit.splices.iter().rev() {
            reflow(&mut current, p.at, &p.after, &p.before, max)?;
        }
    } else {
        for p in &edit.splices {
            reflow(&mut current, p.at, &p.before, &p.after, max)?;
        }
    }
    let current = normalized(&current);
    ensure!(
        length(&current)? == max,
        "structural edit changes the fixed logical extent"
    );
    let from = intervals(&original)?;
    let to = intervals(&current)?;
    let gone = difference(&from, &to);
    let back = difference(&to, &from);
    if let Some(fresh) = &edit.allocated {
        ensure!(
            fresh.length > 0 && fresh.length <= max && edit.splices.len() == 2,
            "invalid new axis run"
        );
        let first = &edit.splices[0];
        let second = &edit.splices[1];
        ensure!(
            first.after.is_empty()
                && second.before.is_empty()
                && length(&first.before)? == fresh.length
                && second.after.len() == 1
                && second.after[0].slice
                    == AxisSlice {
                        run: fresh.id,
                        first_offset: 0,
                        count: fresh.length
                    },
            "malformed bounded shift"
        );
        if edit.protect_tail {
            ensure!(
                first.at == max - fresh.length && second.at <= first.at,
                "invalid insertion tail"
            );
        } else {
            ensure!(
                second.at == max - fresh.length && first.at <= second.at,
                "invalid deletion fill"
            );
        }
        if historic.is_none() {
            entity(tx, doc, &fresh.id.to_bytes(), "axis")?;
            tx.execute("INSERT INTO axis_runs(run_id,sheet_id,doc_id,axis,length,order_key) SELECT ?1,?2,?3,?4,?5,coalesce(max(order_key)+1,0) FROM axis_runs WHERE sheet_id=?2 AND axis=?4",params![fresh.id.to_bytes(),sheet,doc,axis,fresh.length])?;
        }
    } else {
        ensure!(
            gone.is_empty() && back.is_empty() && !edit.protect_tail,
            "reordering may not replace axis identities"
        );
    }
    if edit.protect_tail && !undo {
        // Unbound formula source can depend on excised rows, but it cannot
        // itself occupy the tail unless its cell is there. Unknown objects can
        // contain anchors; retain the conservative veto until decoded.
        let opaque:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sheet_objects o JOIN sheets s ON s.sheet_id=o.sheet_id WHERE s.doc_id=?1 AND NOT EXISTS(SELECT 1 FROM projection_coverage p WHERE p.owner_id=o.object_id)) OR EXISTS(SELECT 1 FROM sheet_ranges r WHERE r.sheet_id=?2 AND NOT EXISTS(SELECT 1 FROM projection_coverage p WHERE p.owner_id=r.range_id))",params![doc,sheet],|r|r.get(0))?;
        ensure!(
            !opaque,
            "cannot evict a grid boundary with unclassified objects"
        );
        let (r, o) = if axis == 0 {
            ("row_run", "row_off")
        } else {
            ("col_run", "col_off")
        };
        let sql = format!(
            "SELECT EXISTS(SELECT 1 FROM cells WHERE sheet_id=?1 AND {r}=?2 AND {o}>=?3 AND {o}<?4) OR EXISTS(SELECT 1 FROM axis_pins WHERE run_id=?2 AND first_offset<?4 AND ?3<first_offset+count AND (role NOT LIKE 'typed:%' OR role IN ('typed:2','typed:3','typed:4','typed:5')))"
        );
        for s in &gone {
            let id = s.run.to_bytes();
            let end = s.end().context("invalid tail")?;
            let occupied: bool =
                tx.query_row(&sql, params![sheet, id, s.first_offset, end], |r| r.get(0))?;
            ensure!(
                !occupied,
                "structural insertion would evict occupied cells or explicit objects"
            );
        }
    }
    for s in &gone {
        let counterpart = back
            .first()
            .context("missing counterpart interval")?
            .run
            .to_bytes();
        super::maintenance::archive_segment(
            tx,
            doc,
            sheet,
            axis,
            &s.run.to_bytes(),
            s.first_offset,
            s.count,
            &counterpart,
            revision,
        )?;
    }
    publish(tx, sheet, axis, &old, &current)?;
    if historic.is_some() {
        for s in &back {
            let run = s.run.to_bytes();
            let archived:Option<(u32,i64)>=tx.query_row("SELECT count,deleted_rev FROM axis_tombstones WHERE doc_id=? AND run_id=? AND first_offset=?",params![doc,run,s.first_offset],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            ensure!(
                archived.is_some_and(|(count, rev)| count == s.count && rev > floor),
                "detached identity is no longer restorable"
            );
            tx.execute("INSERT INTO cells(sheet_id,row_run,row_off,col_run,col_off,kind,payload,search_text) SELECT ?1,row_run,row_off,col_run,col_off,kind,payload,search_text FROM axis_undo_cells WHERE run_id=?2 AND first_offset=?3",params![sheet,run,s.first_offset])?;
            tx.execute(
                "DELETE FROM axis_tombstones WHERE run_id=? AND first_offset=?",
                params![run, s.first_offset],
            )?;
        }
    }
    let next = if undo {
        let (id, parent) = historic.context("undo entry unavailable")?;
        tx.execute(
            "INSERT INTO axis_redo(sheet_id,axis,entry) VALUES(?,?,?)",
            params![sheet, axis, id],
        )?;
        parent
    } else if let Some((id, _)) = historic {
        tx.execute(
            "DELETE FROM axis_redo WHERE position=?",
            [redo.context("redo entry unavailable")?.0],
        )?;
        Some(id)
    } else {
        tx.execute(
            "DELETE FROM axis_redo WHERE sheet_id=? AND axis=?",
            params![sheet, axis],
        )?;
        tx.execute(
            "INSERT INTO axis_history(sheet_id,axis,parent,digest,revision) VALUES(?,?,?,?,?)",
            params![sheet, axis, head, digest, revision],
        )?;
        Some(tx.last_insert_rowid())
    };
    tx.execute("INSERT INTO axis_heads VALUES(?,?,?) ON CONFLICT(sheet_id,axis) DO UPDATE SET head=excluded.head",params![sheet,axis,next])?;
    Ok(())
}
