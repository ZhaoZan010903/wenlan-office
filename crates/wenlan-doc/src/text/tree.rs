use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    ops::Range,
    sync::{Arc, Mutex},
};

use super::{Error, Result, TextEncoding, codec};
use TextEncoding::{Gb18030, Gbk, Utf8, Utf16Be, Utf16Le};

pub(super) const BLOCK: usize = 32 * 1024;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextDocument;
    use std::io::Cursor;

    fn audit(root: &Tree) -> u8 {
        let Some(n) = root else { return 0 };
        let height = match &n.data {
            Data::Leaf(_) => 1,
            Data::Branch(left, right) => {
                let a = audit(&Some(left.clone()));
                let b = audit(&Some(right.clone()));
                assert!(a.abs_diff(b) <= 1, "unbalanced piece subtree {a}/{b}");
                1 + a.max(b)
            }
        };
        assert_eq!(n.height, height);
        height
    }

    #[test]
    fn persistent_avl_splices_match_a_flat_utf16_oracle_including_unpaired_units() {
        let mut seed = 0x5d0c1211u64;
        let mut rand = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as usize
        };
        let mut oracle = "a😀".repeat(600).encode_utf16().collect::<Vec<_>>();
        let mut doc = TextDocument::open(
            &mut Cursor::new(String::from_utf16(&oracle).unwrap()),
            Some(TextEncoding::Utf8),
        )
        .unwrap();
        for step in 0..1200 {
            let first = rand() % (oracle.len() + 1);
            let end = (first + rand() % 4).min(oracle.len());
            let additions: &[&[u16]] =
                &[&[65], &[10], &[0xd800], &[0xdc00], &[0xd83d, 0xde03], &[]];
            let insert = additions[rand() % additions.len()];
            doc.edit_group(&[(first..end, insert)]).unwrap();
            oracle.splice(first..end, insert.iter().copied());
            if step % 13 == 0 {
                audit(&doc.state.root);
                assert_eq!(doc.slice_utf16(0..doc.len_utf16()).unwrap(), oracle);
                assert_eq!(doc.len_utf8(), String::from_utf16_lossy(&oracle).len());
                assert_eq!(
                    doc.line_count(),
                    oracle.iter().filter(|&&u| u == 10).count() + 1
                );
            }
        }
    }
}

pub(super) enum Source {
    Memory(Box<[u8]>),
    Snapshot(Mutex<File>),
}
impl Source {
    pub fn bytes(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        match self {
            Source::Memory(bytes) => Ok(bytes[offset as usize..offset as usize + len].to_vec()),
            Source::Snapshot(lock) => {
                let mut f = lock.lock().map_err(|_| Error::Snapshot)?;
                f.seek(SeekFrom::Start(offset))?;
                let mut out = vec![0; len];
                f.read_exact(&mut out)?;
                Ok(out)
            }
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct Stats {
    pub bytes: u64,
    pub utf8: usize,
    pub units: usize,
    pub eols: [usize; 3],
    pub trailing: bool,
    pub alias: bool,
    pub pieces: usize,
    starts_low: bool,
    ends_high: bool,
}
impl Stats {
    fn text(text: &str, bytes: usize) -> Self {
        let mut r = Self {
            bytes: bytes as u64,
            utf8: text.len(),
            units: if text.is_ascii() {
                text.len()
            } else {
                text.encode_utf16().count()
            },
            pieces: 1,
            ..Self::default()
        };
        let b = text.as_bytes();
        for (i, c) in b.iter().enumerate() {
            match c {
                b'\r' if b.get(i + 1) == Some(&b'\n') => {
                    r.eols[1] += 1;
                    r.units -= 1;
                    r.utf8 -= 1;
                }
                b'\r' => r.eols[2] += 1,
                b'\n' if i == 0 || b[i - 1] != b'\r' => r.eols[0] += 1,
                _ => {}
            }
        }
        r.trailing = b.last().is_some_and(|b| matches!(b, b'\r' | b'\n'));
        r
    }
    fn add(a: Self, b: Self) -> Self {
        Self {
            bytes: a.bytes + b.bytes,
            utf8: a.utf8 + b.utf8 - usize::from(a.ends_high && b.starts_low) * 2,
            units: a.units + b.units,
            eols: std::array::from_fn(|i| a.eols[i] + b.eols[i]),
            trailing: b.trailing,
            alias: a.alias || b.alias,
            pieces: a.pieces + b.pieces,
            starts_low: a.starts_low,
            ends_high: b.ends_high,
        }
    }
    pub fn breaks(self) -> usize {
        self.eols.iter().sum()
    }
}

#[derive(Clone)]
pub(super) enum Piece {
    Bytes {
        source: Arc<Source>,
        offset: u64,
        len: usize,
        encoding: TextEncoding,
    },
    Unit(u16),
}
impl Piece {
    /// Physical byte boundaries for one LF-projected piece. No valid literal match
    /// can start or end in the middle of a single Unicode scalar.
    pub fn boundaries(&self, raw: &[u8]) -> Result<Vec<usize>> {
        let Some(enc) = self.encoding() else {
            return Ok(vec![0, 2]);
        };
        let text = codec::decode(raw, enc)?;
        let mut chars = text.chars().peekable();
        let mut out = vec![0];
        let mut byte = 0;
        while let Some(c) = chars.next() {
            byte += raw_width(enc, &raw[byte..], c);
            if c.len_utf16() == 2 {
                out.push(usize::MAX)
            }
            if c == '\r' && chars.next_if_eq(&'\n').is_some() {
                byte += if matches!(enc, Utf16Le | Utf16Be) {
                    2
                } else {
                    1
                }
            }
            out.push(byte);
        }
        Ok(out)
    }
    pub fn raw(&self) -> Result<Vec<u8>> {
        match self {
            Self::Bytes {
                source,
                offset,
                len,
                ..
            } => source.bytes(*offset, *len),
            Self::Unit(u) => Ok(u.to_le_bytes().to_vec()),
        }
    }
    pub fn encoding(&self) -> Option<TextEncoding> {
        match self {
            Self::Bytes { encoding, .. } => Some(*encoding),
            Self::Unit(_) => None,
        }
    }
    fn cut(&self, pos: usize) -> Result<(Tree, Tree)> {
        let Self::Bytes {
            source,
            offset,
            len,
            encoding,
        } = self
        else {
            return Err(Error::Offset);
        };
        let raw = self.raw()?;
        let text = codec::decode(&raw, *encoding)?;
        let mut chars = text.chars().peekable();
        let (mut n, mut byte) = (0, 0);
        let make = |from, to| {
            bytes(
                source.clone(),
                offset + from as u64,
                &raw[from..to],
                *encoding,
            )
        };
        while let Some(ch) = chars.next() {
            let width = raw_width(*encoding, &raw[byte..], ch);
            if n + ch.len_utf16() > pos {
                let mut pair = [0; 2];
                ch.encode_utf16(&mut pair);
                return Ok((
                    join(make(0, byte)?, unit(pair[0])),
                    join(unit(pair[1]), make(byte + width, *len)?),
                ));
            }
            n += ch.len_utf16();
            byte += width;
            if ch == '\r' && chars.next_if_eq(&'\n').is_some() {
                byte += if matches!(encoding, Utf16Be | Utf16Le) {
                    2
                } else {
                    1
                }
            }
            if n == pos {
                return Ok((make(0, byte)?, make(byte, *len)?));
            }
        }
        Err(Error::Offset)
    }
    pub fn view(&self) -> Result<Vec<u16>> {
        if let Self::Unit(u) = self {
            return Ok(vec![*u]);
        }
        let raw = self.raw()?;
        let s = codec::decode(&raw, self.encoding().ok_or(Error::Offset)?)?;
        Ok(normalized(&s))
    }
}
fn raw_width(enc: TextEncoding, raw: &[u8], c: char) -> usize {
    match enc {
        Utf8 => c.len_utf8(),
        Utf16Le | Utf16Be => c.len_utf16() * 2,
        Gbk | Gb18030 if raw[0] <= 0x80 => 1,
        Gb18030 if raw[1].is_ascii_digit() => 4,
        _ => 2,
    }
}
pub(super) fn normalized(s: &str) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len().min(2 * BLOCK));
    let mut u = s.encode_utf16().peekable();
    while let Some(c) = u.next() {
        if c == 13 {
            u.next_if_eq(&10);
            out.push(10)
        } else {
            out.push(c)
        }
    }
    out
}

pub(super) type Tree = Option<Arc<Node>>;
pub(super) struct Node {
    pub stats: Stats,
    height: u8,
    data: Data,
}
enum Data {
    Leaf(Piece),
    Branch(Arc<Node>, Arc<Node>),
}
pub(super) fn stats(t: &Tree) -> Stats {
    t.as_ref().map_or_else(Stats::default, |n| n.stats)
}
fn leaf(p: Piece, s: Stats) -> Tree {
    Some(Arc::new(Node {
        stats: s,
        height: 1,
        data: Data::Leaf(p),
    }))
}
pub(super) fn unit(u: u16) -> Tree {
    leaf(
        Piece::Unit(u),
        Stats {
            bytes: 2,
            utf8: 3,
            units: 1,
            starts_low: (0xdc00..=0xdfff).contains(&u),
            ends_high: (0xd800..=0xdbff).contains(&u),
            pieces: 1,
            ..Stats::default()
        },
    )
}
pub(super) fn bytes(
    source: Arc<Source>,
    offset: u64,
    raw: &[u8],
    encoding: TextEncoding,
) -> Result<Tree> {
    if raw.is_empty() {
        return Ok(None);
    }
    let decoded = codec::decode(raw, encoding)?;
    let mut s = Stats::text(&decoded, raw.len());
    if matches!(encoding, Gbk | Gb18030) && !decoded.is_ascii() {
        s.alias = codec::encode(&decoded, encoding).map_or(true, |v| v.as_ref() != raw)
    }
    Ok(leaf(
        Piece::Bytes {
            source,
            offset,
            len: raw.len(),
            encoding,
        },
        s,
    ))
}
fn branch(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
    Arc::new(Node {
        stats: Stats::add(a.stats, b.stats),
        height: 1 + a.height.max(b.height),
        data: Data::Branch(a, b),
    })
}
fn balanced(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
    if a.height > b.height + 1 {
        if let Data::Branch(l, r) = &a.data {
            if r.height > l.height
                && let Data::Branch(rl, rr) = &r.data
            {
                return branch(branch(l.clone(), rl.clone()), branch(rr.clone(), b));
            }
            return branch(l.clone(), branch(r.clone(), b));
        }
    } else if b.height > a.height + 1
        && let Data::Branch(l, r) = &b.data
    {
        if l.height > r.height
            && let Data::Branch(ll, lr) = &l.data
        {
            return branch(branch(a, ll.clone()), branch(lr.clone(), r.clone()));
        }
        return branch(branch(a, l.clone()), r.clone());
    }
    branch(a, b)
}
fn concatenate(a: Arc<Node>, b: Arc<Node>) -> Arc<Node> {
    if a.height > b.height + 1
        && let Data::Branch(l, r) = &a.data
    {
        return balanced(l.clone(), concatenate(r.clone(), b));
    }
    if b.height > a.height + 1
        && let Data::Branch(l, r) = &b.data
    {
        return balanced(concatenate(a, l.clone()), r.clone());
    }
    branch(a, b)
}
pub(super) fn join(a: Tree, b: Tree) -> Tree {
    match (a, b) {
        (Some(a), Some(b)) => Some(concatenate(a, b)),
        (a, None) => a,
        (None, b) => b,
    }
}
pub(super) fn split(t: &Tree, p: usize) -> Result<(Tree, Tree)> {
    if p == 0 {
        return Ok((None, t.clone()));
    }
    let Some(n) = t else {
        return Err(Error::Offset);
    };
    if p == n.stats.units {
        return Ok((t.clone(), None));
    }
    if p > n.stats.units {
        return Err(Error::Offset);
    }
    match &n.data {
        Data::Leaf(v) => v.cut(p),
        Data::Branch(l, r) => {
            if p < l.stats.units {
                let (a, b) = split(&Some(l.clone()), p)?;
                Ok((a, join(b, Some(r.clone()))))
            } else {
                let (a, b) = split(&Some(r.clone()), p - l.stats.units)?;
                Ok((join(Some(l.clone()), a), b))
            }
        }
    }
}
pub(super) fn visit(
    t: &Tree,
    range: Range<usize>,
    f: &mut impl FnMut(&Piece, Range<usize>) -> Result<()>,
) -> Result<()> {
    if range.start > range.end || range.end > stats(t).units {
        return Err(Error::Offset);
    }
    if range.is_empty() {
        return Ok(());
    }
    let n = t.as_ref().ok_or(Error::Offset)?;
    match &n.data {
        Data::Leaf(p) => f(p, range),
        Data::Branch(l, r) => {
            if range.start < l.stats.units {
                visit(
                    &Some(l.clone()),
                    range.start..range.end.min(l.stats.units),
                    f,
                )?;
            }
            if range.end > l.stats.units {
                visit(
                    &Some(r.clone()),
                    range.start.saturating_sub(l.stats.units)..range.end - l.stats.units,
                    f,
                )?;
            }
            Ok(())
        }
    }
}
pub(super) fn line_start(t: &Tree, index: usize) -> Result<usize> {
    if index == 0 {
        return Ok(0);
    }
    let n = t.as_ref().ok_or(Error::Offset)?;
    if index > n.stats.breaks() {
        return Err(Error::Offset);
    }
    match &n.data {
        Data::Leaf(p) => p
            .view()?
            .into_iter()
            .enumerate()
            .filter(|(_, u)| *u == 10)
            .nth(index - 1)
            .map(|(i, _)| i + 1)
            .ok_or(Error::Offset),
        Data::Branch(l, r) => {
            if index <= l.stats.breaks() {
                line_start(&Some(l.clone()), index)
            } else {
                Ok(l.stats.units + line_start(&Some(r.clone()), index - l.stats.breaks())?)
            }
        }
    }
}
pub(super) fn leaves(t: &Tree, f: &mut impl FnMut(&Arc<Node>, &Piece) -> Result<()>) -> Result<()> {
    if let Some(n) = t {
        match &n.data {
            Data::Leaf(p) => f(n, p)?,
            Data::Branch(a, b) => {
                leaves(&Some(a.clone()), f)?;
                leaves(&Some(b.clone()), f)?;
            }
        }
    }
    Ok(())
}
pub(super) fn line_at(t: &Tree, p: usize) -> Result<usize> {
    if p == 0 {
        return Ok(0);
    }
    let n = t.as_ref().ok_or(Error::Offset)?;
    if p == n.stats.units {
        return Ok(n.stats.breaks());
    }
    if p > n.stats.units {
        return Err(Error::Offset);
    }
    match &n.data {
        Data::Leaf(v) => Ok(v.view()?[..p].iter().filter(|&&u| u == 10).count()),
        Data::Branch(l, r) => {
            if p <= l.stats.units {
                line_at(&Some(l.clone()), p)
            } else {
                Ok(l.stats.breaks() + line_at(&Some(r.clone()), p - l.stats.units)?)
            }
        }
    }
}
