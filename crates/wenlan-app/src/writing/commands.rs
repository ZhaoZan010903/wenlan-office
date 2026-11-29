use super::*;
use markdown::InsertBlock;

pub(super) fn clipboard_projection(
    source: String,
    with_html: bool,
) -> io::Result<(String, String)> {
    let mut doc = markdown::Document::open_with_disk(source, false)?;
    let mut lines = vec![];
    let mut plain = String::new();
    for block in doc.print_blocks(0..doc.blocks().len())? {
        let raw = &doc.source()[block.range.clone()];
        if matches!(block.kind, BlockKind::Paragraph) && block.marks.is_empty() {
            plain.push_str(raw.trim_end_matches(['\r', '\n']));
        } else {
            plain.push_str(&block.text);
        }
        // The projection omits paragraph terminators. Preserve the original
        // separators, blank lines, and final newline in a plain-text paste.
        if !block.text.ends_with(['\r', '\n']) {
            if raw.ends_with("\r\n") {
                plain.push_str("\r\n");
            } else if raw.ends_with('\n') {
                plain.push('\n');
            } else if raw.ends_with('\r') {
                plain.push('\r');
            }
        }
        if !with_html {
            continue;
        }
        let escape = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };
        let tag = match block.kind {
            BlockKind::Heading(n) => format!("h{n}"),
            BlockKind::Quote => "blockquote".into(),
            BlockKind::Fence { .. } => "pre".into(),
            _ => "p".into(),
        };
        let mut body = String::new();
        for piece in block.pieces {
            let mut val = escape(&piece.text);
            for mark in piece.marks.iter().rev() {
                use markdown::InlineKind::*;
                val = match mark {
                    Strong => format!("<strong>{val}</strong>"),
                    Emphasis => format!("<em>{val}</em>"),
                    Strike => format!("<del>{val}</del>"),
                    Underline => format!("<u>{val}</u>"),
                    Highlight => format!("<mark>{val}</mark>"),
                    Code => format!("<code>{val}</code>"),
                    Link(href)
                        if href.starts_with("https://")
                            || href.starts_with("http://")
                            || href.starts_with('#') =>
                    {
                        format!("<a href=\"{}\">{val}</a>", escape(href))
                    }
                    _ => val,
                };
            }
            body.push_str(&val);
        }
        if body.is_empty() {
            body = escape(&block.text);
        }
        lines.push(format!("<{tag}>{body}</{tag}>"));
    }
    Ok((plain, lines.join("\n")))
}

impl Writing {
    pub(super) fn toggle_mark(&mut self, mark: &str) -> io::Result<()> {
        let selection = self.selected();
        let Body::Markdown { doc, .. } = &mut self.body else {
            return Ok(());
        };
        let source = doc.source();
        let close = if mark == "<u>" { "</u>" } else { mark };
        let mut inner = selection.clone();
        while let Some((open, end)) = surrounding_mark(source, &inner) {
            if open == mark {
                let start = inner.start - open.len();
                let result = selection.start - open.len()..selection.end - open.len();
                let patch = markdown::Patch {
                    text: source[inner.clone()].into(),
                    range: start..inner.end + end.len(),
                };
                doc.transaction(vec![patch], result.start, result.end)?;
                self.changed();
                return Ok(());
            }
            inner = inner.start - open.len()..inner.end + end.len();
        }
        let start = selection.start + mark.len();
        let end = selection.end + mark.len();
        let patch = markdown::Patch {
            text: format!("{mark}{}{close}", &source[selection.clone()]),
            range: selection,
        };
        doc.transaction(vec![patch], start, end)?;
        self.changed();
        Ok(())
    }
    pub(super) fn clear_format(&mut self) -> io::Result<()> {
        let mut range = self.selected();
        if range.is_empty() {
            range = self.line(self.line_at(range.start))?;
        }
        let selected = range.clone();
        if let Some(source) = self.source() {
            while let Some((open, close)) = surrounding_mark(source, &range) {
                range = range.start - open.len()..range.end + close.len();
            }
        }
        let clean = clipboard_projection(self.slice(selected.clone())?, false)?.0;
        if selected != range || self.source().and_then(|s| s.get(range.clone())) != Some(&clean) {
            self.replace(range, &clean)?;
        }
        Ok(())
    }
    pub(super) fn style_paragraph(&mut self, prefix: &str) -> io::Result<()> {
        let line = self.line(self.line_at(self.selection().1))?;
        let text = self.slice(line.clone())?;
        let front = text.trim_start_matches('#');
        let level = text.len() - front.len();
        let removed = if (1..=6).contains(&level) && front.starts_with(' ') {
            level + 1
        } else {
            0
        };
        self.replace(line.start..line.start + removed, prefix)
    }
    pub(super) fn insert_structure(&mut self, kind: InsertBlock) -> io::Result<()> {
        match kind {
            InsertBlock::Paragraph => self.style_paragraph(""),
            InsertBlock::Heading(n) => {
                self.style_paragraph(&format!("{} ", "#".repeat(usize::from(n.clamp(1, 6)))))
            }
            _ => {
                let range = self.selected();
                if let Body::Markdown { doc, .. } = &mut self.body {
                    if kind == InsertBlock::Code && doc.view.mode == Mode::Preview {
                        insert_code_block(doc, range)?;
                    } else {
                        doc.insert_block(range, kind)?;
                    }
                    self.changed();
                }
                Ok(())
            }
        }
    }
    pub(super) fn add_footnote(&mut self) -> io::Result<()> {
        let range = self.selected();
        let Body::Markdown { doc, .. } = &mut self.body else {
            return Ok(());
        };
        let mut n = 1;
        while doc.source().contains(&format!("[^{n}]")) {
            n += 1;
        }
        let reference = format!("[^{n}]");
        let def = format!("\n\n{reference}: ");
        let end = doc.source().len();
        let mut patches = vec![markdown::Patch {
            range: range.end..range.end,
            text: reference.clone(),
        }];
        if range.end == end {
            patches[0].text.push_str(&def);
        } else {
            patches.push(markdown::Patch {
                range: end..end,
                text: def.clone(),
            });
        }
        let caret = end + reference.len() + def.len();
        doc.transaction(patches, caret, caret)?;
        self.changed();
        Ok(())
    }
}

pub(super) fn markdown_eol(doc: &markdown::Document) -> &'static str {
    let tail = doc
        .line_range(0)
        .and_then(|r| doc.source().get(r.end..))
        .unwrap_or("");
    if tail.starts_with("\r\n") {
        "\r\n"
    } else if tail.starts_with('\r') {
        "\r"
    } else {
        "\n"
    }
}

fn insert_code_block(doc: &mut markdown::Document, mut range: Range<usize>) -> io::Result<()> {
    let source = doc.source();
    let eol = markdown_eol(doc);
    let mut previous_closer = None;
    if range.is_empty()
        && let Some(block) = doc.blocks().get(doc.block_at(range.start))
        && let BlockKind::Fence { closed, .. } = &block.kind
    {
        // A Ribbon insertion inside a fence creates its next sibling. Preserve the old source,
        // including the existing closing line's terminator and any following paragraph.
        let last = doc
            .line_range(block.lines.end.saturating_sub(1))
            .ok_or_else(|| invalid("代码块位置已改变"))?;
        range = last.end..last.end;
        if !closed && let Some(opening) = doc.line_range(block.lines.start) {
            let opening = source[opening].trim_start();
            previous_closer = opening.as_bytes().first().map(|marker| {
                let len = opening.bytes().take_while(|b| b == marker).count();
                &opening[..len]
            });
        }
    }
    let mut text = String::new();
    if range.start != 0 && !source[..range.start].ends_with(['\r', '\n']) {
        text.push_str(eol);
    }
    if let Some(closer) = previous_closer {
        text.push_str(closer);
        text.push_str(eol);
    }
    text.push_str("```");
    text.push_str(eol);
    let caret = range.start + text.len();
    text.push_str(eol);
    text.push_str("```");
    if range.end < source.len() && !source[range.end..].starts_with(['\r', '\n']) {
        text.push_str(eol);
    }
    doc.transaction(vec![markdown::Patch { range, text }], caret, caret)
}

/// The selection stays inside its delimiters after applying a toolbar style.
/// Consume the longest pair first so italic toggles independently of bold.
pub(super) fn surrounding_mark(
    source: &str,
    range: &Range<usize>,
) -> Option<(&'static str, &'static str)> {
    let before = source.get(..range.start)?;
    let after = source.get(range.end..)?;
    [
        ("**", "**"),
        ("*", "*"),
        ("<u>", "</u>"),
        ("~~", "~~"),
        ("==", "=="),
        ("`", "`"),
    ]
    .into_iter()
    .find(|(open, close)| before.ends_with(open) && after.starts_with(close))
}
