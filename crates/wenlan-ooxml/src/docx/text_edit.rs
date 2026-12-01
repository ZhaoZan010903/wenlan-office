//! Run-preserving operations use UTF-8 byte offsets in the paragraph text.
use super::*;
use std::ops::Range;
pub(in crate::docx) fn control(e: &Element) -> Option<char> {
    if e.is("w", "tab") {
        Some('\t')
    } else if e.is("w", "cr")
        || e.is("w", "br") && matches!(e.attr("w:type"), None | Some("textWrapping"))
    {
        Some('\n')
    } else {
        None
    }
}
fn opaque(e: &Element) -> bool {
    e.is("w", "pPr")
        || e.is("w", "rPr")
        || e.is("w", "drawing")
        || e.is("w", "pict")
        || e.is("w", "del")
        || e.is("m", "oMath")
}
fn text(p: &Element) -> String {
    fn walk(e: &Element, out: &mut String) {
        if e.is("mc", "AlternateContent") {
            if let Some(branch) = e.alternate_branch() {
                walk(branch, out);
            }
            return;
        }
        if e.is("w", "t") {
            out.push_str(&e.text());
        } else if let Some(c) = control(e) {
            out.push(c);
        } else if !opaque(e) {
            for child in e.elements() {
                walk(child, out)
            }
        }
    }
    let mut out = String::new();
    walk(p, &mut out);
    out
}
fn insert_tokens(value: &str, dest: &mut Vec<Content>) {
    let mut start = 0;
    for (i, c) in value
        .char_indices()
        .filter(|(_, c)| matches!(c, '\t' | '\n'))
    {
        if i > start {
            dest.push(Content::Element(
                Element::word("t")
                    .with_attr("xml:space", "preserve")
                    .with_text(&value[start..i]),
            ));
        }
        dest.push(Content::Element(Element::word(if c == '\t' {
            "tab"
        } else {
            "br"
        })));
        start = i + 1;
    }
    if start < value.len() {
        dest.push(Content::Element(
            Element::word("t")
                .with_attr("xml:space", "preserve")
                .with_text(&value[start..]),
        ));
    }
}
fn validate(p: &Element, range: &Range<usize>) -> io::Result<()> {
    if text(p).get(range.clone()).is_none() {
        return Err(invalid("paragraph range is not a UTF-8 boundary"));
    }
    Ok(())
}
struct StoryPoint {
    child: usize,
    byte: usize,
    position: Position,
}

fn story_point(container: &Element, mut byte: usize) -> io::Result<StoryPoint> {
    for (paragraph, (child, p)) in container
        .children
        .iter()
        .enumerate()
        .filter_map(|(i, n)| n.as_element().filter(|e| e.is("w", "p")).map(|p| (i, p)))
        .enumerate()
    {
        let value = text(p);
        if byte <= value.len() {
            let prefix = value
                .get(..byte)
                .ok_or_else(|| invalid("invalid story byte boundary"))?;
            return Ok(StoryPoint {
                child,
                byte,
                position: Position {
                    paragraph,
                    character: prefix.chars().count(),
                },
            });
        }
        byte -= value.len() + 1;
    }
    Err(invalid("offset outside Word story"))
}

impl Document {
    /// Map the flattened cell text back to its native paragraph, including soft breaks in runs.
    pub fn story_position(container: &Element, byte: usize) -> io::Result<Position> {
        Ok(story_point(container, byte)?.position)
    }

    /// Edit direct paragraphs of a cell without losing run styles or consuming nested tables.
    pub fn splice_cell_text(
        cell: &mut Element,
        range: Range<usize>,
        replacement: &str,
    ) -> io::Result<()> {
        if !cell.is("w", "tc") || range.start > range.end {
            return Err(invalid("invalid table cell range"));
        }
        let lines: Vec<_> = replacement.split('\n').collect();
        if cell.child("w", "p").is_none() && range == (0..0) {
            let mut first = Element::word("p");
            let rest = Self::splice_paragraph_lines(&mut first, 0..0, &lines)?;
            cell.push(first);
            for p in rest {
                cell.push(p);
            }
            return Ok(());
        }
        let start = story_point(cell, range.start)?;
        let end = story_point(cell, range.end)?;
        let mut merged = cell.children[start.child]
            .as_element()
            .ok_or_else(|| invalid("missing first paragraph"))?
            .clone();
        let mut last_properties = None;
        let mut local = start.byte..end.byte;
        if start.child != end.child {
            let finish = text(&merged).len();
            Self::splice_text(&mut merged, start.byte..finish, "")?;
            for (i, node) in cell.children[start.child + 1..=end.child]
                .iter()
                .enumerate()
            {
                let Some(p) = node.as_element() else { continue };
                if !p.is("w", "p") {
                    return Err(invalid(
                        "cell edit crosses a nested table or structured content",
                    ));
                }
                let mut tail = p.clone();
                let limit = if start.child + 1 + i == end.child {
                    last_properties = p.child("w", "pPr").cloned();
                    end.byte
                } else {
                    text(p).len()
                };
                Self::splice_text(&mut tail, 0..limit, "")?;
                merged.children.extend(
                    tail.children
                        .into_iter()
                        .filter(|c| !c.as_element().is_some_and(|e| e.is("w", "pPr"))),
                );
            }
            local.end = start.byte;
        }
        let mut tails = Self::splice_paragraph_lines(&mut merged, local, &lines)?;
        if start.child != end.child
            && let Some(last) = tails.last_mut()
        {
            last.children
                .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "pPr")));
            if let Some(pr) = last_properties {
                last.children.insert(0, Content::Element(pr));
            }
        }
        for i in (start.child + 1..=end.child).rev() {
            if cell.children[i].as_element().is_some() {
                cell.children.remove(i);
            }
        }
        cell.children[start.child] = Content::Element(merged);
        cell.children.splice(
            start.child + 1..start.child + 1,
            tails.into_iter().map(Content::Element),
        );
        Ok(())
    }

    /// Visible UTF-8 offsets include tabs and soft line breaks as single characters.
    pub fn paragraph_text(paragraph: &Element) -> String {
        text(paragraph)
    }
    /// Runs in the editable story, following the selected compatibility branch.
    pub fn visible_runs(p: &Element) -> Vec<&Element> {
        fn walk<'a>(p: &'a Element, out: &mut Vec<&'a Element>) {
            if p.is("w", "r") {
                out.push(p);
            } else if p.is("mc", "AlternateContent") {
                if let Some(branch) = p.alternate_branch() {
                    walk(branch, out);
                }
            } else if !opaque(p) {
                for n in p.elements() {
                    walk(n, out);
                }
            }
        }
        let mut result = Vec::new();
        walk(p, &mut result);
        result
    }
    pub fn splice_text(p: &mut Element, range: Range<usize>, replacement: &str) -> io::Result<()> {
        validate(p, &range)?;
        fn visit(
            e: &mut Element,
            at: &mut usize,
            range: &Range<usize>,
            replacement: &str,
            inserted: &mut bool,
        ) {
            if e.is("mc", "AlternateContent") {
                if let Some(i) = e.alternate_index()
                    && let Some(branch) = e.children[i].as_element_mut()
                {
                    visit(branch, at, range, replacement, inserted);
                }
                return;
            }
            let mut children = Vec::with_capacity(e.children.len());
            for item in std::mem::take(&mut e.children) {
                let Content::Element(mut child) = item else {
                    children.push(item);
                    continue;
                };
                if child.is("w", "t") || control(&child).is_some() {
                    let original = text(&child);
                    let start = *at;
                    *at += original.len();
                    if range.is_empty() && !*inserted && start <= range.start && range.start <= *at
                        || start < range.end && *at > range.start
                    {
                        let a = range.start.saturating_sub(start).min(original.len());
                        let b = range.end.saturating_sub(start).min(original.len());
                        let insertion = if *inserted { "" } else { replacement };
                        *inserted = true;
                        if child.is("w", "t") && !insertion.contains(['\t', '\n']) {
                            let updated =
                                format!("{}{insertion}{}", &original[..a], &original[b..]);
                            if updated != original {
                                child.set_text(updated);
                                child.set_attr("xml:space", "preserve");
                            }
                            children.push(Content::Element(child));
                            continue;
                        }
                        let fragment = |value: &str| {
                            let mut part = child.clone();
                            if part.is("w", "t") && value != original {
                                part.set_text(value);
                                part.set_attr("xml:space", "preserve");
                            }
                            Content::Element(part)
                        };
                        if a > 0 {
                            children.push(fragment(&original[..a]));
                        }
                        insert_tokens(insertion, &mut children);
                        if b < original.len() {
                            children.push(fragment(&original[b..]));
                        }
                        continue;
                    }
                } else if !opaque(&child) {
                    visit(&mut child, at, range, replacement, inserted);
                }
                children.push(Content::Element(child));
            }
            e.children = children;
        }
        let mut inserted = false;
        visit(p, &mut 0, &range, replacement, &mut inserted);
        if !inserted && !replacement.is_empty() {
            let mut run = Element::word("r");
            insert_tokens(replacement, &mut run.children);
            p.push(run);
        }
        Ok(())
    }
    pub fn divide_paragraph(
        before: &mut Element,
        after: &mut Element,
        cut: Range<usize>,
    ) -> io::Result<()> {
        validate(before, &cut)?;
        fn check_alternates(p: &Element, at: &mut usize, cut: &Range<usize>) -> io::Result<()> {
            if p.is("mc", "AlternateContent") {
                let begin = *at;
                *at += text(p).len();
                if [cut.start, cut.end]
                    .into_iter()
                    .any(|i| begin < i && i < *at)
                {
                    return Err(invalid(
                        "cannot split unsupported alternate representations at an interior offset",
                    ));
                }
            } else if p.is("w", "t") {
                *at += p.text().len();
            } else if control(p).is_some() {
                *at += 1;
            } else if !opaque(p) {
                for child in p.elements() {
                    check_alternates(child, at, cut)?;
                }
            }
            Ok(())
        }
        check_alternates(before, &mut 0, &cut)?;
        fn divide(e: &mut Element, tail: &mut Element, at: &mut usize, cut: &Range<usize>) {
            let mut left = Vec::new();
            let mut right = Vec::new();
            for item in std::mem::take(&mut e.children) {
                match item {
                    Content::Element(el) if el.is("mc", "AlternateContent") => {
                        let begin = *at;
                        *at += text(&el).len();
                        if *at <= cut.start {
                            left.push(Content::Element(el));
                        } else if begin >= cut.end {
                            right.push(Content::Element(el));
                        }
                    }
                    Content::Element(el) if control(&el).is_some() => {
                        if *at < cut.start {
                            left.push(Content::Element(el));
                        } else if *at >= cut.end {
                            right.push(Content::Element(el));
                        }
                        *at += 1;
                    }
                    Content::Element(mut el) if el.is("w", "t") => {
                        let original = el.text();
                        let a = cut.start.saturating_sub(*at).min(original.len());
                        let b = cut.end.saturating_sub(*at).min(original.len());
                        *at += original.len();
                        if a != 0 {
                            let mut first = el.clone();
                            first.set_text(&original[..a]);
                            first.set_attr("xml:space", "preserve");
                            left.push(Content::Element(first));
                        }
                        if b < original.len() {
                            el.set_text(&original[b..]);
                            el.set_attr("xml:space", "preserve");
                            right.push(Content::Element(el));
                        }
                    }
                    Content::Element(el) if el.is("w", "pPr") || el.is("w", "rPr") => {
                        let mut first = el.clone();
                        if first.is("w", "pPr") {
                            // The old section still ends at the last (right-hand) paragraph.
                            first
                                .children
                                .retain(|c| !c.as_element().is_some_and(|p| p.is("w", "sectPr")));
                        }
                        left.push(Content::Element(first));
                        right.push(Content::Element(el));
                    }
                    Content::Element(mut el) if !opaque(&el) && !text(&el).is_empty() => {
                        let mut rest = el.clone();
                        divide(&mut el, &mut rest, at, cut);
                        if el.elements().any(|c| !c.is("w", "rPr")) {
                            left.push(Content::Element(el));
                        }
                        if rest.elements().any(|c| !c.is("w", "rPr")) {
                            right.push(Content::Element(rest));
                        }
                    }
                    other if *at < cut.start => left.push(other),
                    other => right.push(other),
                }
            }
            e.children = left;
            tail.children = right;
        }
        divide(before, after, &mut 0, &cut);
        after.remove_attr("w14:paraId");
        after.remove_attr("w14:textId");
        Ok(())
    }

    /// Replace a range in one paragraph; return any subsequent paragraphs for insertion
    /// into the same story. The suffix and its inline objects appear exactly once.
    pub fn splice_paragraph_lines(
        p: &mut Element,
        range: Range<usize>,
        lines: &[&str],
    ) -> io::Result<Vec<Element>> {
        let (first, rest) = lines
            .split_first()
            .ok_or_else(|| invalid("empty line sequence"))?;
        let mut cursor = range.start + first.len();
        Self::splice_text(p, range, first)?;
        let mut tails: Vec<Element> = Vec::with_capacity(rest.len());
        for &line in rest {
            let head = match tails.last_mut() {
                Some(last) => last,
                None => &mut *p,
            };
            let mut next = head.clone();
            Self::divide_paragraph(head, &mut next, cursor..cursor)?;
            Self::splice_text(&mut next, 0..0, line)?;
            cursor = line.len();
            tails.push(next);
        }
        Ok(tails)
    }
    pub fn style_range(
        p: &mut Element,
        sel: Range<usize>,
        apply: &mut impl FnMut(&mut Element) -> io::Result<()>,
    ) -> io::Result<()> {
        validate(p, &sel)?;
        let mut at = 0;
        let mut applied = false;
        fn visit(
            p: &mut Element,
            at: &mut usize,
            sel: &Range<usize>,
            apply: &mut impl FnMut(&mut Element) -> io::Result<()>,
            applied: &mut bool,
        ) -> io::Result<()> {
            if p.is("mc", "AlternateContent") {
                if let Some(i) = p.alternate_index()
                    && let Some(branch) = p.children[i].as_element_mut()
                {
                    visit(branch, at, sel, apply, applied)?;
                }
                return Ok(());
            }
            let mut out = Vec::new();
            for mut item in std::mem::take(&mut p.children) {
                if let Some(r) = item.as_element_mut() {
                    if r.is("w", "r") {
                        let text = text(r);
                        let start = *at;
                        *at += text.len();
                        let relevant = if sel.is_empty() {
                            start <= sel.start && sel.start <= *at && !*applied
                        } else {
                            start < sel.end && *at > sel.start
                        };
                        if relevant {
                            *applied = true;
                            let a = sel.start.saturating_sub(start).min(text.len());
                            let b = sel.end.saturating_sub(start).min(text.len());
                            if !sel.is_empty() && (a > 0 || b < text.len()) {
                                let mut after = r.clone();
                                Document::divide_paragraph(r, &mut after, b..b)?;
                                let mut middle = r.clone();
                                Document::divide_paragraph(r, &mut middle, a..a)?;
                                if a != 0 {
                                    out.push(Content::Element(r.clone()));
                                }
                                apply(&mut middle)?;
                                out.push(Content::Element(middle));
                                if b < text.len() {
                                    out.push(Content::Element(after));
                                }
                                continue;
                            }
                            apply(r)?;
                        }
                    } else if !opaque(r) {
                        visit(r, at, sel, apply, applied)?;
                    }
                }
                out.push(item);
            }
            p.children = out;
            Ok(())
        }
        visit(p, &mut at, &sel, apply, &mut applied)?;
        if !applied {
            let mut r = super::super::run("");
            apply(&mut r)?;
            p.push(r);
        }
        Ok(())
    }
    /// Move the second paragraph's inline XML exactly once, retaining its run properties.
    pub fn merge_paragraphs(&mut self, left: usize) -> io::Result<()> {
        self.check_editable()?;
        let body = self.body_mut();
        let blocks: Vec<_> = body
            .children
            .iter()
            .enumerate()
            .filter(|(_, n)| n.as_element().is_some())
            .map(|(i, _)| i)
            .collect();
        let (Some(&a), Some(&b)) = (blocks.get(left), blocks.get(left + 1)) else {
            return Err(invalid("missing adjacent paragraph"));
        };
        for i in [a, b] {
            let p = body.children[i]
                .as_element()
                .ok_or_else(|| invalid("invalid paragraph"))?;
            if !p.is("w", "p")
                || p.child("w", "pPr")
                    .is_some_and(|n| n.child("w", "sectPr").is_some())
            {
                return Err(invalid("cannot merge across a section or table"));
            }
        }
        let Content::Element(mut tail) = body.children.remove(b) else {
            return Err(invalid("invalid paragraph"));
        };
        let head = body.children[a]
            .as_element_mut()
            .ok_or_else(|| invalid("invalid paragraph"))?;
        head.children.extend(
            tail.children
                .drain(..)
                .filter(|c| !c.as_element().is_some_and(|v| v.is("w", "pPr"))),
        );
        Ok(())
    }
}
