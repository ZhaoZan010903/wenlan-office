//! Immutable source pieces with a persistent AVL index. Editor offsets count UTF-16
//! code units in a logical LF projection. Original byte offsets stay on source pieces.
mod codec;
mod commands;
mod replacement;
mod tree;

use TextEncoding::{Gb18030, Gbk, Utf8};
pub use codec::{Detection, EncodingPreview, detect};
pub use commands::LineCommand;
use std::{
    collections::BTreeSet,
    fmt,
    io::{self, Read, Seek, SeekFrom, Write},
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tree::{BLOCK, Piece, Source, Tree, stats};
pub use wenlan_model::files::{LineEnding, TextEncoding, TextFormat};

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    EncodingChoice(Detection),
    InvalidEncoding(TextEncoding),
    Unencodable(TextEncoding, char),
    UnpairedSurrogate(u16),
    Bom,
    Offset,
    Cancelled,
    Snapshot,
    EmptyNeedle,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::EncodingChoice(d) => write!(f, "select an encoding from {:?}", d.candidates),
            Self::InvalidEncoding(e) => write!(f, "invalid {e:?} sequence"),
            Self::Unencodable(e, c) => write!(f, "{e:?} cannot round-trip U+{:04X}", *c as u32),
            Self::UnpairedSurrogate(u) => write!(f, "unpaired UTF-16 surrogate U+{u:04X}"),
            Self::Bom => f.write_str("encoding has no BOM"),
            Self::Offset => f.write_str("text position out of range"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Snapshot => f.write_str("snapshot lock unavailable"),
            Self::EmptyNeedle => f.write_str("empty search string"),
        }
    }
}
impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Clone)]
struct State {
    root: Tree,
    encoding: TextEncoding,
    bom: bool,
    preferred: LineEnding,
    force: Option<LineEnding>,
    marks: BTreeSet<usize>,
}
pub struct TextDocument {
    state: State,
    undo: Vec<State>,
    redo: Vec<State>,
}

fn eol(e: LineEnding) -> &'static str {
    match e {
        LineEnding::Lf => "\n",
        LineEnding::Cr => "\r",
        LineEnding::CrLf => "\r\n",
    }
}
fn check(token: &AtomicBool) -> Result<()> {
    if token.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn project(s: &str, ending: LineEnding) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                it.next_if_eq(&'\n');
                out.push_str(eol(ending))
            }
            '\n' => out.push_str(eol(ending)),
            _ => out.push(c),
        }
    }
    out
}
fn memory_tree(raw: Vec<u8>, enc: TextEncoding) -> Result<Tree> {
    let source = Arc::new(Source::Memory(raw.into_boxed_slice()));
    let Source::Memory(b) = source.as_ref() else {
        return Err(Error::Snapshot);
    };
    let mut start = 0;
    let mut root = None;
    while start < b.len() {
        let end = (start + BLOCK).min(b.len());
        let len = codec::complete(&b[start..end], enc, end == b.len())?;
        root = tree::join(
            root,
            tree::bytes(source.clone(), start as u64, &b[start..start + len], enc)?,
        );
        start += len;
    }
    Ok(root)
}
fn inserted(units: &[u16], ending: LineEnding) -> Result<Tree> {
    // Ill-formed UTF-16 can occur in a multi-range input transaction. Keep such units
    // editable, while refusing to encode the result until its surrogate pairs are valid.
    let mut root = None;
    let mut text = String::new();
    for item in char::decode_utf16(units.iter().copied()) {
        match item {
            Ok(c) => text.push(c),
            Err(e) => {
                root = tree::join(
                    root,
                    memory_tree(project(&text, ending).into_bytes(), Utf8)?,
                );
                text.clear();
                root = tree::join(root, tree::unit(e.unpaired_surrogate()));
            }
        }
    }
    Ok(tree::join(
        root,
        memory_tree(project(&text, ending).into_bytes(), Utf8)?,
    ))
}
fn subslice(t: &Tree, range: Range<usize>) -> Result<Tree> {
    if range.start > range.end {
        return Err(Error::Offset);
    }
    let (left, _) = tree::split(t, range.end)?;
    Ok(tree::split(&left, range.start)?.1)
}
fn replace(s: &mut State, range: Range<usize>, edit: Tree) -> Result<()> {
    if range.start > range.end {
        return Err(Error::Offset);
    }
    let (before, tail) = tree::split(&s.root, range.start)?;
    let (_, after) = tree::split(&tail, range.len())?;
    let len = stats(&edit).units;
    s.marks = s
        .marks
        .iter()
        .map(|&m| {
            if m < range.start {
                m
            } else if m >= range.end {
                m - range.len() + len
            } else {
                range.start
            }
        })
        .collect();
    s.root = tree::join(tree::join(before, edit), after);
    snap_bookmarks(s)
}
fn snap_bookmarks(s: &mut State) -> Result<()> {
    s.marks = s
        .marks
        .iter()
        .map(|&m| tree::line_start(&s.root, tree::line_at(&s.root, m)?))
        .collect::<Result<_>>()?;
    Ok(())
}
fn index_snapshot(
    backing: &Arc<Source>,
    mut offset: u64,
    size: u64,
    encoding: TextEncoding,
) -> Result<Tree> {
    let mut root = None;
    while offset < size {
        let count = (size - offset).min(BLOCK as u64) as usize;
        let raw = backing.bytes(offset, count)?;
        let len = codec::complete(&raw, encoding, offset + count as u64 == size)?;
        root = tree::join(
            root,
            tree::bytes(backing.clone(), offset, &raw[..len], encoding)?,
        );
        offset += len as u64;
    }
    Ok(root)
}
impl TextDocument {
    /// Opens a snapshot. An ambiguous preview returns EncodingChoice before creating it.
    pub fn open(source: &mut (impl Read + Seek), choice: Option<TextEncoding>) -> Result<Self> {
        let size = source.seek(SeekFrom::End(0))?;
        source.rewind()?;
        let mut sample = vec![0; size.min(65536) as usize];
        source.read_exact(&mut sample)?;
        let mut detection = detect(&sample);
        let mut encoding = if detection.bom {
            detection.candidates[0]
        } else if let Some(enc) = choice {
            enc
        } else if let [enc] = detection.candidates[..] {
            enc
        } else {
            return Err(Error::EncodingChoice(detection));
        };
        let bom = detection.bom;
        source.rewind()?;
        let backing = if size <= 1024 * 1024 {
            let mut bytes = vec![0; size as usize];
            source.read_exact(&mut bytes)?;
            Source::Memory(bytes.into_boxed_slice())
        } else {
            let mut file = tempfile::tempfile()?;
            if io::copy(&mut source.take(size), &mut file)? != size {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            Source::Snapshot(Mutex::new(file))
        };
        let backing = Arc::new(backing);
        let offset = if bom {
            codec::bom(encoding).len() as u64
        } else {
            0
        };
        let root = match index_snapshot(&backing, offset, size, encoding) {
            Ok(root) => root,
            Err(Error::InvalidEncoding(_)) if encoding == Utf8 && choice.is_none() && !bom => {
                // A long ASCII prefix may hide a legacy encoding beyond the preview.
                match index_snapshot(&backing, 0, size, Gbk) {
                    Ok(_) => {
                        detection.candidates = vec![Gbk, Gb18030];
                        return Err(Error::EncodingChoice(detection));
                    }
                    Err(Error::InvalidEncoding(_)) => {
                        encoding = Gb18030;
                        index_snapshot(&backing, 0, size, encoding)?
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        let counts = stats(&root).eols;
        let preferred = if counts[1] > 0 && counts[1] >= counts[0] && counts[1] >= counts[2] {
            LineEnding::CrLf
        } else if counts[2] > counts[0] {
            LineEnding::Cr
        } else {
            LineEnding::Lf
        };
        Ok(Self {
            state: State {
                root,
                encoding,
                bom,
                preferred,
                force: None,
                marks: BTreeSet::new(),
            },
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }
    pub fn format(&self) -> TextFormat {
        let st = stats(&self.state.root);
        TextFormat {
            encoding: self.state.encoding,
            bom: self.state.bom,
            preferred_ending: self.state.preferred,
            mixed_endings: self.state.force.is_none()
                && st.eols.iter().filter(|n| **n > 0).count() > 1,
            trailing_newline: st.trailing,
        }
    }
    pub fn has_original_encoding_aliases(&self) -> bool {
        stats(&self.state.root).alias
    }
    pub fn len_utf16(&self) -> usize {
        stats(&self.state.root).units
    }
    pub fn len_utf8(&self) -> usize {
        stats(&self.state.root).utf8
    }
    pub fn piece_bytes(&self) -> u64 {
        stats(&self.state.root).bytes
    }
    pub fn piece_count(&self) -> usize {
        stats(&self.state.root).pieces
    }
    pub fn line_count(&self) -> usize {
        stats(&self.state.root).breaks() + 1
    }

    /// Background readers share persistent leaves and their immutable file snapshot.
    pub fn snapshot(&self) -> Self {
        Self {
            state: self.state.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// Publish a completed transformation as one undo step after the caller's revision check.
    pub fn adopt_snapshot(&mut self, next: Self) {
        self.undo
            .push(std::mem::replace(&mut self.state, next.state));
        self.redo.clear();
    }

    pub fn line_at_utf16(&self, at: usize) -> Result<usize> {
        if at > self.len_utf16() {
            return Err(Error::Offset);
        }
        tree::line_at(&self.state.root, at)
    }
    pub fn utf8_offset(&self, utf16: usize) -> Result<usize> {
        Ok(stats(&tree::split(&self.state.root, utf16)?.0).utf8)
    }
    pub fn utf16_offset(&self, utf8: usize) -> Result<usize> {
        if utf8 > self.len_utf8() {
            return Err(Error::Offset);
        }
        let (mut l, mut r) = (0, self.len_utf16());
        while l < r {
            let mid = l + (r - l) / 2;
            if self.utf8_offset(mid)? < utf8 {
                l = mid + 1
            } else {
                r = mid
            }
        }
        if self.utf8_offset(l)? == utf8 {
            Ok(l)
        } else {
            Err(Error::Offset)
        }
    }
    /// Zero-based line index, excluding its terminator.
    pub fn line_range(&self, line: usize) -> Result<Range<usize>> {
        let start = tree::line_start(&self.state.root, line)?;
        let end = if line + 1 == self.line_count() {
            self.len_utf16()
        } else {
            tree::line_start(&self.state.root, line + 1)? - 1
        };
        Ok(start..end)
    }
    pub fn line_ending(&self, line: usize) -> Result<Option<LineEnding>> {
        let at = self.line_range(line)?.end;
        if at == self.len_utf16() {
            return Ok(None);
        }
        if let Some(e) = self.state.force {
            return Ok(Some(e));
        }
        let segment = subslice(&self.state.root, at..at + 1)?;
        match stats(&segment).eols {
            [1, 0, 0] => Ok(Some(LineEnding::Lf)),
            [0, 1, 0] => Ok(Some(LineEnding::CrLf)),
            [0, 0, 1] => Ok(Some(LineEnding::Cr)),
            _ => Err(Error::Offset),
        }
    }
    pub fn slice_utf16(&self, range: Range<usize>) -> Result<Vec<u16>> {
        let mut out = Vec::new();
        tree::visit(&self.state.root, range, &mut |p, r| {
            out.extend_from_slice(&p.view()?[r]);
            Ok(())
        })?;
        Ok(out)
    }
    pub fn viewport(&self, first_line: usize, count: usize) -> Result<String> {
        let start = tree::line_start(&self.state.root, first_line)?;
        let end = if first_line.saturating_add(count) >= self.line_count() {
            self.len_utf16()
        } else {
            tree::line_start(&self.state.root, first_line + count)?
        };
        Ok(String::from_utf16_lossy(&self.slice_utf16(start..end)?))
    }
    fn publish(&mut self, next: State) {
        self.undo.push(std::mem::replace(&mut self.state, next));
        self.redo.clear();
    }
    /// Sequential edits in one undo group. All offsets refer to the preceding edit's result.
    pub fn edit_group(&mut self, edits: &[(Range<usize>, &[u16])]) -> Result<()> {
        if edits.is_empty() {
            return Ok(());
        }
        let mut next = self.state.clone();
        for (range, units) in edits {
            let part = inserted(units, next.preferred)?;
            replace(&mut next, range.clone(), part)?
        }
        self.publish(next);
        Ok(())
    }
    /// A simultaneous multi-cursor transaction uses positions in the unmodified document.
    pub fn edit_ranges(&mut self, edits: &[(Range<usize>, &[u16])]) -> Result<()> {
        if edits.windows(2).any(|v| v[0].0.end > v[1].0.start) {
            return Err(Error::Offset);
        }
        self.edit_group(&edits.iter().rev().cloned().collect::<Vec<_>>())
    }
    pub fn edit(&mut self, range: Range<usize>, s: &str) -> Result<()> {
        self.edit_group(&[(range, &s.encode_utf16().collect::<Vec<_>>())])
    }
    pub fn undo(&mut self) -> bool {
        if let Some(s) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.state, s));
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self) -> bool {
        if let Some(s) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.state, s));
            true
        } else {
            false
        }
    }
    pub fn convert(
        &mut self,
        encoding: TextEncoding,
        bom: bool,
        all_endings: Option<LineEnding>,
    ) -> Result<()> {
        if bom && matches!(encoding, Gbk | Gb18030) {
            return Err(Error::Bom);
        }
        let mut next = self.state.clone();
        next.encoding = encoding;
        next.bom = bom;
        if let Some(e) = all_endings {
            next.force = Some(e);
            next.preferred = e;
        }
        write_state(&next, &mut io::sink(), &AtomicBool::new(false))?;
        self.publish(next);
        Ok(())
    }
    /// Writes to a staging stream. A failed stream must be discarded before external commit.
    pub fn write_to(&self, w: &mut impl Write, cancel: &AtomicBool) -> Result<()> {
        write_state(&self.state, w, cancel)
    }
}
impl From<io::ErrorKind> for Error {
    fn from(k: io::ErrorKind) -> Self {
        Self::Io(k.into())
    }
}
fn write_state(s: &State, w: &mut impl Write, cancel: &AtomicBool) -> Result<()> {
    check(cancel)?;
    if s.bom {
        w.write_all(codec::bom(s.encoding))?
    }
    let mut pending = None;
    tree::visit(&s.root, 0..stats(&s.root).units, &mut |piece, _| {
        check(cancel)?;
        if let Piece::Unit(u) = piece {
            if let Some(high) = pending.take() {
                let c = char::decode_utf16([high, *u])
                    .next()
                    .and_then(|c| c.ok())
                    .ok_or(Error::UnpairedSurrogate(high))?;
                w.write_all(&codec::encode(c.encode_utf8(&mut [0; 4]), s.encoding)?)?;
            } else if (0xd800..=0xdbff).contains(u) {
                pending = Some(*u)
            } else {
                return Err(Error::UnpairedSurrogate(*u));
            }
        } else {
            if let Some(high) = pending {
                return Err(Error::UnpairedSurrogate(high));
            }
            let raw = piece.raw()?;
            let enc = piece.encoding().ok_or(Error::Offset)?;
            if enc == s.encoding {
                if let Some(ending) = s.force {
                    write_endings(w, &raw, enc, ending)?
                } else {
                    w.write_all(&raw)?
                }
            } else {
                let decoded = codec::decode(&raw, enc)?;
                let text = if let Some(e) = s.force {
                    project(&decoded, e).into()
                } else {
                    decoded
                };
                w.write_all(&codec::encode(&text, s.encoding)?)?;
            }
        }
        Ok(())
    })?;
    if let Some(high) = pending {
        return Err(Error::UnpairedSurrogate(high));
    }
    check(cancel)
}

// In all supported legacy encodings 0D/0A cannot occur inside a multibyte
// sequence. Rewrite only these delimiters, preserving aliases even on edited lines.
fn write_endings(
    w: &mut impl Write,
    bytes: &[u8],
    enc: TextEncoding,
    ending: LineEnding,
) -> Result<()> {
    let wide = matches!(enc, TextEncoding::Utf16Le | TextEncoding::Utf16Be);
    let step = if wide { 2 } else { 1 };
    let at = |i: usize| {
        if wide {
            codec::word(&bytes[i..i + 2], enc)
        } else {
            u16::from(bytes[i])
        }
    };
    let new = codec::encode(eol(ending), enc)?;
    let (mut start, mut i) = (0, 0);
    while i < bytes.len() {
        let c = at(i);
        if matches!(c, 10 | 13) {
            w.write_all(&bytes[start..i])?;
            w.write_all(&new)?;
            i += step;
            if c == 13 && i < bytes.len() && at(i) == 10 {
                i += step
            }
            start = i;
        } else {
            i += step
        }
    }
    w.write_all(&bytes[start..])?;
    Ok(())
}
