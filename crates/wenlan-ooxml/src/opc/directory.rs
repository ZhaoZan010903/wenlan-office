//! Bound the central directory before asking the ZIP decoder to allocate its index.
use super::{Limits, invalid};
use std::io::{self, Read, Seek, SeekFrom};
fn u16_at(s: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([s[i], s[i + 1]])
}
fn u32_at(s: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(s[i..i + 4].try_into().expect("fixed-width header"))
}
fn u64_at(s: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(s[i..i + 8].try_into().expect("fixed-width header"))
}
pub(super) fn preflight(
    f: &mut (impl Read + Seek),
    length: u64,
    limits: Limits,
) -> io::Result<usize> {
    let mut first = [0; 4];
    f.rewind()?;
    f.read_exact(&mut first)?;
    if first != *b"PK\x03\x04" {
        return Err(invalid("expected a ZIP local header at offset zero"));
    }
    let tail_size = length.min(22 + 65535) as usize;
    if tail_size < 22 {
        return Err(invalid("truncated ZIP footer"));
    }
    f.seek(SeekFrom::Start(length - tail_size as u64))?;
    let mut buf = vec![0; tail_size];
    f.read_exact(&mut buf)?;
    let i = (0..=tail_size - 22)
        .rev()
        .find(|&i| {
            &buf[i..i + 4] == b"PK\x05\x06"
                && i + 22 + usize::from(u16_at(&buf, i + 20)) == tail_size
        })
        .ok_or_else(|| invalid("invalid ZIP footer"))?;
    let tail = &buf[i..];
    let offset = length - tail_size as u64 + i as u64;
    if u16_at(tail, 4) != 0 || u16_at(tail, 6) != 0 || u16_at(tail, 8) != u16_at(tail, 10) {
        return Err(invalid("multi-volume ZIP unsupported"));
    }
    let (count, size, start) = if u16_at(tail, 10) == u16::MAX
        || u32_at(tail, 12) == u32::MAX
        || u32_at(tail, 16) == u32::MAX
    {
        let loc_offset = offset
            .checked_sub(20)
            .ok_or_else(|| invalid("missing ZIP64 locator"))?;
        f.seek(SeekFrom::Start(loc_offset))?;
        let mut loc = [0; 20];
        f.read_exact(&mut loc)?;
        if &loc[..4] != b"PK\x06\x07" || u32_at(&loc, 4) != 0 || u32_at(&loc, 16) != 1 {
            return Err(invalid("invalid ZIP64 locator"));
        }
        f.seek(SeekFrom::Start(u64_at(&loc, 8)))?;
        let mut header = [0; 56];
        f.read_exact(&mut header)?;
        if &header[..4] != b"PK\x06\x06"
            || u32_at(&header, 16) != 0
            || u32_at(&header, 20) != 0
            || u64_at(&header, 24) != u64_at(&header, 32)
        {
            return Err(invalid("invalid ZIP64 header"));
        }
        (
            u64_at(&header, 32),
            u64_at(&header, 40),
            u64_at(&header, 48),
        )
    } else {
        (
            u64::from(u16_at(tail, 10)),
            u64::from(u32_at(tail, 12)),
            u64::from(u32_at(tail, 16)),
        )
    };
    if count == 0
        || count > limits.max_parts as u64
        || size > limits.max_directory_bytes
        || start.checked_add(size).is_none_or(|end| end > offset)
        || size < count.saturating_mul(46)
    {
        return Err(invalid("central directory exceeds package budget"));
    }
    f.rewind()?;
    Ok(count as usize)
}
