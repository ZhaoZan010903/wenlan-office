//! Shared strings can have both protected and editable worksheet consumers.
//! Keep a fixed-width index on disk, split an entry only when those uses diverge.
use super::sheet;
use crate::{
    opc::{Package, Parts, invalid},
    preserve::{
        wire,
        xml::{self, Edit},
    },
};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
};

const SLOT: u64 = 25;
const EDITABLE: u8 = 1;
const PROTECTED: u8 = 2;
#[derive(Default, Clone, Copy)]
struct Record {
    at: u64,
    len: u64,
    split: u64,
    flags: u8,
}
pub(super) struct Shared {
    index: File,
    values: File,
    count: u64,
}
impl Shared {
    pub fn read<R: Read + Seek>(
        pkg: &mut Package<R>,
        part: Option<&str>,
        needle: &str,
    ) -> io::Result<Self> {
        let mut table = Self {
            index: tempfile::tempfile()?,
            values: tempfile::tempfile()?,
            count: 0,
        };
        if let Some(part) = part {
            let mut at = 0u64;
            sheet::strings(pkg.part(part)?, |_, _, group| {
                // Empty slots take fixed disk space; no heap entry per item.
                let matched = group.text.contains(needle);
                let length = if matched { group.text.len() as u64 } else { 0 };
                if matched {
                    table.values.write_all(group.text.as_bytes())?
                }
                table.index.write_all(&at.to_le_bytes())?;
                table.index.write_all(&length.to_le_bytes())?;
                table.index.write_all(&[0; 9])?;
                table.count += 1;
                at += length;
                Ok(())
            })?;
        }
        Ok(table)
    }
    fn record(&mut self, id: u64) -> io::Result<Record> {
        if id >= self.count {
            return Err(invalid("shared string index outside original table"));
        }
        self.index.seek(SeekFrom::Start(id * SLOT))?;
        let mut b = [0; 25];
        self.index.read_exact(&mut b)?;
        Ok(Record {
            at: u64::from_le_bytes(
                b[..8]
                    .try_into()
                    .map_err(|_| invalid("invalid shared string index record"))?,
            ),
            len: u64::from_le_bytes(
                b[8..16]
                    .try_into()
                    .map_err(|_| invalid("invalid shared string index record"))?,
            ),
            split: u64::from_le_bytes(
                b[16..24]
                    .try_into()
                    .map_err(|_| invalid("invalid shared string index record"))?,
            ),
            flags: b[24],
        })
    }
    pub fn occurrence(&mut self, id: u64, allowed: bool) -> io::Result<Option<String>> {
        let r = self.record(id)?;
        if r.len == 0 {
            return Ok(None);
        }
        let flags = r.flags | if allowed { EDITABLE } else { PROTECTED };
        if flags != r.flags {
            self.index.seek(SeekFrom::Start(id * SLOT + 24))?;
            self.index.write_all(&[flags])?
        }
        if !allowed {
            return Ok(None);
        }
        self.values.seek(SeekFrom::Start(r.at))?;
        let mut bytes = vec![0; usize::try_from(r.len).map_err(invalid)?];
        self.values.read_exact(&mut bytes)?;
        Ok(Some(String::from_utf8(bytes).map_err(invalid)?))
    }
    pub fn split_index(&mut self, id: u64) -> io::Result<Option<u64>> {
        let n = self.record(id)?.split;
        Ok((n != 0).then_some(n))
    }
    pub fn rewrite<R: Read + Seek>(
        &mut self,
        pkg: &mut Package<R>,
        part: &str,
        needle: &str,
        new: &str,
        parts: &mut Parts,
    ) -> io::Result<bool> {
        let mut edits = Vec::new();
        let mut splits = Vec::new();
        let budget = pkg.limits().max_part_bytes;
        let mut size = 0;
        let root = sheet::strings(pkg.part(part)?, |id, n, group| {
            let r = self.record(id)?;
            if r.flags & EDITABLE == 0 {
                return Ok(());
            }
            check_string_len(&group.text, needle, new)?;
            let delta = group.edits(needle, new, budget)?;
            if r.flags & PROTECTED != 0 {
                let split = self.count + splits.len() as u64;
                self.index.seek(SeekFrom::Start(id * SLOT + 16))?;
                self.index.write_all(&split.to_le_bytes())?;
                let mut checked = Vec::new();
                super::extend_edits(&mut checked, delta, &mut size, budget)?;
                splits.push((n.head.start..n.end, checked));
            } else {
                super::extend_edits(&mut edits, delta, &mut size, budget)?
            }
            Ok(())
        })?;
        if !splits.is_empty() {
            // Stage the decoded original once; cloned fragments retain prefixes,
            // inherited namespaces, rich-run properties and any unknown XML.
            let mut source = tempfile::tempfile()?;
            io::copy(&mut wire::decoded(pkg.part(part)?)?.1, &mut source)?;
            let mut appended = Vec::new();
            let new_count = root.count + splits.len() as u64;
            for (span, mut delta) in splits {
                let mut at = span.start;
                source.seek(SeekFrom::Start(at as u64))?;
                delta.sort_by_key(|e| (e.range.start, e.range.end));
                let mut push = |src: &mut dyn Read, length: usize| -> io::Result<()> {
                    if length as u64 > budget.saturating_sub(appended.len() as u64) {
                        return Err(invalid("split shared strings exceed budget"));
                    }
                    if io::copy(&mut src.take(length as u64), &mut appended)? != length as u64 {
                        return Err(invalid("truncated shared string XML"));
                    }
                    Ok(())
                };
                for e in delta {
                    push(&mut source, e.range.start - at)?;
                    push(&mut e.data.as_bytes(), e.data.len())?;
                    source.seek(SeekFrom::Start(e.range.end as u64))?;
                    at = e.range.end;
                }
                push(&mut source, span.end - at)?;
            }
            edits.push(Edit {
                range: root.end_items..root.end_items,
                data: String::from_utf8(appended).map_err(invalid)?,
            });
            if root.unique_attr {
                edits.push(Edit {
                    range: root.head,
                    data: xml::tag_edit(
                        root.raw.as_bytes(),
                        &[("uniqueCount", Some(&new_count.to_string()))],
                    )?,
                })
            }
        }
        if edits.is_empty() {
            return Ok(false);
        }
        parts.stream(part, |out| xml::emit(edits, pkg.part(part)?, out))?;
        Ok(true)
    }
}
pub(super) fn check_string_len(old: &str, needle: &str, new: &str) -> io::Result<()> {
    // XML cannot represent an Excel cell longer than 32,767 UTF-16 units.
    let n = old.matches(needle).count();
    let len = old.encode_utf16().count() - n * needle.encode_utf16().count();
    if len
        .checked_add(
            n.checked_mul(new.encode_utf16().count())
                .ok_or_else(|| invalid("cell length overflow"))?,
        )
        .is_none_or(|v| v > 32767)
    {
        return Err(invalid("replacement exceeds Excel cell text limit"));
    }
    Ok(())
}
