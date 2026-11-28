use super::{Error, Result, TextDocument, Tree, check, inserted, replace, subslice, tree};
use std::{cmp::Ordering as Cmp, collections::HashSet, ops::Range, sync::atomic::AtomicBool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCommand {
    Duplicate,
    MoveUp,
    MoveDown,
    Sort,
    Unique,
    TrimEnd,
    Upper,
    Lower,
}

fn natural(a: &[u16], b: &[u16]) -> Cmp {
    let digit = |u: u16| (48..=57).contains(&u);
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if digit(a[i]) && digit(b[j]) {
            let ai = i;
            let bj = j;
            while i < a.len() && digit(a[i]) {
                i += 1
            }
            while j < b.len() && digit(b[j]) {
                j += 1
            }
            let a0 = (ai..i).find(|&k| a[k] != 48).unwrap_or(i);
            let b0 = (bj..j).find(|&k| b[k] != 48).unwrap_or(j);
            let cmp = (i - a0)
                .cmp(&(j - b0))
                .then_with(|| a[a0..i].cmp(&b[b0..j]));
            if cmp != Cmp::Equal {
                return cmp;
            }
        } else {
            let cmp = a[i].cmp(&b[j]);
            if cmp != Cmp::Equal {
                return cmp;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}
impl TextDocument {
    /// Finds Unicode matches within each logical line and reports original UTF-16 positions.
    /// The default literal path streams across physical piece and newline boundaries.
    pub fn search_options(
        &self,
        query: &str,
        case_sensitive: bool,
        regex: bool,
        token: &AtomicBool,
        mut progress: impl FnMut(usize),
        mut hit: impl FnMut(Range<usize>) -> Result<bool>,
    ) -> Result<usize> {
        if !regex && case_sensitive {
            return self.search_literal(query, token, progress, hit);
        }
        if query.is_empty() {
            return Err(Error::EmptyNeedle);
        }
        let pattern = if regex {
            query.to_owned()
        } else {
            query.chars().fold(String::new(), |mut s, c| {
                if "\\\\.^$|?*+()[]{}#".contains(c) {
                    s.push('\\');
                }
                s.push(c);
                s
            })
        };
        let re = regex_automata::meta::Regex::builder()
            .syntax(regex_automata::util::syntax::Config::new().case_insensitive(!case_sensitive))
            .build(&pattern)
            .map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("查找表达式无效 · {e}"),
                )
            })?;
        let mut count = 0;
        for i in 0..self.line_count() {
            check(token)?;
            let r = self.line_range(i)?;
            let line =
                String::from_utf16(&self.slice_utf16(r.clone())?).map_err(|_| Error::Offset)?;
            let (mut byte, mut unit) = (0, r.start);
            for m in re.find_iter(&line) {
                check(token)?;
                let start = unit + line[byte..m.start()].encode_utf16().count();
                unit = start + line[m.start()..m.end()].encode_utf16().count();
                byte = m.end();
                count += 1;
                if !hit(start..unit)? {
                    return Ok(count);
                }
            }
            progress(r.end);
        }
        Ok(count)
    }
    /// Visits non-overlapping, literal matches without accumulating offsets in memory.
    /// The callback can stop after a viewport or result quota has been filled.
    pub fn search(
        &self,
        needle: &str,
        token: &AtomicBool,
        hit: impl FnMut(Range<usize>) -> Result<bool>,
    ) -> Result<usize> {
        self.search_literal(needle, token, |_| {}, hit)
    }
    fn search_literal(
        &self,
        needle: &str,
        token: &AtomicBool,
        mut progress: impl FnMut(usize),
        mut hit: impl FnMut(Range<usize>) -> Result<bool>,
    ) -> Result<usize> {
        check(token)?;
        let pattern = tree::normalized(needle);
        if pattern.is_empty() {
            return Err(Error::EmptyNeedle);
        }
        let mut prefix = vec![0; pattern.len()];
        let mut matched = 0;
        for i in 1..pattern.len() {
            while matched > 0 && pattern[i] != pattern[matched] {
                matched = prefix[matched - 1]
            }
            if pattern[i] == pattern[matched] {
                matched += 1
            }
            prefix[i] = matched;
        }
        let (mut pos, mut count, mut stop) = (0, 0, false);
        matched = 0;
        tree::visit(&self.state.root, 0..self.len_utf16(), &mut |piece, _| {
            if stop {
                return Ok(());
            }
            check(token)?;
            for u in piece.view()? {
                if pos % 1024 == 0 {
                    progress(pos);
                    check(token)?
                }
                while matched > 0 && u != pattern[matched] {
                    matched = prefix[matched - 1]
                }
                if u == pattern[matched] {
                    matched += 1
                }
                pos += 1;
                if matched == pattern.len() {
                    count += 1;
                    matched = 0;
                    if !hit(pos - pattern.len()..pos)? {
                        stop = true;
                        break;
                    }
                }
            }
            Ok(())
        })?;
        check(token)?;
        progress(pos);
        Ok(count)
    }
    /// Restore persisted one-based bookmarks; discard stale lines.
    pub fn restore_bookmarks(&mut self, lines: impl IntoIterator<Item = usize>) -> Result<()> {
        let mut marks = std::collections::BTreeSet::new();
        for l in lines {
            if l > 0 && l <= self.line_count() {
                marks.insert(self.line_range(l - 1)?.start);
            }
        }
        self.state.marks = marks;
        Ok(())
    }
    pub fn bookmarks(&self) -> impl Iterator<Item = usize> + '_ {
        self.state.marks.iter().copied()
    }
    pub fn toggle_bookmark(&mut self, pos: usize) -> Result<()> {
        let mark = self
            .line_range(tree::line_at(&self.state.root, pos)?)?
            .start;
        if !self.state.marks.remove(&mark) {
            self.state.marks.insert(mark);
        }
        Ok(())
    }
    pub fn jump_bookmark(&self, cursor: usize, forward: bool) -> Option<usize> {
        let m = &self.state.marks;
        if forward {
            m.range((
                std::ops::Bound::Excluded(cursor),
                std::ops::Bound::Unbounded,
            ))
            .next()
            .or_else(|| m.first())
            .copied()
        } else {
            m.range(..cursor).next_back().or_else(|| m.last()).copied()
        }
    }
    /// None selects all content lines. A selection ending at a line start excludes that line.
    pub fn edit_lines(&mut self, selection: Option<Range<usize>>, cmd: LineCommand) -> Result<()> {
        let s = selection.unwrap_or(0..self.len_utf16());
        if s.start > s.end || s.end > self.len_utf16() {
            return Err(Error::Offset);
        }
        let mut first = tree::line_at(&self.state.root, s.start)?;
        let mut last = tree::line_at(
            &self.state.root,
            if s.is_empty() { s.end } else { s.end - 1 },
        )?;
        let mut order = (first..=last).collect::<Vec<_>>();
        match cmd {
            LineCommand::MoveUp => {
                if first == 0 {
                    return Ok(());
                }
                first -= 1;
                order.push(first);
            }
            LineCommand::MoveDown => {
                if last + 1
                    >= self.line_count() - usize::from(tree::stats(&self.state.root).trailing)
                {
                    return Ok(());
                }
                last += 1;
                order.insert(0, last);
            }
            LineCommand::Duplicate => order.extend_from_within(..),
            LineCommand::Sort | LineCommand::Unique => {
                let mut keyed = order
                    .into_iter()
                    .map(|id| Ok((id, self.slice_utf16(self.line_range(id)?)?)))
                    .collect::<Result<Vec<_>>>()?;
                if cmd == LineCommand::Sort {
                    keyed.sort_by(|a, b| natural(&a.1, &b.1));
                } else {
                    let mut seen = HashSet::new();
                    keyed.retain(|(_, v)| seen.insert(v.clone()));
                }
                order = keyed.into_iter().map(|x| x.0).collect()
            }
            LineCommand::TrimEnd | LineCommand::Upper | LineCommand::Lower => {
                let mut next = self.state.clone();
                for i in order.into_iter().rev() {
                    let r = self.line_range(i)?;
                    let units = self.slice_utf16(r.clone())?;
                    let text = String::from_utf16(&units)
                        .map_err(|_| Error::UnpairedSurrogate(first_unpaired(&units)))?;
                    let value = match cmd {
                        LineCommand::Upper => text.to_uppercase(),
                        LineCommand::Lower => text.to_lowercase(),
                        _ => text.trim_end().to_owned(),
                    };
                    if value != text {
                        let edit =
                            inserted(&value.encode_utf16().collect::<Vec<_>>(), next.preferred)?;
                        replace(&mut next, r, edit)?;
                    }
                }
                self.publish(next);
                return Ok(());
            }
        }
        let start = self.line_range(first)?.start;
        let old_last = self.line_range(last)?;
        let trailing = old_last.end < self.len_utf16();
        let end = old_last.end + usize::from(trailing);
        let mut part: Tree = None;
        let mut moved = Vec::new();
        for (i, &id) in order.iter().enumerate() {
            let r = self.line_range(id)?;
            let here = start + tree::stats(&part).units;
            moved.extend(
                self.state
                    .marks
                    .range(r.start..=r.end)
                    .map(|m| here + *m - r.start),
            );
            part = tree::join(part, subslice(&self.state.root, r)?);
            if i + 1 < order.len() || trailing {
                // Keep original separator slots and fill newly introduced slots with the preferred EOL.
                let line = first + i;
                let sep = if line <= last && self.line_range(line)?.end < end {
                    let at = self.line_range(line)?.end;
                    subslice(&self.state.root, at..at + 1)?
                } else {
                    inserted(&[10], self.state.preferred)?
                };
                part = tree::join(part, sep);
            }
        }
        let mut next = self.state.clone();
        next.marks.retain(|p| *p < start || *p >= end);
        replace(&mut next, start..end, part)?;
        next.marks.extend(moved);
        self.publish(next);
        Ok(())
    }
}
fn first_unpaired(u: &[u16]) -> u16 {
    char::decode_utf16(u.iter().copied())
        .find_map(|c| c.err().map(|e| e.unpaired_surrogate()))
        .unwrap_or(0)
}
