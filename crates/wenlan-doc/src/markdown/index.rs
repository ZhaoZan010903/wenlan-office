use std::ops::Range;

/// Half-open byte offsets into the unmodified UTF-8 source; line numbers are zero-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub range: Range<usize>,
    pub lines: Range<usize>,
    pub body: Range<usize>,
    pub kind: BlockKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Heading(u8),
    Paragraph,
    Blank,
    List,
    Quote,
    Table,
    Frontmatter,
    Html,
    Definition,
    Fence {
        language: String,
        info: Range<usize>,
        closed: bool,
    },
    Math,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    pub start: usize,
    pub end: usize,
    pub next: usize,
}

pub(crate) fn lines(s: &str) -> Vec<Line> {
    let bytes = s.as_bytes();
    let mut result = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < bytes.len() {
        if !matches!(bytes[at], b'\n' | b'\r') {
            at += 1;
            continue;
        }
        let end = at;
        at += 1 + usize::from(bytes[end] == b'\r' && bytes.get(end + 1) == Some(&b'\n'));
        result.push(Line {
            start,
            end,
            next: at,
        });
        start = at;
    }
    if start < s.len() || result.is_empty() || result.last().is_some_and(|l| l.end < l.next) {
        result.push(Line {
            start,
            end: s.len(),
            next: s.len(),
        });
    }
    result
}

pub(crate) fn fence(s: &str) -> Option<(char, usize, &str)> {
    let t = s.trim_start_matches(' ');
    if s.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3 && (c != '`' || !t[n..].contains('`'))).then_some((c, n, &t[n..]))
}

pub(crate) fn list_prefix(line: &str) -> Option<(&str, Option<usize>)> {
    let t = line.trim_start_matches([' ', '\t']);
    let leading = line.len() - t.len();
    for pre in [
        "- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "+ [ ] ", "+ [x] ", "- ", "* ", "+ ",
        "> ",
    ] {
        if t.starts_with(pre) {
            return Some((&line[..leading + pre.len()], None));
        }
    }
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    if n > 0 && (t[n..].starts_with(". ") || t[n..].starts_with(") ")) {
        return Some((&line[..leading + n + 2], t[..n].parse().ok()));
    }
    None
}

fn setext(line: &str) -> Option<u8> {
    let trimmed = line.trim_end().trim_start_matches(' ');
    let c = *trimmed.as_bytes().first()?;
    (line.len() - line.trim_start_matches(' ').len() <= 3
        && (c == b'=' || c == b'-')
        && trimmed.bytes().all(|b| b == c))
    .then_some(if c == b'=' { 1 } else { 2 })
}

fn classify(s: &str) -> BlockKind {
    let t = s.trim_start();
    let h = t.bytes().take_while(|b| *b == b'#').count();
    if t.is_empty() {
        BlockKind::Blank
    } else if (1..=6).contains(&h) && (h == t.len() || t.as_bytes()[h].is_ascii_whitespace()) {
        BlockKind::Heading(h as u8)
    } else if t.starts_with('>') {
        BlockKind::Quote
    } else if list_prefix(s).is_some() {
        BlockKind::List
    } else if t.starts_with('|') {
        BlockKind::Table
    } else if t.starts_with('[') && t.contains("]:") {
        BlockKind::Definition
    } else if t.starts_with('<') && !t.get(..3).is_some_and(|v| v.eq_ignore_ascii_case("<u>")) {
        BlockKind::Html
    } else {
        BlockKind::Paragraph
    }
}

pub(crate) fn index(s: &str, lines: &[Line]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut i = 0;
    let get = |i: usize| &s[lines[i].start..lines[i].end];
    while i < lines.len() {
        let start = i;
        let raw = get(i);
        let mut body_start = lines[i].start;
        let mut body_end = lines[i].end;
        let kind = if let Some((marker, n, tail)) = fence(raw) {
            let trimmed = tail.trim_start();
            let info_start = lines[i].end - trimmed.len();
            let language = trimmed.split_whitespace().next().unwrap_or("");
            let info = info_start..info_start + language.len();
            i += 1;
            body_start = lines[start].next;
            while i < lines.len()
                && !fence(get(i))
                    .is_some_and(|(c, m, v)| c == marker && m >= n && v.trim().is_empty())
            {
                i += 1;
            }
            let closed = i < lines.len();
            body_end = if closed { lines[i].start } else { s.len() };
            if closed {
                i += 1;
            }
            BlockKind::Fence {
                language: language.to_lowercase(),
                info,
                closed,
            }
        } else if (start == 0
            && raw == "---"
            && (1..lines.len()).any(|k| matches!(get(k), "---" | "...")))
            || raw.trim() == "$$"
        {
            let front = raw == "---";
            i += 1;
            body_start = lines[start].next;
            while i < lines.len()
                && !(if front {
                    matches!(get(i), "---" | "...")
                } else {
                    get(i).trim() == "$$"
                })
            {
                i += 1;
            }
            body_end = lines.get(i).map_or(s.len(), |l| l.start);
            if i < lines.len() {
                i += 1
            }
            if front {
                BlockKind::Frontmatter
            } else {
                BlockKind::Math
            }
        } else if let Some(body) = raw
            .trim()
            .strip_prefix("$$")
            .and_then(|s| s.strip_suffix("$$"))
        {
            body_start = lines[i].start + (raw.len() - raw.trim_start().len()) + 2;
            body_end = body_start + body.len();
            i += 1;
            BlockKind::Math
        } else if classify(raw) == BlockKind::Paragraph
            && i + 1 < lines.len()
            && setext(get(i + 1)).is_some()
        {
            let level = setext(get(i + 1)).unwrap_or(1);
            i += 2;
            BlockKind::Heading(level)
        } else {
            let kind = classify(raw);
            i += 1;
            // A table is edited as a unit. Paragraphs may contain soft breaks.
            // Limit ordinary prose projections to paragraph boundaries, never across markup objects.
            if matches!(kind, BlockKind::Paragraph | BlockKind::Table) {
                while i < lines.len()
                    && classify(get(i)) == kind
                    && fence(get(i)).is_none()
                    && !get(i).trim().starts_with("$$")
                    && !(i + 1 < lines.len() && setext(get(i + 1)).is_some())
                {
                    body_end = lines[i].end;
                    i += 1;
                }
            }
            if kind == BlockKind::Definition {
                while i < lines.len() && (get(i).starts_with("    ") || get(i).starts_with('\t')) {
                    body_end = lines[i].end;
                    i += 1;
                }
            }
            kind
        };
        blocks.push(Block {
            range: lines[start].start..lines[i - 1].next,
            body: body_start..body_end,
            lines: start..i,
            kind,
        });
    }
    blocks
}
