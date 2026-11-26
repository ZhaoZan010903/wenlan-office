use super::Id;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, Transaction, params};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const CHUNK: usize = 64 * 1024;
const KEY_STEP: i64 = 1 << 32;

#[derive(Clone)]
struct Piece {
    key: i64,
    chunk: Vec<u8>,
    start: i64,
    len: i64,
}

fn ensure_block(conn: &Connection, id: &Id) -> Result<()> {
    conn.query_row("SELECT 1 FROM blocks WHERE block_id=?1", [id], |_| Ok(()))
        .context("unknown text block")
}

fn chunk(tx: &Transaction<'_>, text: &str) -> Result<Piece> {
    let bytes = text.as_bytes();
    let id: [u8; 32] = Sha256::digest(bytes).into();
    tx.execute("INSERT INTO text_chunks(chunk_id,data,byte_len,scalar_count,line_count) VALUES(?,?,?,?,?) ON CONFLICT(chunk_id) DO NOTHING",
        params![id,bytes,bytes.len() as i64,text.chars().count() as i64,bytes.iter().filter(|b|**b==b'\n').count() as i64])?;
    Ok(Piece {
        key: 0,
        chunk: id.to_vec(),
        start: 0,
        len: bytes.len() as i64,
    })
}

fn store_piece(tx: &Transaction<'_>, block: &Id, key: i64, p: &Piece) -> Result<()> {
    tx.execute("INSERT INTO text_pieces(block_id,piece_key,chunk_id,start_byte,byte_len) VALUES(?,?,?,?,?)",
        params![block,key,p.chunk,p.start,p.len])?;
    Ok(())
}

/// Streams UTF-8 to immutable, content-addressed chunks. The caller owns the transaction.
/// A decoding or I/O error must roll the outer transaction back.
pub fn replace_block_text_from(
    tx: &Transaction<'_>,
    block: &Id,
    mut source: impl Read,
) -> Result<()> {
    ensure_block(tx, block)?;
    tx.execute("DELETE FROM text_pieces WHERE block_id=?1", [block])?;
    let mut bytes = Vec::with_capacity(CHUNK);
    let mut buf = [0u8; 8192];
    let mut key = 0i64;
    loop {
        let room = (CHUNK - bytes.len()).min(buf.len());
        let n = match source.read(&mut buf[..room]) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        bytes.extend_from_slice(&buf[..n]);
        if n > 0 && bytes.len() < CHUNK {
            continue;
        }
        let valid = match std::str::from_utf8(&bytes) {
            Ok(_) => bytes.len(),
            Err(e) if e.error_len().is_none() && n > 0 => e.valid_up_to(),
            Err(e) => return Err(e.into()),
        };
        if valid > 0 {
            key = key.checked_add(KEY_STEP).context("too many text pieces")?;
            let part = chunk(tx, std::str::from_utf8(&bytes[..valid])?)?;
            store_piece(tx, block, key, &part)?;
            bytes.drain(..valid);
        }
        if n == 0 {
            break;
        }
    }
    Ok(())
}

pub fn replace_block_text(tx: &Transaction<'_>, block: &Id, text: &str) -> Result<()> {
    replace_block_text_from(tx, block, text.as_bytes())
}

pub fn write_block_text(conn: &Connection, block: &Id, mut output: impl Write) -> Result<()> {
    if conn.is_autocommit() {
        let tx = conn.unchecked_transaction()?;
        write_block_text(&tx, block, output)?;
        tx.commit()?;
        return Ok(());
    }
    ensure_block(conn, block)?;
    let mut q=conn.prepare("SELECT substr(c.data,p.start_byte+1,p.byte_len),p.byte_len FROM text_pieces p JOIN text_chunks c ON c.chunk_id=p.chunk_id WHERE p.block_id=?1 ORDER BY p.piece_key")?;
    let mut rows = q.query([block])?;
    while let Some(row) = rows.next()? {
        let data = row.get_ref(0)?.as_blob()?;
        ensure!(
            i64::try_from(data.len())? == row.get::<_, i64>(1)?,
            "text piece exceeds backing chunk"
        );
        std::str::from_utf8(data)?;
        output.write_all(data)?;
    }
    Ok(())
}

pub fn read_block_text(conn: &Connection, block: &Id) -> Result<String> {
    let mut bytes = Vec::new();
    write_block_text(conn, block, &mut bytes)?;
    Ok(String::from_utf8(bytes)?)
}

fn boundary(tx: &Transaction<'_>, piece: &Piece, offset: i64) -> Result<()> {
    if offset == 0 || offset == piece.len {
        return Ok(());
    }
    let byte: Vec<u8> = tx.query_row(
        "SELECT substr(data,?,1) FROM text_chunks WHERE chunk_id=?",
        params![piece.start + offset + 1, piece.chunk],
        |r| r.get(0),
    )?;
    ensure!(
        byte.len() == 1 && byte[0] & 0xc0 != 0x80,
        "text edit divides a UTF-8 character"
    );
    Ok(())
}

/// Offsets address UTF-8 bytes of the logical block, excluding all storage chunk boundaries.
pub fn splice_block_text(
    tx: &Transaction<'_>,
    block: &Id,
    start: u64,
    removed: u64,
    inserted: &str,
) -> Result<()> {
    ensure_block(tx, block)?;
    let start = i64::try_from(start)?;
    let end = start
        .checked_add(i64::try_from(removed)?)
        .context("edit offset overflow")?;
    let mut q=tx.prepare("SELECT piece_key,chunk_id,start_byte,byte_len FROM text_pieces WHERE block_id=? ORDER BY piece_key")?;
    let rows = q.query_map([block], |r| {
        Ok(Piece {
            key: r.get(0)?,
            chunk: r.get(1)?,
            start: r.get(2)?,
            len: r.get(3)?,
        })
    })?;
    let mut pos = 0i64;
    let mut before = None;
    let mut after = None;
    let mut first = None;
    let mut last = None;
    let mut prefix = None;
    let mut suffix = None;
    for row in rows {
        let p = row?;
        let next = pos.checked_add(p.len).context("block length overflow")?;
        if next <= start {
            before = Some(p.key);
        } else if pos >= end {
            after.get_or_insert(p.key);
        } else {
            first.get_or_insert(p.key);
            last = Some(p.key);
            if start > pos {
                boundary(tx, &p, start - pos)?;
                prefix = Some(Piece {
                    len: start - pos,
                    ..p.clone()
                });
            }
            if end < next {
                boundary(tx, &p, end - pos)?;
                suffix = Some(Piece {
                    start: p.start + (end - pos),
                    len: next - end,
                    ..p
                });
            }
        }
        pos = next;
    }
    drop(q);
    ensure!(end <= pos, "text edit exceeds block length");
    if removed == 0 && inserted.is_empty() {
        return Ok(());
    }
    if let (Some(a), Some(b)) = (first, last) {
        tx.execute(
            "DELETE FROM text_pieces WHERE block_id=? AND piece_key BETWEEN ? AND ?",
            params![block, a, b],
        )?;
    }
    let mut additions: Vec<Piece> = prefix.into_iter().collect();
    let mut text = inserted;
    while !text.is_empty() {
        let mut end = text.len().min(CHUNK);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        additions.push(chunk(tx, &text[..end])?);
        text = &text[end..];
    }
    additions.extend(suffix);
    if !additions.is_empty() {
        let divisions = i64::try_from(additions.len())?
            .checked_add(1)
            .context("too many pieces")?;
        let left = before.unwrap_or(0);
        let right = after.unwrap_or(i64::MAX);
        let gap = (right - left) / divisions;
        if gap > 0 {
            let step = gap.min(KEY_STEP);
            for (i, p) in additions.iter().enumerate() {
                store_piece(tx, block, left + step * (i as i64 + 1), p)?;
            }
        } else {
            // Highly repetitive edits may exhaust the space between adjacent order keys.
            // Re-key descriptors only; each text chunk remains immutable.
            let mut q=tx.prepare("SELECT piece_key,chunk_id,start_byte,byte_len FROM text_pieces WHERE block_id=? ORDER BY piece_key")?;
            let mut parts = q
                .query_map([block], |r| {
                    Ok(Piece {
                        key: r.get(0)?,
                        chunk: r.get(1)?,
                        start: r.get(2)?,
                        len: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let at = parts.partition_point(|p| p.key <= left);
            parts.splice(at..at, additions);
            tx.execute("DELETE FROM text_pieces WHERE block_id=?", [block])?;
            for (i, p) in parts.iter().enumerate() {
                let key = (i as i64 + 1)
                    .checked_mul(KEY_STEP)
                    .context("too many text pieces")?;
                store_piece(tx, block, key, p)?;
            }
        }
    }
    Ok(())
}
