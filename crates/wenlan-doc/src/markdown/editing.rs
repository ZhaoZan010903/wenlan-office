use super::{BlockKind, Document, Patch, invalid};
use std::{io, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertBlock {
    Heading(u8),
    Paragraph,
    Task,
    Quote,
    Code,
    Table,
    Math,
    Diagram,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLine<'a> {
    pub number: usize,
    pub block: usize,
    pub bytes: Range<usize>,
    pub text: &'a str,
    pub eol: &'a str,
}
impl Document {
    /// Source viewport without allocating text or visiting lines outside the requested window.
    pub fn source_lines(&self, r: Range<usize>) -> io::Result<Vec<SourceLine<'_>>> {
        let lines = self
            .lines
            .get(r.clone())
            .ok_or_else(|| invalid("invalid source viewport"))?;
        Ok(lines
            .iter()
            .enumerate()
            .map(|(i, l)| SourceLine {
                number: r.start + i,
                block: self.block_at(l.start),
                bytes: l.start..l.end,
                text: &self.source[l.start..l.end],
                eol: &self.source[l.end..l.next],
            })
            .collect())
    }
    pub fn jump_heading(&mut self, i: usize) -> io::Result<()> {
        let b = self
            .blocks
            .get(i)
            .filter(|b| matches!(b.kind, BlockKind::Heading(_)))
            .ok_or_else(|| invalid("expected heading"))?;
        let pos = b.range.start;
        self.view.scroll_byte = pos;
        self.select(pos, pos)
    }
    /// Target the definition or one particular backlink (including repeated uses of a footnote).
    pub fn jump_reference(&mut self, label: &str, backlink: Option<usize>) -> io::Result<()> {
        let refs = self.references();
        let r = refs
            .get(&label.to_lowercase())
            .ok_or_else(|| invalid("undefined reference"))?;
        let dest = if let Some(i) = backlink {
            r.uses.get(i).ok_or_else(|| invalid("unknown backlink"))?
        } else {
            &r.definition
        };
        let pos = dest.start;
        self.view.scroll_byte = pos;
        self.select(pos, pos)
    }
    /// Apply a preview edit through its UTF-8 source anchors. Changes across ordinary styling
    /// boundaries touch each source text leaf separately, retaining surrounding authored markup.
    pub fn replace_presented(
        &mut self,
        block: usize,
        selection: Range<usize>,
        value: &str,
    ) -> io::Result<()> {
        if block >= self.blocks.len() {
            return Err(invalid("invalid block"));
        }
        let p = self
            .visible(block..block + 1)?
            .pop()
            .ok_or_else(|| invalid("block is folded"))?;
        if p.folded || p.text.get(selection.clone()).is_none() {
            return Err(invalid("invalid presented selection"));
        }
        let mut cursor = 0;
        let mut edits = Vec::new();
        for piece in &p.pieces {
            let end = cursor + piece.text.len();
            let a = selection.start.max(cursor);
            let b = selection.end.min(end);
            if a < b || selection.is_empty() && cursor <= a && a <= end {
                if piece.object {
                    return Err(invalid("enter the object's source before editing it"));
                }
                let raw = &self.source[piece.source.clone()];
                let bias = if raw == piece.text {
                    0
                } else {
                    raw.find(&piece.text)
                        .ok_or_else(|| invalid("edit the original escaped source"))?
                };
                let left = piece.source.start + bias + a - cursor;
                let right = piece.source.start + bias + b - cursor;
                edits.push(Patch {
                    range: left..right,
                    text: if edits.is_empty() {
                        value.into()
                    } else {
                        String::new()
                    },
                });
                if selection.is_empty() {
                    break;
                }
            }
            cursor = end;
        }
        // Remove both delimiters when all children of a style are removed. Leave the first
        // child's surrounding style intact if the replacement inherits it.
        if !selection.is_empty() {
            for mark in p.marks.iter().rev() {
                let inside = |range: &Range<usize>| {
                    mark.range.start <= range.start && range.end <= mark.range.end
                };
                let removed: Vec<_> = p
                    .pieces
                    .iter()
                    .filter(|piece| inside(&piece.source))
                    .collect();
                if removed.is_empty()
                    || removed.iter().any(|piece| {
                        !edits.iter().any(|e| {
                            e.range.start <= piece.source.start && e.range.end >= piece.source.end
                        })
                    })
                {
                    continue;
                }
                if !value.is_empty() && edits.first().is_some_and(|e| inside(&e.range)) {
                    continue;
                }
                edits.retain(|e| !inside(&e.range));
                edits.push(Patch {
                    range: mark.range.clone(),
                    text: String::new(),
                });
                edits.sort_by_key(|e| e.range.start);
            }
        }
        if edits.is_empty() && selection == (0..0) {
            return self.replace(
                self.blocks[block].body.start..self.blocks[block].body.start,
                value,
            );
        }
        let caret = edits
            .first()
            .ok_or_else(|| invalid("missing source anchor"))?
            .range
            .start
            + value.len();
        self.transaction(edits, caret, caret)
    }
    /// Replace a typed slash command with Markdown using the author's newline convention.
    pub fn insert_block(&mut self, command: Range<usize>, kind: InsertBlock) -> io::Result<()> {
        let eol = self
            .lines
            .iter()
            .find(|l| l.end < l.next)
            .map_or("\n", |l| &self.source[l.end..l.next]);
        let (s, offset) = match kind {
            InsertBlock::Heading(n) if (1..=6).contains(&n) => {
                (format!("{} ", "#".repeat(n as usize)), n as usize + 1)
            }
            InsertBlock::Heading(_) => return Err(invalid("heading must have level 1..6")),
            InsertBlock::Paragraph => (String::new(), 0),
            InsertBlock::Task => ("- [ ] ".into(), 6),
            InsertBlock::Quote => ("> ".into(), 2),
            InsertBlock::Code => (format!("```{eol}{eol}```"), 3 + eol.len()),
            InsertBlock::Math => (["$$", eol, eol, "$$"].concat(), 2 + eol.len()),
            InsertBlock::Table => (format!("|   |   |{eol}| --- | --- |{eol}|   |   |"), 2),
            InsertBlock::Diagram => (
                format!("```mermaid{eol}flowchart LR{eol}A --> B{eol}```"),
                10 + eol.len(),
            ),
        };
        let caret = command.start + offset;
        self.transaction(
            vec![Patch {
                range: command,
                text: s,
            }],
            caret,
            caret,
        )
    }
}
