//! Validate the module table and MODULEOFFSETs in the decompressed VBA/dir.
use super::{decode, encoding, invalid};
use std::io;

pub(super) struct Descriptor {
    pub name: String,
    pub stream: String,
    pub offset: u32,
    pub kind: String,
}
struct Record<'a> {
    id: u16,
    data: &'a [u8],
}
fn record<'a>(bytes: &'a [u8], pos: &mut usize) -> io::Result<Record<'a>> {
    let header_end = pos
        .checked_add(6)
        .ok_or_else(|| invalid("VBA directory overflow"))?;
    let h = bytes
        .get(*pos..header_end)
        .ok_or_else(|| invalid("short VBA directory record"))?;
    let size = u32::from_le_bytes([h[2], h[3], h[4], h[5]]) as usize;
    let end = header_end
        .checked_add(size)
        .ok_or_else(|| invalid("VBA directory overflow"))?;
    let data = bytes
        .get(header_end..end)
        .ok_or_else(|| invalid("truncated VBA directory"))?;
    *pos = end;
    Ok(Record {
        id: u16::from_le_bytes([h[0], h[1]]),
        data,
    })
}
fn utf16(b: &[u8]) -> io::Result<String> {
    if b.len() % 2 != 0 {
        return Err(invalid("odd VBA Unicode name"));
    }
    String::from_utf16(
        &b.chunks_exact(2)
            .map(|w| u16::from_le_bytes([w[0], w[1]]))
            .collect::<Vec<_>>(),
    )
    .map_err(|_| invalid("invalid VBA Unicode name"))
}
fn suffix(b: &[u8], enc: &'static encoding_rs::Encoding) -> io::Result<Vec<Descriptor>> {
    let mut pos = 0;
    let header = record(b, &mut pos)?;
    let count = u16::from_le_bytes(
        header
            .data
            .try_into()
            .map_err(|_| invalid("invalid module count"))?,
    );
    if count > 4096 {
        return Err(invalid("too many VBA modules"));
    }
    let cookie = record(b, &mut pos)?;
    if cookie.id != 0x13 || cookie.data.len() != 2 {
        return Err(invalid("invalid project cookie"));
    }
    let mut modules = Vec::new();
    for _ in 0..count {
        let first = record(b, &mut pos)?;
        if first.id != 0x19 {
            return Err(invalid("VBA module lacks MODULENAME"));
        }
        let mut name = decode(first.data, enc)?;
        let mut stream = None;
        let mut offset = None;
        let mut kind = None;
        let mut mask = std::collections::BTreeSet::new();
        loop {
            let r = record(b, &mut pos)?;
            if !mask.insert(r.id) {
                return Err(invalid("duplicate VBA module directory field"));
            }
            match r.id {
                0x47 if !r.data.is_empty() => name = utf16(r.data)?,
                0x1a => stream = Some(decode(r.data, enc)?),
                0x32 if !r.data.is_empty() => stream = Some(utf16(r.data)?),
                0x31 => {
                    offset = Some(u32::from_le_bytes(
                        r.data
                            .try_into()
                            .map_err(|_| invalid("invalid MODULEOFFSET"))?,
                    ))
                }
                0x21 | 0x22 if r.data.is_empty() => {
                    kind = Some(if r.id == 0x21 { "Module" } else { "Class" }.to_owned())
                }
                0x2b if r.data.is_empty() => break,
                0x1c | 0x48 | 0x1e | 0x2c | 0x25 | 0x28 | 0x47 | 0x32 => (),
                _ => return Err(invalid("unrecognized VBA module directory record")),
            }
        }
        let stream = stream.ok_or_else(|| invalid("VBA module has no stream"))?;
        if name.is_empty()
            || stream.is_empty()
            || stream == "."
            || stream == ".."
            || stream.contains(['\\', '/', '\0', ':'])
        {
            return Err(invalid("invalid module stream name"));
        }
        modules.push(Descriptor {
            name,
            stream,
            offset: offset.ok_or_else(|| invalid("missing MODULEOFFSET"))?,
            kind: kind.ok_or_else(|| invalid("missing MODULETYPE"))?,
        });
    }
    let end = record(b, &mut pos)?;
    if end.id != 0x10 || !end.data.is_empty() || pos != b.len() {
        return Err(invalid("invalid VBA project terminator"));
    }
    Ok(modules)
}
pub(super) fn modules(bytes: &[u8]) -> io::Result<(u16, Vec<Descriptor>)> {
    let mut p = 0;
    let mut cp = 0;
    for id in [1, 2, 0x14, 3] {
        let mut r = record(bytes, &mut p)?;
        if r.id == 0x4a && id == 2 {
            r = record(bytes, &mut p)?
        }
        if r.id != id || r.data.len() != if id == 3 { 2 } else { 4 } {
            return Err(invalid("invalid VBA project header"));
        }
        if id == 3 {
            cp = u16::from_le_bytes([r.data[0], r.data[1]])
        }
    }
    let enc = encoding(cp)?;
    // Reference records have several layouts. Accept only an unambiguous, fully
    // typed PROJECTMODULES suffix terminating exactly at the directory end.
    let header = [0x0f, 0, 2, 0, 0, 0];
    let cookie = [0x13, 0, 2, 0, 0, 0];
    let mut candidates = 0;
    let mut found = None;
    for (idx, w) in bytes[p..].windows(14).enumerate() {
        if w[..6] != header || w[8..] != cookie {
            continue;
        }
        candidates += 1;
        if candidates > 8 {
            return Err(invalid("ambiguous VBA module headers"));
        }
        if let Ok(result) = suffix(&bytes[p + idx..], enc) {
            if found.replace(result).is_some() {
                return Err(invalid("ambiguous VBA module directory"));
            }
        }
    }
    found
        .map(|v| (cp, v))
        .ok_or_else(|| invalid("invalid VBA project modules"))
}
