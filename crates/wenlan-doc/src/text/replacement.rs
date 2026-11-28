//! Literal replacements use a disk cursor over match offsets. Unchanged leaves remain
//! shared; adjacent fragments in modified regions are packed into fresh snapshot pages.
use super::{
    Error, Result, TextDocument, TextEncoding, check, codec, project, snap_bookmarks, tree,
};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, Write},
    sync::{Arc, Mutex, atomic::AtomicBool},
};

struct Builder {
    output: File,
    source: Arc<tree::Source>,
    offset: u64,
    encoding: TextEncoding,
    buffer: Vec<u8>,
    root: tree::Tree,
}
impl Builder {
    fn new() -> Result<Self> {
        let output = tempfile::tempfile()?;
        let source = Arc::new(tree::Source::Snapshot(Mutex::new(output.try_clone()?)));
        Ok(Self {
            output,
            source,
            offset: 0,
            encoding: TextEncoding::Utf8,
            buffer: Vec::with_capacity(tree::BLOCK),
            root: None,
        })
    }
    fn flush(&mut self, all: bool) -> Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let n = codec::complete(&self.buffer, self.encoding, all)?;
        let chunk = &self.buffer[..n];
        self.output.write_all(chunk)?;
        let leaf = tree::bytes(self.source.clone(), self.offset, chunk, self.encoding)?;
        self.root = tree::join(self.root.take(), leaf);
        self.offset += n as u64;
        self.buffer.copy_within(n.., 0);
        self.buffer.truncate(self.buffer.len() - n);
        Ok(())
    }
    fn keep(&mut self, node: tree::Tree) -> Result<()> {
        self.flush(true)?;
        self.root = tree::join(self.root.take(), node);
        Ok(())
    }
    fn append(&mut self, mut bytes: &[u8], enc: TextEncoding) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.encoding != enc {
            self.flush(true)?;
            self.encoding = enc;
        }
        // Adjacent terminators from two separate fragments remain two logical breaks.
        let (cr, lf): (&[u8], &[u8]) = match enc {
            TextEncoding::Utf16Le => (&[13, 0], &[10, 0]),
            TextEncoding::Utf16Be => (&[0, 13], &[0, 10]),
            _ => (&[13], &[10]),
        };
        if self.buffer.ends_with(cr) && bytes.starts_with(lf) {
            self.flush(true)?;
        }
        while !bytes.is_empty() {
            let n = (tree::BLOCK - self.buffer.len()).min(bytes.len());
            self.buffer.extend_from_slice(&bytes[..n]);
            bytes = &bytes[n..];
            if self.buffer.len() == tree::BLOCK {
                self.flush(false)?;
            }
        }
        Ok(())
    }
}
impl TextDocument {
    pub fn replace_all(&mut self, needle: &str, value: &str, token: &AtomicBool) -> Result<usize> {
        self.replace_options(needle, value, true, false, token, |_| {})
    }
    pub fn replace_options(
        &mut self,
        needle: &str,
        value: &str,
        case_sensitive: bool,
        regex: bool,
        token: &AtomicBool,
        progress: impl FnMut(usize),
    ) -> Result<usize> {
        let mut positions = tempfile::tempfile()?;
        let physical = project(value, self.state.preferred);
        let new_len = tree::normalized(value).len();
        let mut marks = self.state.marks.iter().copied().peekable();
        let mut mapped = BTreeSet::new();
        let (mut old_pos, mut new_pos) = (0, 0usize);
        let count = {
            let mut offsets = BufWriter::new(&mut positions);
            let count =
                self.search_options(needle, case_sensitive, regex, token, progress, |r| {
                    offsets.write_all(&(r.start as u64).to_le_bytes())?;
                    offsets.write_all(&(r.end as u64).to_le_bytes())?;
                    while marks.peek().is_some_and(|p| *p < r.start) {
                        if let Some(p) = marks.next() {
                            mapped.insert(new_pos + p - old_pos);
                        }
                    }
                    new_pos += r.start - old_pos;
                    while marks.peek().is_some_and(|p| *p < r.end) {
                        marks.next();
                        mapped.insert(new_pos);
                    }
                    new_pos += new_len;
                    old_pos = r.end;
                    Ok(true)
                })?;
            offsets.flush()?;
            count
        };
        if count == 0 {
            return Ok(0);
        }
        mapped.extend(marks.map(|p| new_pos + p - old_pos));
        positions.rewind()?;
        let mut offsets = BufReader::new(positions);
        let mut remaining = count;
        let mut next = || -> Result<Option<std::ops::Range<usize>>> {
            if remaining == 0 {
                return Ok(None);
            }
            remaining -= 1;
            let mut b = [0; 8];
            offsets.read_exact(&mut b)?;
            let i = usize::try_from(u64::from_le_bytes(b)).map_err(|_| Error::Offset)?;
            offsets.read_exact(&mut b)?;
            let end = usize::try_from(u64::from_le_bytes(b)).map_err(|_| Error::Offset)?;
            Ok(Some(i..end))
        };
        let mut active = next()?;
        let mut base = 0;
        let mut builder = Builder::new()?;
        // A new Unicode edit may be unrepresentable in the selected output encoding.
        // Keep the edit available, and let strict save or explicit conversion diagnose it.
        let (replacement, enc) = match codec::encode(&physical, self.state.encoding) {
            Ok(b) => (b, self.state.encoding),
            Err(Error::Unencodable(..)) => (physical.as_bytes().into(), TextEncoding::Utf8),
            Err(e) => return Err(e),
        };
        tree::leaves(&self.state.root, &mut |node, piece| {
            check(token)?;
            let end = base + node.stats.units;
            if active.as_ref().is_none_or(|r| r.start >= end) {
                builder.keep(Some(node.clone()))?;
                base = end;
                return Ok(());
            }
            let raw = piece.raw()?;
            let boundaries = piece.boundaries(&raw)?;
            let copy = |b: &mut Builder, from: usize, to: usize| -> Result<()> {
                if from == to {
                    return Ok(());
                }
                if let Some(encoding) = piece.encoding() {
                    let a = boundaries[from - base];
                    let z = boundaries[to - base];
                    b.append(raw.get(a..z).ok_or(Error::Offset)?, encoding)
                } else {
                    b.keep(Some(node.clone()))
                }
            };
            let mut cursor = base;
            while let Some(r) = &active {
                if r.start >= end {
                    break;
                }
                if r.start >= base {
                    copy(&mut builder, cursor, r.start)?;
                    builder.append(&replacement, enc)?
                }
                cursor = r.end.min(end);
                if r.end > end {
                    break;
                }
                active = next()?;
            }
            copy(&mut builder, cursor, end)?;
            base = end;
            Ok(())
        })?;
        if let Some(r) = active
            && r.is_empty()
            && r.end == self.len_utf16()
        {
            builder.append(&replacement, enc)?;
        }
        builder.flush(true)?;
        let mut state = self.state.clone();
        state.root = builder.root;
        state.marks = mapped;
        snap_bookmarks(&mut state)?;
        check(token)?;
        self.publish(state);
        Ok(count)
    }
}
