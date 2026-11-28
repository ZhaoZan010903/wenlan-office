use super::{
    Hit, Location,
    scan::{self, Ns, Tag},
};
use crate::{
    opc::invalid,
    preserve::xml::{Edit, tag_edit},
};
use std::{
    io::{self, Read},
    ops::Range,
};

struct Run {
    text: Range<usize>,
    head: Range<usize>,
    body: Range<usize>,
    tag: String,
    preserve_space: bool,
}
#[derive(Default)]
pub(super) struct Group {
    pub text: String,
    runs: Vec<Run>,
}
impl Group {
    pub fn add(&mut self, tag: &Tag) {
        if tag.empty || tag.text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(&tag.text);
        self.runs.push(Run {
            text: start..self.text.len(),
            head: tag.head.clone(),
            body: tag.head.end..tag.close,
            tag: tag.raw.clone(),
            preserve_space: tag.attr("xml:space") == Some("preserve"),
        });
    }
    /// Walk in UTF-8 byte coordinates. A match is emitted into its first run;
    /// every surviving suffix stays in its original run.
    pub fn edits(&self, needle: &str, new: &str, budget: u64) -> io::Result<Vec<Edit>> {
        let count = self.text.matches(needle).count();
        if count == 0 {
            return Ok(vec![]);
        }
        let size = self
            .text
            .len()
            .checked_add(
                count
                    .checked_mul(new.len().saturating_sub(needle.len()))
                    .ok_or_else(|| invalid("replacement expansion overflow"))?,
            )
            .ok_or_else(|| invalid("replacement expansion overflow"))?;
        if size as u64 > budget {
            return Err(invalid("replacement exceeds part budget"));
        }
        let mut next = self.text.match_indices(needle).peekable();
        let mut through = 0;
        let mut edits = Vec::new();
        let mut emitted = 0u64;
        for run in &self.runs {
            let mut out = String::new();
            let mut at = run.text.start.max(through).min(run.text.end);
            while let Some(&(pos, _)) = next.peek() {
                if pos >= run.text.end {
                    break;
                }
                out.push_str(&self.text[at..pos]);
                out.push_str(new);
                through = pos + needle.len();
                at = through.min(run.text.end);
                next.next();
            }
            out.push_str(&self.text[at..run.text.end]);
            if out == self.text[run.text.clone()] {
                continue;
            }
            if !run.preserve_space
                && (out.starts_with(char::is_whitespace) || out.ends_with(char::is_whitespace))
            {
                edits.push(Edit {
                    range: run.head.clone(),
                    data: tag_edit(run.tag.as_bytes(), &[("xml:space", Some("preserve"))])?,
                });
            }
            // Bound the escaped bytes before allocating; ampersands and carriage
            // returns in a long replacement can grow fivefold on the wire.
            emitted += out
                .bytes()
                .map(|b| match b {
                    b'&' | b'\r' => 5u64,
                    b'<' | b'>' => 4,
                    _ => 1,
                })
                .sum::<u64>();
            if emitted > budget {
                return Err(invalid("escaped replacement exceeds part budget"));
            }
            let escaped = quick_xml::escape::partial_escape(&out).replace('\r', "&#13;");
            edits.push(Edit {
                range: run.body.clone(),
                data: escaped,
            });
        }
        Ok(edits)
    }
}
pub(super) fn hits(
    text: &str,
    needle: &str,
    part: &str,
    location: &Location,
    notify: &mut impl FnMut(Hit) -> io::Result<()>,
) -> io::Result<u64> {
    let mut count = 0;
    for (at, _) in text.match_indices(needle) {
        let end = at + needle.len();
        let start = text[..at]
            .char_indices()
            .rev()
            .nth(24)
            .map_or(0, |(i, _)| i);
        let stop = text[end..]
            .char_indices()
            .nth(25)
            .map_or(text.len(), |(i, _)| end + i);
        notify(Hit {
            part: part.into(),
            location: location.clone(),
            utf8: at..end,
            context: text[start..stop].to_owned(),
        })?;
        count += 1;
    }
    Ok(count)
}

pub(super) fn paragraphs(
    source: impl Read,
    word: bool,
    mut sink: impl FnMut(Location, Group) -> io::Result<()>,
) -> io::Result<()> {
    let ns = if word { Ns::Word } else { Ns::Drawing };
    let mut field_depth = 0u32;
    let mut paragraph = 0;
    let mut segment = 0;
    let mut ordinal = 0;
    let mut parents = Vec::new();
    let mut group = Group::default();
    scan::walk(source, |open, path| {
        let n = path.last().ok_or_else(|| invalid("missing XML element"))?;
        if open && path.len() == 1 {
            let valid = if word {
                n.ns == Ns::Word
                    && matches!(
                        n.local.as_str(),
                        "document" | "hdr" | "ftr" | "footnotes" | "endnotes"
                    )
            } else {
                n.ns == Ns::Presentation && matches!(n.local.as_str(), "sld" | "notes")
            };
            if !valid {
                return Err(invalid("unexpected text story root"));
            }
        }
        let mut flush = |group: &mut Group, paragraph, segment: &mut usize| {
            if !group.text.is_empty() {
                sink(
                    Location::Paragraph {
                        number: paragraph,
                        segment: *segment,
                    },
                    std::mem::take(group),
                )?;
                *segment += 1;
            }
            Ok::<_, io::Error>(())
        };
        // Use the innermost paragraph so nested text-box paragraphs cannot
        // accidentally join ordinary body runs on either side of an anchor.
        let Some(p) = path.iter().rposition(|n| n.is(ns, "p")) else {
            return Ok(());
        };
        let foreign_container = path[..p].iter().any(|n| n.ns == Ns::Other);
        let blocked = foreign_container
            || path[..p].iter().any(|n| {
                n.ns == Ns::Word
                    && matches!(
                        n.local.as_str(),
                        "del" | "moveFrom" | "ins" | "moveTo" | "fldSimple" | "sdt"
                    )
            });
        if p + 1 == path.len() {
            flush(&mut group, paragraph, &mut segment)?;
            if open {
                parents.push((paragraph, segment));
                ordinal += 1;
                paragraph = ordinal;
                segment = 0
            } else {
                (paragraph, segment) = parents
                    .pop()
                    .ok_or_else(|| invalid("unbalanced paragraph"))?
            }
            return Ok(());
        }
        // A field delimiter may live inside an insertion or a content control
        // while its cached result falls in an ordinary run or a later paragraph.
        if word && !foreign_container && open && n.is(ns, "fldChar") {
            flush(&mut group, paragraph, &mut segment)?;
            match n.attr("w:fldCharType") {
                Some("begin") => field_depth += 1,
                Some("end") => {
                    field_depth = field_depth
                        .checked_sub(1)
                        .ok_or_else(|| invalid("orphan field end"))?
                }
                Some("separate") if field_depth > 0 => (),
                _ => return Err(invalid("ambiguous complex Word field boundary")),
            }
            return Ok(());
        }
        if blocked {
            return Ok(());
        }
        let tail = &path[p + 1..];
        if n.is(ns, "hyperlink") && tail.len() == 1 {
            return flush(&mut group, paragraph, &mut segment);
        }
        let tail = if word && tail[0].is(ns, "hyperlink") {
            &tail[1..]
        } else {
            tail
        };
        if tail.is_empty() {
            return Ok(());
        }
        if tail.len() == 1
            && tail[0].ns == ns
            && matches!(
                tail[0].local.as_str(),
                "pPr"
                    | "r"
                    | "proofErr"
                    | "bookmarkStart"
                    | "bookmarkEnd"
                    | "commentRangeStart"
                    | "commentRangeEnd"
            )
        {
            return Ok(());
        }
        if tail[0].is(ns, "pPr") {
            return Ok(());
        }
        if !tail[0].is(ns, "r") {
            if open && tail.len() == 1 {
                flush(&mut group, paragraph, &mut segment)?
            }
            return Ok(());
        }
        if tail.len() != 2 || n.is(ns, "rPr") {
            return Ok(());
        }
        if n.is(ns, "t") && field_depth == 0 {
            if !open {
                if n.opaque {
                    flush(&mut group, paragraph, &mut segment)?
                } else {
                    group.add(n)
                }
            }
            return Ok(());
        }
        if open {
            flush(&mut group, paragraph, &mut segment)?;
        }
        Ok(())
    })?;
    if field_depth != 0 {
        return Err(invalid("unterminated complex Word field"));
    }
    Ok(())
}
