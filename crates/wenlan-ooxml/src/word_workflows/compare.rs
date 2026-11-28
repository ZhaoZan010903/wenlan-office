use super::{indent_or_element, paragraph, visible_text, word};
use crate::{
    docx::{Content, Document, Element},
    opc::{Package, invalid, verify_unchanged},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DifferenceKind {
    Added,
    Removed,
    Text,
    Formatting,
    PageOrStory,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub kind: DifferenceKind,
    /// One-based block position in the respective version.
    pub original_block: Option<usize>,
    pub revised_block: Option<usize>,
    pub before: String,
    pub after: String,
}

fn hash_piece(h: &mut Sha256, s: &str) {
    h.update(s.len().to_le_bytes());
    h.update(s.as_bytes());
}
fn metadata(k: &str) -> bool {
    k == "xmlns" || k.starts_with("xmlns:") || k.starts_with("w:rsid")
}
fn semantic(node: &Element, h: &mut Sha256) {
    hash_piece(h, node.namespace_uri());
    hash_piece(h, node.local());
    let attrs: BTreeMap<_, _> = node.attributes().filter(|(k, _)| !metadata(k)).collect();
    for (k, v) in attrs {
        hash_piece(h, k);
        hash_piece(h, v);
    }
    h.update([0xfe]);
    if ["t", "delText", "instrText", "delInstrText"].contains(&node.local())
        && node.elements().next().is_none()
    {
        // A reader may see separate XML events on either side of an entity.
        hash_piece(h, &node.text());
        h.update([0xff]);
        return;
    }
    for child in &node.children {
        match child {
            Content::Element(e) => semantic(e, h),
            Content::Text { value, .. }
                if !value.trim().is_empty()
                    || ["t", "delText", "instrText", "delInstrText"].contains(&node.local()) =>
            {
                hash_piece(h, value)
            }
            _ => (),
        }
    }
    h.update([0xff]);
}
fn key(node: &Element) -> [u8; 32] {
    let mut h = Sha256::new();
    semantic(node, &mut h);
    h.finalize().into()
}
fn describe(node: &Element) -> String {
    let mut s = String::new();
    visible_text(node, &mut s);
    if s.is_empty() {
        format!("〔{}〕", node.name())
    } else {
        s
    }
}

// Include changed property names/values even when visible text is identical.
fn properties(node: &Element) -> BTreeMap<String, String> {
    fn walk(e: &Element, path: &str, out: &mut BTreeMap<String, String>) {
        if e.is("w", "t") || e.is("w", "delText") {
            return;
        }
        out.insert(path.into(), e.name().into());
        for (k, v) in e.attributes().filter(|(k, _)| !metadata(k)) {
            out.insert(format!("{path}/@{k}"), v.into());
        }
        for (i, c) in e.elements().enumerate() {
            walk(c, &format!("{path}/{}[{}]", c.local(), i + 1), out);
        }
    }
    let mut out = BTreeMap::new();
    walk(node, node.local(), &mut out);
    out
}
fn entry(a: Option<(usize, &Element)>, b: Option<(usize, &Element)>, story: bool) -> Difference {
    let mut before = a.map_or_else(String::new, |(_, e)| describe(e));
    let mut after = b.map_or_else(String::new, |(_, e)| describe(e));
    let kind = match (a, b) {
        _ if story => DifferenceKind::PageOrStory,
        (None, _) => DifferenceKind::Added,
        (_, None) => DifferenceKind::Removed,
        _ if before == after => DifferenceKind::Formatting,
        _ => DifferenceKind::Text,
    };
    if let (Some((_, l)), Some((_, r))) = (a, b) {
        if matches!(
            kind,
            DifferenceKind::Formatting | DifferenceKind::PageOrStory
        ) {
            let l = properties(l);
            let r = properties(r);
            let keys: BTreeSet<_> = l.keys().chain(r.keys()).collect();
            for name in keys.into_iter().filter(|k| l.get(*k) != r.get(*k)).take(12) {
                before.push_str(&format!(
                    "\n{name} = {}",
                    l.get(name).map(String::as_str).unwrap_or("—")
                ));
                after.push_str(&format!(
                    "\n{name} = {}",
                    r.get(name).map(String::as_str).unwrap_or("—")
                ));
            }
        }
    }
    Difference {
        kind,
        original_block: a.map(|(i, _)| i + 1),
        revised_block: b.map(|(i, _)| i + 1),
        before,
        after,
    }
}

/// Long common prefixes/suffixes are removed first. Large unrelated documents
/// use unique ordered anchors instead of allocating a quadratic LCS matrix.
fn anchors(a: &[[u8; 32]], b: &[[u8; 32]]) -> Vec<(usize, usize)> {
    let mut prefix = 0;
    let (mut a_end, mut b_end) = (a.len(), b.len());
    while prefix < a_end.min(b_end) && a[prefix] == b[prefix] {
        prefix += 1;
    }
    while a_end > prefix && b_end > prefix && a[a_end - 1] == b[b_end - 1] {
        a_end -= 1;
        b_end -= 1;
    }
    let mut out: Vec<_> = (0..prefix).map(|i| (i, i)).collect();
    let (n, m) = (a_end - prefix, b_end - prefix);
    if n > 0 && m > 0 && n.saturating_mul(m) <= 1_000_000 {
        let stride = m + 1;
        let mut scores = vec![0u32; (n + 1) * stride];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                scores[i * stride + j] = if a[prefix + i] == b[prefix + j] {
                    1 + scores[(i + 1) * stride + j + 1]
                } else {
                    scores[(i + 1) * stride + j].max(scores[i * stride + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if a[prefix + i] == b[prefix + j] {
                out.push((prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if scores[(i + 1) * stride + j] >= scores[i * stride + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    } else {
        let mut positions = BTreeMap::new();
        for j in prefix..b_end {
            positions
                .entry(b[j])
                .and_modify(|p| *p = None)
                .or_insert(Some(j));
        }
        let mut next = prefix;
        for (i, k) in a.iter().enumerate().take(a_end).skip(prefix) {
            if let Some(&Some(j)) = positions.get(k) {
                if j >= next {
                    out.push((i, j));
                    next = j + 1;
                }
            }
        }
    }
    out.extend((0..a.len() - a_end).map(|i| (a_end + i, b_end + i)));
    out
}

pub fn compare(original: &Document, revised: &Document) -> Vec<Difference> {
    let a: Vec<_> = original.body().elements().collect();
    let b: Vec<_> = revised.body().elements().collect();
    let (ak, bk) = (
        a.iter().map(|e| key(e)).collect::<Vec<_>>(),
        b.iter().map(|e| key(e)).collect::<Vec<_>>(),
    );
    let mut result = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (p, q) in anchors(&ak, &bk)
        .into_iter()
        .chain(std::iter::once((a.len(), b.len())))
    {
        while i < p || j < q {
            let l = (i < p).then(|| (i, a[i]));
            let r = (j < q).then(|| (j, b[j]));
            let page = l.is_some_and(|(_, e)| e.is("w", "sectPr"))
                || r.is_some_and(|(_, e)| e.is("w", "sectPr"));
            result.push(entry(l, r, page));
            i += usize::from(l.is_some());
            j += usize::from(r.is_some());
        }
        i = p + 1;
        j = q + 1;
    }
    let parts: BTreeSet<_> = original.parts.keys().chain(revised.parts.keys()).collect();
    for part in parts {
        let x = original.parts.get(part);
        let y = revised.parts.get(part);
        if x.map(key) != y.map(key) {
            let mut change = entry(x.map(|e| (0, e)), y.map(|e| (0, e)), true);
            change.original_block = None;
            change.revised_block = None;
            change.before = format!("{part}\n{}", change.before);
            change.after = format!("{part}\n{}", change.after);
            result.push(change);
        }
    }
    let x = original.main.child("w", "background");
    let y = revised.main.child("w", "background");
    if x.map(key) != y.map(key) {
        let mut change = entry(x.map(|e| (0, e)), y.map(|e| (0, e)), true);
        change.original_block = None;
        change.revised_block = None;
        result.push(change);
    }
    result
}

/// Include changes to opaque assets and relationship targets in the comparison
/// table. XML stories understood by the adapter are already compared by value.
pub fn compare_packages<R: io::Read + io::Seek, S: io::Read + io::Seek>(
    original: &mut Package<R>,
    revised: &mut Package<S>,
) -> io::Result<Vec<Difference>> {
    let a = Document::read(original)?;
    let b = Document::read(revised)?;
    let mut changes = compare(&a, &b);
    let names: BTreeSet<String> = original
        .names()
        .chain(revised.names())
        .filter(|n| {
            *n != a.main_name
                && *n != b.main_name
                && !a.parts.contains_key(*n)
                && !b.parts.contains_key(*n)
                && !matches!(*n, "docProps/app.xml" | "docProps/core.xml")
        })
        .map(str::to_owned)
        .collect();
    fn digest<T: io::Read + io::Seek>(
        pkg: &mut Package<T>,
        name: &str,
    ) -> io::Result<Option<String>> {
        let mut stream = match pkg.part(name) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut hash = Sha256::new();
        let bytes = io::copy(&mut stream, &mut hash)?;
        Ok(Some(format!("{name} · {bytes} B · {:x}", hash.finalize())))
    }
    for name in names {
        let before = digest(original, &name)?;
        let after = digest(revised, &name)?;
        if before != after {
            changes.push(Difference {
                kind: DifferenceKind::PageOrStory,
                original_block: None,
                revised_block: None,
                before: before.unwrap_or_default(),
                after: after.unwrap_or_default(),
            });
        }
    }
    Ok(changes)
}

/// Build a review copy bound to the revised package. Only compatible stories
/// and structures can be represented as reversible native text replacements.
pub fn tracked_comparison(
    original: &Document,
    revised: &Document,
    author: &str,
) -> io::Result<Document> {
    if !original.shares_resources(revised) {
        return Err(invalid(
            "independently opened documents need tracked_package_comparison to verify resources",
        ));
    }
    review_copy(original, revised, author)
}

/// Compare independent disk originals. Uninterpreted relationships and embedded
/// objects must agree before runs from the first source can enter the second.
pub fn tracked_package_comparison<R: io::Read + io::Seek, S: io::Read + io::Seek>(
    original: &mut Package<R>,
    revised: &mut Package<S>,
    author: &str,
    out: impl io::Write,
) -> io::Result<()> {
    let a = Document::read(original)?;
    let b = Document::read(revised)?;
    if a.main_name != b.main_name {
        return Err(invalid(
            "main document paths differ; use a comparison table",
        ));
    }
    let mut excluded = BTreeSet::from([a.main_name.clone()]);
    // Office updates these package properties (for example modified time and
    // last editor) independently from any document story.
    for p in original
        .names()
        .chain(revised.names())
        .filter(|n| matches!(*n, "docProps/app.xml" | "docProps/core.xml"))
    {
        excluded.insert(p.to_owned());
    }
    verify_unchanged(original, revised, &excluded)
        .map_err(|e| invalid(format!("unmatched comparison resource: {e}")))?;
    review_copy(&a, &b, author)?.save(revised, out)
}

fn review_copy(original: &Document, revised: &Document, author: &str) -> io::Result<Document> {
    original.check_editable()?;
    revised.check_editable()?;
    if author.trim().is_empty() {
        return Err(invalid("review author cannot be empty"));
    }
    if original.parts.len() != revised.parts.len()
        || original
            .parts
            .iter()
            .any(|(k, e)| revised.parts.get(k).is_none_or(|r| key(e) != key(r)))
        || original.main.child("w", "background").map(key)
            != revised.main.child("w", "background").map(key)
    {
        return Err(invalid(
            "page settings or related stories differ; use a comparison table",
        ));
    }
    if [original.body(), revised.body()].iter().any(|body| {
        ["ins", "del", "rPrChange", "pPrChange", "moveFrom", "moveTo"]
            .iter()
            .any(|name| !body.descendants("w", name).is_empty())
    }) {
        return Err(invalid(
            "resolve existing revisions before generating a tracked comparison",
        ));
    }
    let mut result = revised.clone();
    result.ensure_word_prefix()?;
    let mut next = 0u32;
    for root in std::iter::once(&revised.main).chain(revised.parts.values()) {
        root.visit(&mut |e| {
            if let Some(id) = e.attr("w:id").and_then(|s| s.parse::<u32>().ok()) {
                next = next.max(id);
            }
        });
    }
    let mut revision = Review { author, next };
    revision.reconcile(original.body(), result.body_mut())?;
    Ok(result)
}

struct Review<'a> {
    author: &'a str,
    next: u32,
}
fn plain_run(e: &Element) -> bool {
    e.is("w", "r")
        && e.child("w", "t").is_some()
        && e.children.iter().all(indent_or_element)
        && e.elements().all(|n| n.is("w", "rPr") || n.is("w", "t"))
}
fn attrs(e: &Element) -> BTreeMap<&str, &str> {
    e.attributes().filter(|(k, _)| !metadata(k)).collect()
}
fn segments(node: &Element) -> io::Result<Vec<Vec<&Element>>> {
    let mut groups = vec![Vec::new()];
    let mut field = 0usize;
    for element in node.elements() {
        if node.is("w", "p") && element.is("w", "pPr") {
            continue;
        }
        if field == 0 && plain_run(element) {
            groups
                .last_mut()
                .ok_or_else(|| invalid("missing paragraph text segment"))?
                .push(element);
            continue;
        }
        if !element.descendants("w", "fldChar").is_empty() && element.is("w", "r") {
            for marker in element.children_named("w", "fldChar") {
                match marker.attr("w:fldCharType") {
                    Some("begin") => field += 1,
                    Some("end") => {
                        field = field
                            .checked_sub(1)
                            .ok_or_else(|| invalid("unbalanced field in comparison"))?
                    }
                    _ => (),
                }
            }
        }
        groups.push(vec![element]);
        groups.push(Vec::new());
    }
    if field != 0 {
        return Err(invalid(
            "field crosses paragraph boundary; use a comparison table",
        ));
    }
    Ok(groups)
}
impl Review<'_> {
    fn reconcile(&mut self, a: &Element, b: &mut Element) -> io::Result<()> {
        if key(a) == key(b) {
            return Ok(());
        }
        if a.name() != b.name()
            || attrs(a) != attrs(b)
            || !a.children.iter().chain(&b.children).all(indent_or_element)
        {
            return Err(invalid("changed structure requires comparison table"));
        }
        if a.is("w", "p") || a.is("w", "hyperlink") {
            let x = segments(a)?;
            let y = segments(b)?;
            if x.len() != y.len() {
                return Err(invalid("incompatible inline object or field boundaries"));
            }
            let mut content = Vec::new();
            if a.is("w", "p") {
                let l = a.child("w", "pPr");
                let r = b.child("w", "pPr");
                if l.map(key) != r.map(key) {
                    if l.into_iter()
                        .chain(r)
                        .any(|e| e.child("w", "sectPr").is_some() || e.child("w", "rPr").is_some())
                    {
                        return Err(invalid(
                            "changed section or paragraph mark properties require a comparison table",
                        ));
                    }
                    let prior = l.cloned().unwrap_or_else(|| word("pPr"));
                    let mut current = r.cloned().unwrap_or_else(|| word("pPr"));
                    current.push(self.wrapper("pPrChange", vec![prior])?);
                    content.push(Content::Element(current));
                } else if let Some(p) = r {
                    content.push(Content::Element(p.clone()));
                }
            }
            for (i, (l, r)) in x.iter().zip(y.iter()).enumerate() {
                if i % 2 == 0 {
                    content.extend(self.compare_runs(l, r)?.into_iter().map(Content::Element));
                } else {
                    let mut object = (*r[0]).clone();
                    if key(l[0]) != key(&object) && !object.is("w", "hyperlink") {
                        return Err(invalid(
                            "changed field, object or paragraph formatting needs a comparison table",
                        ));
                    }
                    self.reconcile(l[0], &mut object)?;
                    content.push(Content::Element(object));
                }
            }
            b.children = content;
        } else if ["body", "tbl", "tr", "tc"]
            .iter()
            .any(|name| a.is("w", name))
        {
            if a.elements().count() != b.elements().count() {
                return Err(invalid("changed block structure needs a comparison table"));
            }
            for (l, r) in a.elements().zip(b.elements_mut()) {
                self.reconcile(l, r)?;
            }
        } else {
            return Err(invalid("structural difference cannot be tracked safely"));
        }
        Ok(())
    }
    fn wrapper(&mut self, kind: &str, runs: Vec<Element>) -> io::Result<Element> {
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| invalid("revision ids exhausted"))?;
        let mut element = word(kind)
            .with_attr("w:id", self.next.to_string())
            .with_attr("w:author", self.author);
        for run in runs {
            element.push(run);
        }
        Ok(element)
    }
    fn compare_runs(&mut self, left: &[&Element], right: &[&Element]) -> io::Result<Vec<Element>> {
        if left.len() == right.len() && left.iter().zip(right).all(|(a, b)| key(a) == key(b)) {
            return Ok(right.iter().map(|r| (*r).clone()).collect());
        }
        let x = RunText::new(left)?;
        let y = RunText::new(right)?;
        let same = |a: &Letter, b: &Letter| a.ch == b.ch && x.styles[a.run] == y.styles[b.run];
        let prefix = x
            .letters
            .iter()
            .zip(&y.letters)
            .take_while(|(a, b)| same(a, b))
            .count();
        let suffix = x.letters[prefix..]
            .iter()
            .rev()
            .zip(y.letters[prefix..].iter().rev())
            .take_while(|(a, b)| same(a, b))
            .count();
        let mut out = y.slice(0, prefix, false);
        if prefix < x.letters.len() - suffix {
            out.push(self.wrapper("del", x.slice(prefix, x.letters.len() - suffix, true))?);
        }
        if prefix < y.letters.len() - suffix {
            out.push(self.wrapper("ins", y.slice(prefix, y.letters.len() - suffix, false))?);
        }
        out.extend(y.slice(y.letters.len() - suffix, y.letters.len(), false));
        Ok(out)
    }
}
struct Letter {
    ch: char,
    run: usize,
}
struct RunText<'a> {
    runs: &'a [&'a Element],
    styles: Vec<[u8; 32]>,
    letters: Vec<Letter>,
}
impl<'a> RunText<'a> {
    fn new(runs: &'a [&'a Element]) -> io::Result<Self> {
        let mut styles = Vec::new();
        let mut letters = Vec::new();
        for (index, run) in runs.iter().enumerate() {
            let mut props = Sha256::new();
            for (k, v) in attrs(run) {
                hash_piece(&mut props, k);
                hash_piece(&mut props, v);
            }
            if let Some(rpr) = run.child("w", "rPr") {
                semantic(rpr, &mut props);
            }
            styles.push(props.finalize().into());
            for t in run.children_named("w", "t") {
                if t.attributes()
                    .any(|(k, _)| k != "xml:space" && !metadata(k))
                {
                    return Err(invalid("unknown text metadata in changed comparison run"));
                }
                for ch in t.text().chars() {
                    if letters.len() >= 1_000_000 {
                        return Err(invalid(
                            "single comparison paragraph exceeds character budget",
                        ));
                    }
                    letters.push(Letter { ch, run: index });
                }
            }
        }
        Ok(Self {
            runs,
            styles,
            letters,
        })
    }
    fn slice(&self, start: usize, end: usize, deleted: bool) -> Vec<Element> {
        let mut out = Vec::new();
        let mut i = start;
        while i < end {
            let index = self.letters[i].run;
            let mut text = String::new();
            while i < end && self.letters[i].run == index {
                text.push(self.letters[i].ch);
                i += 1;
            }
            let mut run = self.runs[index].clone();
            run.children
                .retain(|c| c.as_element().is_some_and(|e| e.is("w", "rPr")));
            run.push(
                word(if deleted { "delText" } else { "t" })
                    .with_attr("xml:space", "preserve")
                    .with_text(text),
            );
            out.push(run);
        }
        out
    }
}

/// A new, editable three-column Word table, independent of either input file.
pub fn comparison_report(changes: &[Difference]) -> Document {
    fn row(values: [&str; 3]) -> Element {
        let mut row = word("tr");
        for s in values {
            let mut cell = word("tc").with(
                word("tcPr").with(
                    word("tcW")
                        .with_attr("w:type", "dxa")
                        .with_attr("w:w", "2800"),
                ),
            );
            for line in s.split('\n') {
                cell.push(paragraph(line));
            }
            row.push(cell);
        }
        row
    }
    let mut result = Document::new();
    let mut grid = word("tblGrid");
    for _ in 0..3 {
        grid.push(word("gridCol").with_attr("w:w", "2800"));
    }
    let mut table = word("tbl")
        .with(
            word("tblPr").with(
                word("tblW")
                    .with_attr("w:type", "pct")
                    .with_attr("w:w", "5000"),
            ),
        )
        .with(grid);
    table.push(row(["变更", "原文", "修订稿"]));
    for change in changes {
        let label = match change.kind {
            DifferenceKind::Added => "新增",
            DifferenceKind::Removed => "删除",
            DifferenceKind::Text => "修改",
            DifferenceKind::Formatting => "格式或对象属性",
            DifferenceKind::PageOrStory => "页面或关联部件",
        };
        let label = change
            .original_block
            .or(change.revised_block)
            .map_or_else(|| label.to_owned(), |n| format!("{label} · {n}"));
        table.push(row([&label, &change.before, &change.after]));
    }
    let section = result.body().child("w", "sectPr").cloned();
    let body = result.body_mut();
    body.children.clear();
    body.push(paragraph("文档比较结果"));
    body.push(table);
    if let Some(section) = section {
        body.push(section);
    }
    result
}
