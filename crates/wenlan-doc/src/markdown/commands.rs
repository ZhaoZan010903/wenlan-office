use super::{
    BlockKind, Document, Patch,
    index::{fence, list_prefix},
    invalid, offset_after,
};
use std::{
    io,
    ops::Range,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Default,
    Left,
    Center,
    Right,
}
fn row(n: usize) -> String {
    format!("|{}", "   |".repeat(n))
}
pub(super) fn cells(s: &str) -> Vec<Range<usize>> {
    let mut result = Vec::new();
    let mut prev = None;
    let mut escape = false;
    let mut ticks = 0usize;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if escape {
            escape = false;
            continue;
        }
        if c == '\\' {
            escape = true;
            continue;
        }
        if c == '`' {
            let mut n = 1;
            while it.peek().is_some_and(|(_, c)| *c == '`') {
                it.next();
                n += 1
            }
            if ticks == 0 {
                ticks = n
            } else if n == ticks {
                ticks = 0
            }
        }
        if c == '|' && ticks == 0 {
            if let Some(p) = prev {
                result.push(p..i)
            }
            prev = Some(i + 1);
        }
    }
    if let Some(p) = prev
        && !s[p..].trim().is_empty()
    {
        result.push(p..s.len());
    }
    result
}

pub fn resolve_resource(
    document: &Path,
    relative: &Path,
    roots: &[PathBuf],
) -> io::Result<PathBuf> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
        || relative.to_str().is_none_or(|s| s.contains(['\0', ':']))
    {
        return Err(invalid("expected relative local asset"));
    }
    let path = document
        .parent()
        .ok_or_else(|| invalid("missing document parent"))?
        .join(relative)
        .canonicalize()?;
    if !path.is_file()
        || !roots
            .iter()
            .any(|r| r.canonicalize().is_ok_and(|root| path.starts_with(root)))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "asset outside authorized roots",
        ));
    }
    Ok(path)
}

impl Document {
    fn selected(&self) -> Range<usize> {
        self.view.anchor.min(self.view.head)..self.view.head.max(self.view.anchor)
    }
    fn eol(&self) -> &str {
        self.lines
            .iter()
            .find(|l| l.end < l.next)
            .map_or("\n", |l| &self.source[l.end..l.next])
    }
    fn cursor_edit(&mut self, r: Range<usize>, text: String, caret: usize) -> io::Result<()> {
        self.transaction(vec![Patch { range: r, text }], caret, caret)
    }
    /// Minimal UTF-8 patch from a conventional editor view whose line endings are LF.
    pub fn apply_normalized_source(&mut self, new: &str) -> io::Result<()> {
        let old = self.source.replace("\r\n", "\n").replace('\r', "\n");
        let start = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        let suffix = old[start..]
            .chars()
            .rev()
            .zip(new[start..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        if start == old.len() && start == new.len() {
            return Ok(());
        }
        let raw_byte = |pos: usize| {
            let mut normalized = 0;
            for l in &self.lines {
                if pos <= normalized + l.end - l.start {
                    return l.start + pos - normalized;
                }
                normalized += l.end - l.start + usize::from(l.end < l.next);
            }
            self.source.len()
        };
        let r = raw_byte(start)..raw_byte(old.len() - suffix);
        let text = new[start..new.len() - suffix].replace('\n', self.eol());
        self.replace(r, &text)
    }
    pub fn enter(&mut self, indent: usize) -> io::Result<()> {
        if !(1..=32).contains(&indent) {
            return Err(invalid("indent width must be 1..32"));
        }
        let sel = self.selected();
        let ln = self.line_at(sel.start);
        let l = self.lines[ln];
        let b = self.block_at(sel.start);
        let raw = &self.source[l.start..l.end];
        let before = &self.source[l.start..sel.start.min(l.end)];
        let eol = self.eol().to_owned();
        if let Some((ch, n, _)) = fence(before)
            && self.blocks[b].lines.start == ln
            && sel.end == l.end
            && matches!(self.blocks[b].kind, BlockKind::Fence { closed: false, .. })
        {
            let leading = &before[..before.len() - before.trim_start().len()];
            let text = format!("{eol}{leading}{eol}{leading}{}", ch.to_string().repeat(n));
            return self.cursor_edit(sel.clone(), text, sel.start + eol.len() + leading.len());
        }
        let in_code = matches!(self.blocks[b].kind, BlockKind::Fence { .. })
            && self.blocks[b].body.contains(&sel.start)
            || matches!(self.blocks[b].kind, BlockKind::Fence { closed: false, .. })
                && sel.start == self.blocks[b].body.end;
        if in_code {
            let padding = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
            let more = if before.trim_end().ends_with(['{', ':', '(', '[']) {
                indent
            } else {
                0
            };
            return self.replace(sel, &format!("{eol}{padding}{}", " ".repeat(more)));
        }
        if self.blocks[b].kind == BlockKind::Table
            && self.blocks[b].lines.len() == 1
            && sel.end == l.end
        {
            let n = cells(raw).len();
            if n > 0 {
                let sep = format!("|{}", " --- |".repeat(n));
                let blank = row(n);
                let text = format!("{eol}{sep}{eol}{blank}");
                return self.cursor_edit(
                    sel.clone(),
                    text,
                    sel.start + 2 * eol.len() + sep.len() + 2,
                );
            }
        }
        if let Some((prefix, num)) = list_prefix(raw) {
            if raw[prefix.len()..].trim().is_empty() {
                return self.replace(l.start..l.end, "");
            }
            let next = if let Some(v) = num {
                let pad = &prefix[..prefix.len() - prefix.trim_start().len()];
                format!(
                    "{pad}{}{} ",
                    v.saturating_add(1),
                    if prefix.ends_with(") ") { ')' } else { '.' }
                )
            } else {
                prefix.replace("[x]", "[ ]").replace("[X]", "[ ]")
            };
            let text = format!("{eol}{next}");
            let caret = sel.start + text.len();
            let mut edits = vec![Patch { range: sel, text }];
            if let Some(n) = num {
                let indentation = prefix.len() - prefix.trim_start().len();
                let mut target = n.saturating_add(2);
                for l in &self.lines[ln + 1..] {
                    let raw = &self.source[l.start..l.end];
                    let Some((p, Some(_))) = list_prefix(raw) else {
                        break;
                    };
                    let leading = p.len() - p.trim_start().len();
                    if leading < indentation {
                        break;
                    }
                    if leading > indentation {
                        continue;
                    }
                    let digits = p[leading..].bytes().take_while(u8::is_ascii_digit).count();
                    edits.push(Patch {
                        range: l.start + leading..l.start + leading + digits,
                        text: target.to_string(),
                    });
                    target = target.saturating_add(1);
                }
            }
            return self.transaction(edits, caret, caret);
        }
        self.replace(sel, &eol)
    }
    pub fn indent_selection(&mut self, width: usize, outdent: bool) -> io::Result<()> {
        if !(1..=32).contains(&width) {
            return Err(invalid("indent width must be 1..32"));
        }
        let r = self.selected();
        let first = self.line_at(r.start);
        let mut last = self.line_at(r.end);
        if last > first && self.lines[last].start == r.end {
            last -= 1
        }
        let mut edits = vec![];
        for l in &self.lines[first..=last] {
            let raw = &self.source[l.start..l.end];
            if outdent {
                let n = if raw.starts_with('\t') {
                    1
                } else {
                    raw.bytes().take(width).take_while(|c| *c == b' ').count()
                };
                if n > 0 {
                    edits.push(Patch {
                        range: l.start..l.start + n,
                        text: String::new(),
                    })
                }
            } else {
                edits.push(Patch {
                    range: l.start..l.start,
                    text: " ".repeat(width),
                })
            }
        }
        let move_pos = |pos| {
            edits
                .iter()
                .rev()
                .fold(pos, |v, p| offset_after(v, &p.range, p.text.len()))
        };
        let (a, b) = (move_pos(self.view.anchor), move_pos(self.view.head));
        self.transaction(edits, a, b)
    }
    pub fn type_pair(&mut self, c: char) -> io::Result<()> {
        let r = self.selected();
        if r.is_empty()
            && matches!(c, ')' | ']' | '}' | '\'' | '"' | '`')
            && self.source[r.end..].starts_with(c)
        {
            return self.select(r.end + c.len_utf8(), r.end + c.len_utf8());
        }
        let close = match c {
            '(' => ')',
            '[' => ']',
            '{' => '}',
            '\'' | '“' | '"' | '`' => {
                if c == '“' {
                    '”'
                } else {
                    c
                }
            }
            _ => return self.replace(r, &c.to_string()),
        };
        let text = format!("{c}{}{close}", &self.source[r.clone()]);
        let a = self.view.anchor + c.len_utf8();
        let b = self.view.head + c.len_utf8();
        self.transaction(vec![Patch { range: r, text }], a, b)
    }
    pub fn backspace(&mut self, width: usize) -> io::Result<()> {
        if !(1..=32).contains(&width) {
            return Err(invalid("invalid indent width"));
        }
        let r = self.selected();
        if !r.is_empty() {
            return self.replace(r, "");
        }
        if r.start == 0 {
            return Ok(());
        }
        let before = &self.source[..r.start];
        let after = &self.source[r.end..];
        let c = before.chars().next_back().unwrap_or_default();
        let next = after.chars().next();
        if matches!(
            (c, next),
            ('(', Some(')'))
                | ('[', Some(']'))
                | ('{', Some('}'))
                | ('"', Some('"'))
                | ('\'', Some('\''))
                | ('`', Some('`'))
        ) {
            return self.replace(r.start - c.len_utf8()..r.end + 1, "");
        }
        let line = &before[self.lines[self.line_at(r.start)].start..];
        let n = if !line.is_empty() && line.bytes().all(|b| b == b' ') {
            1 + (line.len() - 1) % width
        } else if before.ends_with("\r\n") {
            2
        } else {
            c.len_utf8()
        };
        self.replace(r.start - n..r.end, "")
    }
    pub fn toggle_task(&mut self, line: usize) -> io::Result<()> {
        let r = self
            .line_range(line)
            .ok_or_else(|| invalid("invalid line"))?;
        let prefix = list_prefix(&self.source[r.clone()])
            .map(|(p, _)| p)
            .ok_or_else(|| invalid("expected task"))?;
        let n = prefix
            .find('[')
            .ok_or_else(|| invalid("expected checkbox"))?
            + r.start
            + 1;
        self.replace(
            n..n + 1,
            if self.source.as_bytes()[n] == b' ' {
                "x"
            } else {
                " "
            },
        )
    }
    pub fn paste(&mut self, value: &str) -> io::Result<()> {
        let r = self.selected();
        if !r.is_empty()
            && (value.starts_with("https://") || value.starts_with("http://"))
            && !value.contains(char::is_whitespace)
        {
            let v = format!(
                "[{}]({})",
                &self.source[r.clone()],
                value.replace('\\', "\\\\").replace(')', "\\)")
            );
            self.replace(r, &v)
        } else {
            self.replace(r, value)
        }
    }
    pub fn table_insert_below(&mut self) -> io::Result<()> {
        let ln = self.line_at(self.view.head);
        let l = self.lines[ln];
        let raw = &self.source[l.start..l.end];
        let n = cells(raw).len();
        if n == 0 {
            return Err(invalid("not in table row"));
        }
        // A GFM header and its delimiter row must stay adjacent.
        let end = self
            .lines
            .get(ln + 1)
            .filter(|next| {
                let text = &self.source[next.start..next.end];
                let parts = cells(text);
                !parts.is_empty()
                    && parts.iter().all(|r| {
                        let v = text[r.clone()].trim().trim_matches(':');
                        v.len() >= 3 && v.bytes().all(|b| b == b'-')
                    })
            })
            .map_or(l.end, |row| row.end);
        let eol = self.eol();
        let caret = end + eol.len() + 2;
        self.cursor_edit(end..end, format!("{eol}{}", row(n)), caret)
    }
    pub fn table_tab(&mut self, backward: bool) -> io::Result<()> {
        let i = self.block_at(self.view.head);
        let b = &self.blocks[i];
        if b.kind != BlockKind::Table {
            return Err(invalid("expected table"));
        }
        let mut entries = Vec::new();
        for ln in b.lines.clone() {
            let l = self.lines[ln];
            let line = &self.source[l.start..l.end];
            let cells = cells(line);
            if !cells.is_empty()
                && cells.iter().all(|r| {
                    line[r.clone()]
                        .trim()
                        .trim_matches(':')
                        .chars()
                        .all(|c| c == '-')
                        && line[r.clone()].contains("---")
                })
            {
                continue;
            }
            entries.extend(
                cells
                    .into_iter()
                    .map(|r| l.start + r.start..l.start + r.end),
            );
        }
        let at = entries
            .iter()
            .position(|r| r.start <= self.view.head && self.view.head <= r.end)
            .unwrap_or(0);
        let n = if backward {
            at.saturating_sub(1)
        } else {
            at + 1
        };
        if let Some(r) = entries.get(n) {
            let raw = &self.source[r.clone()];
            let pad = raw.len() - raw.trim_start().len();
            let start = r.start + pad.min(raw.len().saturating_sub(1));
            self.select(start, start + raw.trim().len())
        } else {
            self.table_insert_below()
        }
    }
    pub fn current_column(&self) -> Option<usize> {
        let line = self.line_range(self.line_at(self.view.head))?;
        let offset = self.view.head.saturating_sub(line.start);
        let columns = cells(&self.source[line]);
        let last = columns.len().checked_sub(1)?;
        Some(
            columns
                .iter()
                .position(|cell| offset <= cell.end)
                .unwrap_or(last),
        )
    }
    fn column_separator(&self, col: usize) -> Option<Range<usize>> {
        let b = &self.blocks[self.block_at(self.view.head)];
        if b.kind != BlockKind::Table {
            return None;
        }
        for ln in b.lines.clone() {
            let l = self.lines[ln];
            let raw = &self.source[l.start..l.end];
            let cs = cells(raw);
            if cs.is_empty()
                || !cs.iter().all(|r| {
                    let s = raw[r.clone()].trim().trim_matches(':');
                    s.len() >= 3 && s.bytes().all(|b| b == b'-')
                })
            {
                continue;
            }
            let r = cs.get(col)?.clone();
            let s = &raw[r.clone()];
            let pad = s.len() - s.trim_start().len();
            let start = l.start + r.start + pad;
            return Some(start..start + s.trim().len());
        }
        None
    }
    pub fn current_alignment(&self) -> Option<Alignment> {
        let marker = &self.source[self.column_separator(self.current_column()?)?];
        Some(match (marker.starts_with(':'), marker.ends_with(':')) {
            (true, true) => Alignment::Center,
            (true, false) => Alignment::Left,
            (false, true) => Alignment::Right,
            _ => Alignment::Default,
        })
    }
    pub fn set_alignment(&mut self, col: usize, align: Alignment) -> io::Result<()> {
        let separator = self
            .column_separator(col)
            .ok_or_else(|| invalid("missing table separator or column"))?;
        self.replace(
            separator,
            match align {
                Alignment::Default => "---",
                Alignment::Left => ":---",
                Alignment::Center => ":---:",
                Alignment::Right => "---:",
            },
        )
    }
    pub fn align_pipes(&mut self) -> io::Result<()> {
        self.align_pipes_with(|s| {
            s.chars()
                .map(|c| match c {
                    '\u{0300}'..='\u{036f}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' => 0,
                    '\u{1100}'..='\u{115f}'
                    | '\u{2e80}'..='\u{a4cf}'
                    | '\u{ac00}'..='\u{d7a3}'
                    | '\u{f900}'..='\u{faff}'
                    | '\u{ff01}'..='\u{ff60}'
                    | '\u{1f300}'..='\u{1faff}'
                    | '\u{20000}'..='\u{323af}' => 2,
                    _ => 1,
                })
                .sum()
        })
    }
    pub fn align_pipes_with(&mut self, width: impl Fn(&str) -> usize) -> io::Result<()> {
        let b = &self.blocks[self.block_at(self.view.head)];
        if b.kind != BlockKind::Table {
            return Err(invalid("expected table"));
        }
        let rows: Vec<_> = b
            .lines
            .clone()
            .map(|n| {
                let l = self.lines[n];
                let raw = &self.source[l.start..l.end];
                (l, raw, cells(raw))
            })
            .collect();
        let n = rows.iter().map(|(_, _, c)| c.len()).max().unwrap_or(0);
        let mut widths = vec![0; n];
        for (_, raw, cs) in &rows {
            for (i, r) in cs.iter().enumerate() {
                widths[i] = widths[i].max(width(raw[r.clone()].trim()))
            }
        }
        let mut edits = Vec::new();
        for (l, raw, cs) in rows {
            for (i, r) in cs.into_iter().enumerate() {
                let text = &raw[r.clone()];
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    let padding = " ".repeat(widths[i] + 2);
                    if text != padding {
                        edits.push(Patch {
                            range: l.start + r.start..l.start + r.end,
                            text: padding,
                        })
                    }
                    continue;
                }
                let left = text.len() - text.trim_start().len();
                let right = text.trim_end().len();
                if left != 1 {
                    edits.push(Patch {
                        range: l.start + r.start..l.start + r.start + left,
                        text: " ".into(),
                    })
                }
                let padding = " ".repeat(1 + widths[i] - width(trimmed));
                if text[right..] != padding {
                    edits.push(Patch {
                        range: l.start + r.start + right..l.start + r.end,
                        text: padding,
                    })
                }
            }
        }
        let caret = edits.iter().rev().fold(self.view.head, |v, p| {
            offset_after(v, &p.range, p.text.len())
        });
        self.transaction(edits, caret, caret)
    }
}
