use super::*;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Position {
    pub paragraph: usize,
    pub character: usize,
}
#[derive(Clone, Debug)]
pub struct Reviewer<'a> {
    pub author: &'a str,
    pub date: &'a str,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Accept,
    Reject,
}
fn revision(e: &Element) -> bool {
    e.is("w", "del") || e.is("w", "ins")
}
fn remove_content(e: &Element, decision: Decision) -> bool {
    e.is("w", "del") == (decision == Decision::Accept)
}
fn paragraph_mark(e: &Element) -> Option<&Element> {
    e.child("w", "pPr")?
        .child("w", "rPr")?
        .elements()
        .find(|n| revision(n))
}
fn clean_empty_changes(e: &mut Element) {
    e.children
        .retain(|c| !c.as_element().is_some_and(|n| revision(n)))
}
fn resolve(el: &mut Element, decision: Decision) -> io::Result<()> {
    if el.elements().any(|e| {
        [
            "moveFrom",
            "moveTo",
            "cellDel",
            "cellIns",
            "cellMerge",
            "sectPrChange",
            "tblPrChange",
            "trPrChange",
            "tcPrChange",
        ]
        .iter()
        .any(|k| e.is("w", k))
    }) {
        return Err(invalid("complex structural revision is read-only"));
    }
    if el.is("w", "pPr") || el.is("w", "rPr") {
        let tag = format!("{}Change", el.local());
        if let Some(ch) = el.child("w", &tag) {
            if decision == Decision::Reject {
                let prior = ch
                    .child("w", el.local())
                    .ok_or_else(|| invalid("missing prior formatting in revision"))?
                    .clone();
                *el = prior;
            } else {
                el.children
                    .retain(|c| !c.as_element().is_some_and(|n| n.is("w", &tag)))
            }
        }
        // Paragraph mark decisions have already been inspected at the parent level.
        if el.is("w", "rPr") {
            clean_empty_changes(el);
        }
    }
    let mut items = vec![];
    let mut pending: Option<usize> = None;
    for item in std::mem::take(&mut el.children) {
        let Content::Element(mut n) = item else {
            items.push(item);
            continue;
        };
        if revision(&n) {
            if ["fldChar", "fldSimple", "sectPr", "tbl", "sdt"]
                .iter()
                .any(|name| !n.descendants("w", name).is_empty())
            {
                return Err(invalid(
                    "revision crosses a protected field, section or structured object",
                ));
            }
            if !remove_content(&n, decision) {
                if n.is("w", "del") {
                    rename_deleted(&mut n, false);
                }
                resolve(&mut n, decision)?;
                items.extend(n.children);
            }
            continue;
        }
        let boundary =
            n.is("w", "p") && paragraph_mark(&n).is_some_and(|m| remove_content(m, decision));
        if boundary
            && n.child("w", "pPr")
                .and_then(|p| p.child("w", "sectPr"))
                .is_some()
        {
            return Err(invalid("paragraph revision crosses section boundary"));
        }
        resolve(&mut n, decision)?;
        if let Some(idx) = pending.take() {
            if !n.is("w", "p")
                || n.child("w", "pPr")
                    .and_then(|p| p.child("w", "sectPr"))
                    .is_some()
            {
                return Err(invalid(
                    "paragraph revision crosses a non-paragraph object or section boundary",
                ));
            }
            let prior = items[idx]
                .as_element_mut()
                .ok_or_else(|| invalid("expected paragraph before mark"))?;
            n.children
                .retain(|c| !c.as_element().is_some_and(|p| p.is("w", "pPr")));
            prior.children.extend(n.children);
            if boundary {
                pending = Some(idx)
            }
        } else {
            if boundary {
                pending = Some(items.len())
            }
            items.push(Content::Element(n));
        }
    }
    if pending.is_some() {
        return Err(invalid(
            "paragraph mark revision without a following paragraph",
        ));
    }
    el.children = items;
    Ok(())
}
fn verify_field_boundaries(root: &Element, stack: &mut Vec<bool>, review: bool) -> io::Result<()> {
    if review && revision(root) && !stack.is_empty() {
        return Err(invalid("revision begins inside a complex field"));
    }
    if root.is("w", "fldChar") {
        match root.attr("w:fldCharType") {
            Some("begin") => stack.push(false),
            Some("separate") if stack.last() == Some(&false) => {
                *stack.last_mut().expect("field exists") = true
            }
            Some("end") if !stack.is_empty() => {
                stack.pop();
            }
            _ => return Err(invalid("malformed complex field boundary")),
        }
    }
    for c in root.elements() {
        if ["txbxContent", "footnote", "endnote", "comment", "fldSimple"]
            .iter()
            .any(|s| c.is("w", s))
        {
            validate_story_fields(c, review)?;
        } else {
            verify_field_boundaries(c, stack, review)?
        }
    }
    Ok(())
}
pub(super) fn validate_story_fields(root: &Element, review: bool) -> io::Result<()> {
    let mut stack = Vec::new();
    verify_field_boundaries(root, &mut stack, review)?;
    if !stack.is_empty() {
        return Err(invalid("unclosed Word field"));
    }
    Ok(())
}
fn resolve_story(root: &mut Element, decision: Decision) -> io::Result<()> {
    validate_story_fields(root, true)?;
    resolve(root, decision)
}
fn rename_deleted(n: &mut Element, delete: bool) {
    if delete && n.is("w", "t") {
        n.rename_local("delText")
    } else if !delete && n.is("w", "delText") {
        n.rename_local("t")
    }
    for c in n.elements_mut() {
        rename_deleted(c, delete)
    }
}
impl Document {
    /// Clear direct run formatting within one plain paragraph. Foreign review
    /// markers and embedded objects stop the transaction before publication.
    pub fn clear_run_format(
        &mut self,
        from: Position,
        to: Position,
        author: &str,
    ) -> io::Result<()> {
        self.check_editable()?;
        if from.paragraph != to.paragraph || from > to {
            return Err(invalid("format range must be within a paragraph"));
        }
        let mut staged = self.main.clone();
        let p = staged
            .child_mut("w", "body")
            .and_then(|b| {
                b.elements_mut()
                    .filter(|p| p.is("w", "p"))
                    .nth(from.paragraph)
            })
            .ok_or_else(|| invalid("missing paragraph"))?;
        if to.character > length(p) {
            return Err(invalid("format range outside paragraph"));
        }
        let mut result = vec![];
        let mut offset = 0;
        for c in std::mem::take(&mut p.children) {
            let Some(n) = c.as_element() else {
                result.push(c);
                continue;
            };
            let size = length(n);
            let lo = from.character.saturating_sub(offset).min(size);
            let hi = to.character.saturating_sub(offset).min(size);
            offset += size;
            if lo >= hi {
                result.push(c);
                continue;
            }
            if (!n.is("w", "r") && !n.is("w", "ins"))
                || (n.is("w", "ins") && n.attr("w:author") != Some(author))
                || n.descendants("w", "r")
                    .iter()
                    .any(|r| r.elements().any(|e| !e.is("w", "rPr") && !e.is("w", "t")))
            {
                return Err(invalid("formatting crosses protected content"));
            }
            if lo > 0 {
                result.push(Content::Element(fragment(n, 0, lo)?))
            }
            let mut mid = fragment(n, lo, hi)?;
            if mid.is("w", "r") {
                mid.children
                    .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "rPr")))
            } else {
                for r in mid.elements_mut() {
                    r.children
                        .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "rPr")))
                }
            }
            result.push(Content::Element(mid));
            if hi < size {
                result.push(Content::Element(fragment(n, hi, size)?))
            }
        }
        p.children = result;
        self.main = staged;
        Ok(())
    }
    pub fn resolve_revisions(&mut self, decision: Decision) -> io::Result<()> {
        self.check_editable()?;
        let mut root = self.main.clone();
        resolve_story(&mut root, decision)?;
        let mut stories = vec![];
        for (name, s) in &self.parts {
            if ["hdr", "ftr", "footnotes", "endnotes"]
                .iter()
                .any(|l| s.is("w", l))
            {
                let mut n = s.clone();
                resolve_story(&mut n, decision)?;
                stories.push((name.clone(), n));
            }
        }
        self.main = root;
        self.parts.extend(stories);
        Ok(())
    }
    pub fn set_tracking(&mut self, enabled: bool) -> io::Result<()> {
        self.check_editable()?;
        if !self.parts.values().any(|e| e.is("w", "settings")) {
            self.add_xml("settings", "word/settings.xml", Element::word("settings"))?;
        }
        let settings = self
            .parts
            .values_mut()
            .find(|e| e.is("w", "settings"))
            .ok_or_else(|| invalid("missing settings"))?;
        if let Some(track) = settings.child_mut("w", "trackRevisions") {
            if enabled {
                track.remove_attr("w:val");
            } else {
                settings
                    .children
                    .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "trackRevisions")));
            }
        } else if enabled {
            // CT_Settings places trackRevisions after revisionView and before
            // the remaining flags, protection, compatibility and extension data.
            let predecessors = [
                "writeProtection",
                "view",
                "zoom",
                "removePersonalInformation",
                "removeDateAndTime",
                "doNotDisplayPageBoundaries",
                "displayBackgroundShape",
                "printPostScriptOverText",
                "printFractionalCharacterWidth",
                "printFormsData",
                "embedTrueTypeFonts",
                "embedSystemFonts",
                "saveSubsetFonts",
                "saveFormsData",
                "mirrorMargins",
                "alignBordersAndEdges",
                "bordersDoNotSurroundHeader",
                "bordersDoNotSurroundFooter",
                "gutterAtTop",
                "hideSpellingErrors",
                "hideGrammaticalErrors",
                "activeWritingStyle",
                "proofState",
                "formsDesign",
                "attachedTemplate",
                "linkStyles",
                "stylePaneFormatFilter",
                "stylePaneSortMethod",
                "documentType",
                "mailMerge",
                "revisionView",
            ];
            let at = settings
                .children
                .iter()
                .position(|c| {
                    c.as_element()
                        .is_some_and(|e| !predecessors.iter().any(|n| e.is("w", n)))
                })
                .unwrap_or(settings.children.len());
            settings
                .children
                .insert(at, Content::Element(Element::word("trackRevisions")));
        }
        Ok(())
    }
    pub fn track_replace(
        &mut self,
        from: Position,
        to: Position,
        text: &str,
        reviewer: Reviewer<'_>,
    ) -> io::Result<()> {
        self.check_editable()?;
        let mut main = self.main.clone();
        ensure_prefix(&mut main)?;
        track_in_container(
            main.child_mut("w", "body")
                .ok_or_else(|| invalid("missing body"))?,
            from,
            to,
            text,
            reviewer,
            self.next_revision_id()?,
        )?;
        self.main = main;
        Ok(())
    }
    pub fn next_revision_id(&self) -> io::Result<i64> {
        let mut max: i64 = -1;
        for root in std::iter::once(&self.main).chain(self.parts.values()) {
            for k in ["ins", "del", "pPrChange", "rPrChange"] {
                for n in root.descendants("w", k) {
                    if let Some(id) = n.attr("w:id") {
                        max = max.max(id.parse().map_err(invalid)?);
                    }
                }
            }
        }
        max.checked_add(1)
            .ok_or_else(|| invalid("revision id overflow"))
    }
}
fn ensure_prefix(n: &mut Element) -> io::Result<()> {
    let ns = n.namespace_uri().to_owned();
    if n.attr("xmlns:w").is_some_and(|u| u != ns) {
        return Err(invalid("conflicting Word namespace binding"));
    }
    n.set_attr("xmlns:w", ns);
    Ok(())
}
struct Split {
    prefix: Vec<Content>,
    deleted: Vec<Content>,
    suffix: Vec<Content>,
    ppr: Option<Element>,
}
fn length(n: &Element) -> usize {
    Document::paragraph_text(n).chars().count()
}
pub(super) fn slice_run(r: &Element, start: usize, end: usize) -> io::Result<Element> {
    let mut out = r.clone();
    let mut offset = 0;
    out.children.retain_mut(|c| {
        let Some(n) = c.as_element_mut() else {
            return true;
        };
        if super::wave3::control(n).is_some() {
            let position = offset;
            offset += 1;
            return (start..end).contains(&position);
        }
        if !n.is("w", "t") {
            return true;
        }
        let value = n.text();
        let len = value.chars().count();
        let a = start.saturating_sub(offset).min(len);
        let b = end.saturating_sub(offset).min(len);
        offset += len;
        if a == b {
            return false;
        }
        if a != 0 || b != len {
            n.set_text(value.chars().skip(a).take(b - a).collect::<String>());
            n.set_attr("xml:space", "preserve");
        }
        true
    });
    Ok(out)
}
fn fragment(n: &Element, a: usize, b: usize) -> io::Result<Element> {
    if n.is("w", "r") {
        return slice_run(n, a, b);
    }
    let mut out = n.clone();
    out.children.clear();
    let mut offset = 0;
    for r in n.elements() {
        if !r.is("w", "r") {
            return Err(invalid("unsupported content in revision"));
        }
        let size = length(r);
        let l = a.saturating_sub(offset).min(size);
        let h = b.saturating_sub(offset).min(size);
        if l < h {
            out.push(slice_run(r, l, h)?)
        }
        offset += size;
    }
    Ok(out)
}
fn split_p(p: &Element, from: usize, to: usize, author: &str) -> io::Result<Split> {
    let mut s = Split {
        prefix: vec![],
        deleted: vec![],
        suffix: vec![],
        ppr: p.child("w", "pPr").cloned(),
    };
    let mut offset: usize = 0;
    for c in &p.children {
        let Some(n) = c.as_element() else {
            s.prefix.push(c.clone());
            continue;
        };
        if n.is("w", "pPr") {
            continue;
        }
        let start_marker = n.is("w", "commentRangeStart") || n.is("w", "bookmarkStart");
        let end_marker = n.is("w", "commentRangeEnd") || n.is("w", "bookmarkEnd");
        let reference = n.is("w", "r")
            && n.child("w", "commentReference").is_some()
            && n.elements()
                .all(|v| v.is("w", "rPr") || v.is("w", "commentReference"));
        if start_marker || end_marker || reference {
            // Zero-width anchors keep their identities across acceptance and rejection.
            if offset < from || (offset <= to && start_marker) {
                s.prefix.push(c.clone());
            } else {
                s.suffix.push(c.clone());
            }
            continue;
        }
        if (!n.is("w", "r") && !n.is("w", "ins") && !n.is("w", "del"))
            || !n.descendants("w", "fldChar").is_empty()
            || n.descendants("w", "r").iter().any(|r| {
                r.elements().any(|c| {
                    !c.is("w", "rPr")
                        && !c.is("w", "t")
                        && !c.is("w", "delText")
                        && super::wave3::control(c).is_none()
                })
            })
        {
            return Err(invalid(
                "tracked edit touches a non-text paragraph or complex field",
            ));
        }
        let size = length(n);
        let end = offset
            .checked_add(size)
            .ok_or_else(|| invalid("offset overflow"))?;
        if end <= from {
            s.prefix.push(c.clone())
        } else if offset >= to {
            s.suffix.push(c.clone())
        } else {
            let a = from.saturating_sub(offset).min(size);
            let b = to.saturating_sub(offset).min(size);
            if a > 0 {
                s.prefix.push(Content::Element(fragment(n, 0, a)?));
            }
            if a < b {
                if n.is("w", "ins") {
                    if n.attr("w:author") != Some(author) {
                        return Err(invalid("another reviewer's insertion is protected"));
                    }
                } else {
                    let mut selected = fragment(n, a, b)?;
                    rename_deleted(&mut selected, true);
                    s.deleted.push(Content::Element(selected));
                }
            }
            if b < size {
                s.suffix.push(Content::Element(fragment(n, b, size)?));
            }
        }
        offset = end;
    }
    if to > offset || from > to {
        return Err(invalid("selection outside paragraph"));
    }
    Ok(s)
}
fn mark(kind: &str, id: &mut i64, author: &Reviewer<'_>) -> io::Result<Element> {
    let n = Element::word(kind)
        .with_attr("w:id", id.to_string())
        .with_attr("w:author", author.author)
        .with_attr("w:date", author.date);
    *id = id
        .checked_add(1)
        .ok_or_else(|| invalid("revision id overflow"))?;
    Ok(n)
}
fn mark_break(p: &mut Element, m: Element) {
    if p.child("w", "pPr").is_none() {
        p.children.insert(0, Content::Element(Element::word("pPr")))
    }
    let pp = p.child_mut("w", "pPr").expect("created properties");
    if pp.child("w", "rPr").is_none() {
        let at = pp
            .children
            .iter()
            .position(|c| {
                c.as_element()
                    .is_some_and(|e| e.is("w", "sectPr") || e.is("w", "pPrChange"))
            })
            .unwrap_or(pp.children.len());
        pp.children
            .insert(at, Content::Element(Element::word("rPr")));
    }
    pp.child_mut("w", "rPr")
        .expect("created properties")
        .push(m);
}
fn shell(p: &Element, props: Option<Element>) -> Element {
    let mut n = p.clone();
    n.children.clear();
    if let Some(pp) = props {
        n.push(pp)
    }
    n
}
/// Coordinates count Unicode scalar values within consecutive paragraphs of a body
/// or single table cell. Validate the complete transaction before replacing any nodes.
pub fn track_in_container(
    container: &mut Element,
    from: Position,
    to: Position,
    text: &str,
    reviewer: Reviewer<'_>,
    mut next_id: i64,
) -> io::Result<()> {
    if from > to || reviewer.author.is_empty() {
        return Err(invalid("invalid review range or author"));
    }
    if !container.is("w", "body") && !container.is("w", "tc") {
        return Err(invalid("unsupported review story container"));
    }
    let ps = container
        .children
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.as_element().filter(|p| p.is("w", "p")).map(|_| i))
        .collect::<Vec<_>>();
    let first = *ps
        .get(from.paragraph)
        .ok_or_else(|| invalid("missing first paragraph"))?;
    let last = *ps
        .get(to.paragraph)
        .ok_or_else(|| invalid("missing last paragraph"))?;
    let chosen = container.children[first..=last]
        .iter()
        .filter_map(Content::as_element)
        .collect::<Vec<_>>();
    if chosen.iter().any(|p| !p.is("w", "p"))
        || ((chosen.len() > 1 || text.contains('\n'))
            && chosen.iter().any(|p| {
                p.child("w", "pPr").is_some_and(|v| {
                    v.child("w", "sectPr").is_some() || v.child("w", "pPrChange").is_some()
                })
            }))
    {
        return Err(invalid("tracked edit crosses a section/table"));
    }
    if chosen.len() == 1 && !text.contains('\n') {
        let mut start = 0;
        for (index, c) in chosen[0].children.iter().enumerate() {
            let Some(link) = c.as_element() else { continue };
            let end = start + length(link);
            if link.is("w", "hyperlink") && start <= from.character && to.character <= end {
                let mut inner = Element::word("p");
                inner.children = link.children.clone();
                let mut body = Element::word("body").with(inner);
                track_in_container(
                    &mut body,
                    Position {
                        paragraph: 0,
                        character: from.character - start,
                    },
                    Position {
                        paragraph: 0,
                        character: to.character - start,
                    },
                    text,
                    reviewer,
                    next_id,
                )?;
                let edited = body
                    .child_mut("w", "p")
                    .ok_or_else(|| invalid("lost hyperlink paragraph"))?;
                let children = std::mem::take(&mut edited.children);
                let mut edited = chosen[0].clone();
                edited.children[index]
                    .as_element_mut()
                    .expect("existing hyperlink")
                    .children = children;
                container.children[first] = Content::Element(edited);
                return Ok(());
            }
            start = end;
        }
    }
    let mut items = vec![];
    let mut cursor: Option<Element> = None;
    for (i, p) in chosen.iter().enumerate() {
        let start = if i == 0 { from.character } else { 0 };
        let end = if i + 1 == chosen.len() {
            to.character
        } else {
            length(p)
        };
        let mut split = split_p(p, start, end, reviewer.author)?;
        let mut base = cursor.take().unwrap_or_else(|| shell(p, split.ppr.clone()));
        base.children.extend(split.prefix);
        if !split.deleted.is_empty() {
            let mut d = mark("del", &mut next_id, &reviewer)?;
            d.children = split.deleted;
            base.push(d);
        }
        if i + 1 < chosen.len() {
            if let Some(existing) = paragraph_mark(p) {
                if !existing.is("w", "ins") || existing.attr("w:author") != Some(reviewer.author) {
                    return Err(invalid("another reviewer's paragraph mark is protected"));
                }
                if let Some(rp) = base
                    .child_mut("w", "pPr")
                    .and_then(|p| p.child_mut("w", "rPr"))
                {
                    clean_empty_changes(rp);
                }
                cursor = Some(base);
            } else {
                mark_break(&mut base, mark("del", &mut next_id, &reviewer)?);
                items.push(Content::Element(base));
            }
        } else {
            let mut lines = text.split('\n').peekable();
            while let Some(line) = lines.next() {
                if !line.is_empty() {
                    base.push(mark("ins", &mut next_id, &reviewer)?.with(run(line)))
                }
                if lines.peek().is_some() {
                    mark_break(&mut base, mark("ins", &mut next_id, &reviewer)?);
                    items.push(Content::Element(base));
                    base = shell(p, split.ppr.take());
                }
            }
            base.children.extend(split.suffix);
            items.push(Content::Element(base));
        }
    }
    container.children.splice(first..=last, items);
    Ok(())
}
/// A local revision edit transaction has independent undo/redo snapshots. Width
/// and formatting changes roll back together with the tracked text.
#[derive(Default)]
pub struct ReviewHistory {
    undo: Vec<Document>,
    redo: Vec<Document>,
}
impl ReviewHistory {
    pub fn edit(
        &mut self,
        doc: &mut Document,
        change: impl FnOnce(&mut Document) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut staged = doc.clone();
        change(&mut staged)?;
        self.undo.push(std::mem::replace(doc, staged));
        self.redo.clear();
        Ok(())
    }
    pub fn undo(&mut self, doc: &mut Document) -> bool {
        if let Some(v) = self.undo.pop() {
            self.redo.push(std::mem::replace(doc, v));
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self, doc: &mut Document) -> bool {
        if let Some(v) = self.redo.pop() {
            self.undo.push(std::mem::replace(doc, v));
            true
        } else {
            false
        }
    }
}
