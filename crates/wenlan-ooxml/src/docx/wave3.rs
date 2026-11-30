//! Wave 3 WordprocessingML editing extensions:
//! Comments CRUD, per-revision listing & resolution, headers/footers,
//! table row/column mutations, and body find & replace.
use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommentEntry {
    pub id: i64,
    pub author: String,
    pub date: String,
    pub text: String,
    pub block_index: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevisionKind {
    Insertion,
    Deletion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionEntry {
    pub id: i64,
    pub kind: RevisionKind,
    pub author: String,
    pub date: String,
    pub text: String,
    pub block_index: Option<usize>,
}

impl Document {
    /// Return true when `word/settings.xml` enables `<w:trackRevisions/>`.
    pub fn is_tracking(&self) -> bool {
        self.parts
            .values()
            .find(|e| e.is("w", "settings"))
            .and_then(|s| s.child("w", "trackRevisions"))
            .is_some_and(|t| !matches!(t.attr("w:val"), Some("0" | "false" | "off")))
    }

    /// List all comments from `word/comments.xml` with their body block index when anchored.
    pub fn comments(&self) -> Vec<CommentEntry> {
        let mut anchors: BTreeMap<i64, usize> = BTreeMap::new();
        for (block_idx, block) in self
            .body()
            .elements()
            .filter(|e| !e.is("w", "sectPr"))
            .enumerate()
        {
            for tag in ["commentRangeStart", "commentReference"] {
                for marker in block.descendants("w", tag) {
                    if let Some(id) = marker.attr("w:id").and_then(|s| s.parse::<i64>().ok()) {
                        anchors.entry(id).or_insert(block_idx);
                    }
                }
            }
        }
        let Some(root) = self.parts.values().find(|e| e.is("w", "comments")) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for c in root.children_named("w", "comment") {
            let Some(id) = c.attr("w:id").and_then(|s| s.parse::<i64>().ok()) else {
                continue;
            };
            let author = c.attr("w:author").unwrap_or("审阅人").to_owned();
            let date = c.attr("w:date").unwrap_or("").to_owned();
            let text = collect_story_text(c);
            out.push(CommentEntry {
                id,
                author,
                date,
                text,
                block_index: anchors.get(&id).copied(),
            });
        }
        out
    }

    /// Attach a comment covering the entire paragraph at `block_index` (ignoring `w:sectPr`).
    pub fn add_comment_on_paragraph(
        &mut self,
        block_index: usize,
        author: &str,
        date: &str,
        text: &str,
    ) -> io::Result<i64> {
        self.check_editable()?;
        if text.trim().is_empty() {
            return Err(invalid("comment text cannot be empty"));
        }
        let mut staged = self.clone();
        staged.ensure_word_prefix()?;
        let pos = staged.body_child_index(block_index)?;
        let is_para = staged.body().children[pos]
            .as_element()
            .is_some_and(|e| e.is("w", "p"));
        if !is_para {
            return Err(invalid("target block is not a paragraph"));
        }
        let root = staged.related_root_mut("comments")?;
        let mut next_id = 0i64;
        for c in root.descendants("w", "comment") {
            if let Some(v) = c.attr("w:id").and_then(|s| s.parse::<i64>().ok()) {
                next_id = next_id.max(v.saturating_add(1));
            }
        }
        root.push(
            Element::word("comment")
                .with_attr("w:id", next_id.to_string())
                .with_attr("w:author", author)
                .with_attr("w:date", date)
                .with(paragraph(text)),
        );
        let p = staged.body_mut().children[pos]
            .as_element_mut()
            .ok_or_else(|| invalid("missing paragraph element"))?;
        let insert_at = p
            .children
            .iter()
            .position(|c| !c.as_element().is_some_and(|e| e.is("w", "pPr")))
            .unwrap_or(p.children.len());
        p.children.insert(
            insert_at,
            Content::Element(
                Element::word("commentRangeStart").with_attr("w:id", next_id.to_string()),
            ),
        );
        p.push(Element::word("commentRangeEnd").with_attr("w:id", next_id.to_string()));
        p.push(
            Element::word("r")
                .with(Element::word("commentReference").with_attr("w:id", next_id.to_string())),
        );
        *self = staged;
        Ok(next_id)
    }

    /// Delete a comment by `comment_id` from `word/comments.xml` and strip its body range markers.
    pub fn delete_comment(&mut self, comment_id: i64) -> io::Result<bool> {
        self.check_editable()?;
        let id_str = comment_id.to_string();
        let mut removed = false;
        if let Some(root) = self.parts.values_mut().find(|e| e.is("w", "comments")) {
            let before = root.children.len();
            root.children.retain(|c| {
                !c.as_element()
                    .is_some_and(|e| e.is("w", "comment") && e.attr("w:id") == Some(&id_str))
            });
            if root.children.len() < before {
                removed = true;
            }
        }
        if strip_comment_markers(&mut self.main, &id_str) {
            removed = true;
        }
        for part in self.parts.values_mut() {
            if !part.is("w", "comments") && strip_comment_markers(part, &id_str) {
                removed = true;
            }
        }
        Ok(removed)
    }

    /// List tracked insertions (`w:ins`) and deletions (`w:del`) across body blocks.
    pub fn list_revisions(&self) -> Vec<RevisionEntry> {
        let mut out = Vec::new();
        for (block_idx, block) in self
            .body()
            .elements()
            .filter(|e| !e.is("w", "sectPr"))
            .enumerate()
        {
            collect_revisions(block, Some(block_idx), &mut out);
        }
        out
    }

    /// Accept or reject a single tracked revision (`w:ins` / `w:del`) identified by `w:id`.
    pub fn resolve_revision_by_id(
        &mut self,
        revision_id: i64,
        decision: Decision,
    ) -> io::Result<bool> {
        self.check_editable()?;
        let id_str = revision_id.to_string();
        let mut staged_main = self.main.clone();
        let mut hit = resolve_one_in_element(&mut staged_main, &id_str, decision);
        let mut staged_parts = Vec::new();
        for (name, part) in &self.parts {
            if ["hdr", "ftr", "footnotes", "endnotes"]
                .iter()
                .any(|tag| part.is("w", tag))
            {
                let mut cloned = part.clone();
                if resolve_one_in_element(&mut cloned, &id_str, decision) {
                    hit = true;
                    staged_parts.push((name.clone(), cloned));
                }
            }
        }
        if hit {
            self.main = staged_main;
            self.parts.extend(staged_parts);
        }
        Ok(hit)
    }

    /// Read plain text of the primary (`default`) header if present.
    pub fn header_text(&self) -> Option<String> {
        self.band_text("header", "hdr")
    }

    /// Read plain text of the primary (`default`) footer if present.
    pub fn footer_text(&self) -> Option<String> {
        self.band_text("footer", "ftr")
    }

    fn band_text(&self, kind: &str, root_tag: &str) -> Option<String> {
        let target = self
            .body()
            .child("w", "sectPr")
            .and_then(|s| Section::read(s).ok())
            .and_then(|sec| {
                sec.bands
                    .get(&(kind.to_owned(), "default".to_owned()))
                    .cloned()
            })
            .and_then(|rid| self.relation(&rid).map(|r| r.target.clone()));
        let part = target
            .as_deref()
            .and_then(|path| self.parts.get(path))
            .or_else(|| self.parts.values().find(|e| e.is("w", root_tag)))?;
        Some(collect_story_text(part))
    }

    /// Set (creating if absent) the primary (`default`) document header text.
    pub fn set_header_text(&mut self, text: &str) -> io::Result<()> {
        self.set_band_text("header", "hdr", text)
    }

    /// Set (creating if absent) the primary (`default`) document footer text.
    pub fn set_footer_text(&mut self, text: &str) -> io::Result<()> {
        self.set_band_text("footer", "ftr", text)
    }

    fn set_band_text(&mut self, kind: &str, root_tag: &str, text: &str) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let mut sec = self
            .body()
            .child("w", "sectPr")
            .map(Section::read)
            .transpose()?
            .unwrap_or_default();
        let existing_path = sec
            .bands
            .get(&(kind.to_owned(), "default".to_owned()))
            .and_then(|rid| self.relation(rid).map(|r| r.target.clone()));
        let target_path = if let Some(path) = existing_path {
            path
        } else {
            let mut n = 1usize;
            let path = loop {
                let candidate = format!("word/{kind}{n}.xml");
                if !self
                    .names
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&candidate))
                {
                    break candidate;
                }
                n += 1;
            };
            let rid = self.add_xml(kind, &path, Element::word(root_tag))?;
            sec.bands
                .insert((kind.to_owned(), "default".to_owned()), rid);
            let updated_sect = sec.element();
            let body = self.body_mut();
            if let Some(pos) = body
                .children
                .iter()
                .position(|c| c.as_element().is_some_and(|e| e.is("w", "sectPr")))
            {
                body.children[pos] = Content::Element(updated_sect);
            } else {
                body.children.push(Content::Element(updated_sect));
            }
            path
        };
        let root = self
            .parts
            .get_mut(&target_path)
            .ok_or_else(|| invalid("missing header/footer part"))?;
        root.children.clear();
        for line in text.split('\n') {
            root.push(build_paragraph(
                &[RunSpec::plain(line)],
                Some("center"),
                None,
            ));
        }
        Ok(())
    }

    /// Insert a row into the Word table at `block_index` (after `after_row`, or at end).
    /// Returns the zero-based index of the newly inserted row.
    pub fn insert_table_row(
        &mut self,
        block_index: usize,
        after_row: Option<usize>,
        values: Option<&[String]>,
    ) -> io::Result<usize> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let pos = self.body_child_index(block_index)?;
        let tbl = self.body_mut().children[pos]
            .as_element_mut()
            .filter(|e| e.is("w", "tbl"))
            .ok_or_else(|| invalid("target block is not a Word table"))?;
        let col_widths = table_col_widths(tbl);
        let col_count = col_widths.len().max(1);
        let mut tr = Element::word("tr");
        for c in 0..col_count {
            let text = values
                .and_then(|v| v.get(c))
                .map(String::as_str)
                .unwrap_or("");
            let width = col_widths.get(c).copied().unwrap_or(2000);
            tr.push(make_table_cell(width, text));
        }
        let row_positions: Vec<usize> = tbl
            .children
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.as_element().is_some_and(|e| e.is("w", "tr")).then_some(i))
            .collect();
        let target_row_idx = after_row
            .map(|r| (r + 1).min(row_positions.len()))
            .unwrap_or(row_positions.len());
        let child_pos = if target_row_idx < row_positions.len() {
            row_positions[target_row_idx]
        } else {
            row_positions
                .last()
                .map(|&last| last + 1)
                .unwrap_or(tbl.children.len())
        };
        tbl.children.insert(child_pos, Content::Element(tr));
        Ok(target_row_idx)
    }

    /// Delete row `row_index` from the Word table at `block_index` (retains at least 1 row).
    pub fn delete_table_row(&mut self, block_index: usize, row_index: usize) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let pos = self.body_child_index(block_index)?;
        let tbl = self.body_mut().children[pos]
            .as_element_mut()
            .filter(|e| e.is("w", "tbl"))
            .ok_or_else(|| invalid("target block is not a Word table"))?;
        let row_positions: Vec<usize> = tbl
            .children
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.as_element().is_some_and(|e| e.is("w", "tr")).then_some(i))
            .collect();
        if row_positions.len() <= 1 {
            return Err(invalid("table must retain at least one row"));
        }
        let &child_pos = row_positions
            .get(row_index)
            .ok_or_else(|| invalid("table row index out of range"))?;
        tbl.children.remove(child_pos);
        Ok(())
    }

    /// Insert a column into the Word table at `block_index` (after `after_col`, or at right edge).
    /// Returns the zero-based index of the newly inserted column.
    pub fn insert_table_column(
        &mut self,
        block_index: usize,
        after_col: Option<usize>,
        header: Option<&str>,
    ) -> io::Result<usize> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let pos = self.body_child_index(block_index)?;
        let tbl = self.body_mut().children[pos]
            .as_element_mut()
            .filter(|e| e.is("w", "tbl"))
            .ok_or_else(|| invalid("target block is not a Word table"))?;
        let col_widths = table_col_widths(tbl);
        let col_count = col_widths.len().max(1);
        let new_width = if col_widths.is_empty() {
            2000
        } else {
            (col_widths.iter().sum::<i64>() / col_widths.len() as i64).max(720)
        };
        let insert_col = after_col
            .map(|c| (c + 1).min(col_count))
            .unwrap_or(col_count);

        if let Some(grid) = tbl.child_mut("w", "tblGrid") {
            let g_positions: Vec<usize> = grid
                .children
                .iter()
                .enumerate()
                .filter_map(|(i, c)| {
                    c.as_element()
                        .is_some_and(|e| e.is("w", "gridCol"))
                        .then_some(i)
                })
                .collect();
            let g_pos = if insert_col < g_positions.len() {
                g_positions[insert_col]
            } else {
                grid.children.len()
            };
            grid.children.insert(
                g_pos,
                Content::Element(Element::word("gridCol").with_attr("w:w", new_width.to_string())),
            );
        }

        let mut row_idx = 0usize;
        for child in &mut tbl.children {
            let Some(tr) = child.as_element_mut().filter(|e| e.is("w", "tr")) else {
                continue;
            };
            let tc_positions: Vec<usize> = tr
                .children
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.as_element().is_some_and(|e| e.is("w", "tc")).then_some(i))
                .collect();
            let tc_pos = if insert_col < tc_positions.len() {
                tc_positions[insert_col]
            } else {
                tr.children.len()
            };
            let label = if row_idx == 0 {
                header.unwrap_or("")
            } else {
                ""
            };
            tr.children
                .insert(tc_pos, Content::Element(make_table_cell(new_width, label)));
            row_idx += 1;
        }
        Ok(insert_col)
    }

    /// Delete column `col_index` from the Word table at `block_index` (retains at least 1 column).
    pub fn delete_table_column(&mut self, block_index: usize, col_index: usize) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let pos = self.body_child_index(block_index)?;
        let tbl = self.body_mut().children[pos]
            .as_element_mut()
            .filter(|e| e.is("w", "tbl"))
            .ok_or_else(|| invalid("target block is not a Word table"))?;
        let col_count = table_col_widths(tbl).len();
        if col_count <= 1 {
            return Err(invalid("table must retain at least one column"));
        }
        if col_index >= col_count {
            return Err(invalid("table column index out of range"));
        }
        if let Some(grid) = tbl.child_mut("w", "tblGrid") {
            let g_positions: Vec<usize> = grid
                .children
                .iter()
                .enumerate()
                .filter_map(|(i, c)| {
                    c.as_element()
                        .is_some_and(|e| e.is("w", "gridCol"))
                        .then_some(i)
                })
                .collect();
            if let Some(&g_pos) = g_positions.get(col_index) {
                grid.children.remove(g_pos);
            }
        }
        for child in &mut tbl.children {
            let Some(tr) = child.as_element_mut().filter(|e| e.is("w", "tr")) else {
                continue;
            };
            let tc_positions: Vec<usize> = tr
                .children
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.as_element().is_some_and(|e| e.is("w", "tc")).then_some(i))
                .collect();
            if let Some(&tc_pos) = tc_positions.get(col_index) {
                tr.children.remove(tc_pos);
            }
        }
        Ok(())
    }

    /// Find and replace plain text across body paragraphs and table cells.
    /// Returns the number of replaced occurrences.
    pub fn replace_text_in_body(
        &mut self,
        needle: &str,
        replacement: &str,
        case_sensitive: bool,
        replace_all: bool,
    ) -> io::Result<usize> {
        self.check_editable()?;
        if needle.is_empty() {
            return Ok(0);
        }
        self.ensure_word_prefix()?;
        let mut count = 0usize;
        replace_in_container(
            self.body_mut(),
            needle,
            replacement,
            case_sensitive,
            replace_all,
            &mut count,
        );
        Ok(count)
    }
}

fn collect_story_text(root: &Element) -> String {
    let mut lines = Vec::new();
    for p in root.children_named("w", "p") {
        let mut s = String::new();
        for t in p.descendants("w", "t") {
            s.push_str(&t.text());
        }
        lines.push(s);
    }
    if lines.is_empty() {
        let mut s = String::new();
        for t in root.descendants("w", "t") {
            s.push_str(&t.text());
        }
        return s;
    }
    lines.join("\n")
}

fn strip_comment_markers(el: &mut Element, id_str: &str) -> bool {
    let mut removed = false;
    el.children.retain_mut(|c| {
        let Some(child) = c.as_element_mut() else {
            return true;
        };
        if (child.is("w", "commentRangeStart")
            || child.is("w", "commentRangeEnd")
            || child.is("w", "commentReference"))
            && child.attr("w:id") == Some(id_str)
        {
            removed = true;
            return false;
        }
        if child.is("w", "r") {
            let had_ref = child
                .elements()
                .any(|e| e.is("w", "commentReference") && e.attr("w:id") == Some(id_str));
            if had_ref {
                removed = true;
                child.children.retain(|rc| {
                    !rc.as_element().is_some_and(|e| {
                        e.is("w", "commentReference") && e.attr("w:id") == Some(id_str)
                    })
                });
                let has_content = child.elements().any(|e| !e.is("w", "rPr"));
                return has_content;
            }
        }
        if strip_comment_markers(child, id_str) {
            removed = true;
        }
        true
    });
    removed
}

fn collect_revisions(el: &Element, block_index: Option<usize>, out: &mut Vec<RevisionEntry>) {
    for child in el.elements() {
        if child.is("w", "ins") || child.is("w", "del") {
            let kind = if child.is("w", "ins") {
                RevisionKind::Insertion
            } else {
                RevisionKind::Deletion
            };
            let id = child
                .attr("w:id")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let author = child.attr("w:author").unwrap_or("修订人").to_owned();
            let date = child.attr("w:date").unwrap_or("").to_owned();
            let mut text = String::new();
            for t in child.descendants("w", "t") {
                text.push_str(&t.text());
            }
            for dt in child.descendants("w", "delText") {
                text.push_str(&dt.text());
            }
            out.push(RevisionEntry {
                id,
                kind,
                author,
                date,
                text,
                block_index,
            });
        } else {
            collect_revisions(child, block_index, out);
        }
    }
}

fn rename_del_text_to_t(el: &mut Element) {
    if el.is("w", "delText") {
        el.rename_local("t");
    }
    for c in el.elements_mut() {
        rename_del_text_to_t(c);
    }
}

fn resolve_one_in_element(el: &mut Element, id_str: &str, decision: Decision) -> bool {
    let mut hit = false;
    let mut out = Vec::with_capacity(el.children.len());
    for item in std::mem::take(&mut el.children) {
        match item {
            Content::Element(mut child) => {
                let is_ins = child.is("w", "ins");
                let is_del = child.is("w", "del");
                if (is_ins || is_del) && child.attr("w:id") == Some(id_str) {
                    hit = true;
                    let drop_content = (is_del && decision == Decision::Accept)
                        || (is_ins && decision == Decision::Reject);
                    if !drop_content {
                        if is_del {
                            rename_del_text_to_t(&mut child);
                        }
                        out.extend(child.children);
                    }
                } else {
                    if resolve_one_in_element(&mut child, id_str, decision) {
                        hit = true;
                    }
                    out.push(Content::Element(child));
                }
            }
            other => out.push(other),
        }
    }
    el.children = out;
    hit
}

fn table_col_widths(tbl: &Element) -> Vec<i64> {
    if let Some(grid) = tbl.child("w", "tblGrid") {
        let cols: Vec<i64> = grid
            .children_named("w", "gridCol")
            .map(|c| {
                c.attr("w:w")
                    .and_then(|s| s.parse::<i64>().ok())
                    .filter(|&w| w > 0)
                    .unwrap_or(2000)
            })
            .collect();
        if !cols.is_empty() {
            return cols;
        }
    }
    tbl.child("w", "tr")
        .map(|tr| {
            tr.children_named("w", "tc")
                .map(|tc| {
                    tc.child("w", "tcPr")
                        .and_then(|p| p.child("w", "tcW"))
                        .and_then(|w| w.attr("w:w"))
                        .and_then(|s| s.parse::<i64>().ok())
                        .filter(|&w| w > 0)
                        .unwrap_or(2000)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn make_table_cell(width_twips: i64, text: &str) -> Element {
    Element::word("tc")
        .with(
            Element::word("tcPr").with(
                Element::word("tcW")
                    .with_attr("w:w", width_twips.max(720).to_string())
                    .with_attr("w:type", "dxa"),
            ),
        )
        .with(build_paragraph(&[RunSpec::plain(text)], None, None))
}

fn replace_in_container(
    el: &mut Element,
    needle: &str,
    replacement: &str,
    case_sensitive: bool,
    replace_all: bool,
    count: &mut usize,
) {
    if !replace_all && *count > 0 {
        return;
    }
    if el.is("w", "p") {
        let plain: String = el
            .descendants("w", "t")
            .into_iter()
            .map(Element::text)
            .collect();
        let (updated, hits) =
            replace_string(&plain, needle, replacement, case_sensitive, replace_all);
        if hits > 0 {
            let ppr = el.child("w", "pPr").cloned();
            let first_rpr = el
                .child("w", "r")
                .and_then(|r| r.child("w", "rPr"))
                .cloned();
            el.children.clear();
            if let Some(p) = ppr {
                el.push(p);
            }
            let mut r = Element::word("r");
            if let Some(rp) = first_rpr {
                r.push(rp);
            }
            r.push(
                Element::word("t")
                    .with_attr("xml:space", "preserve")
                    .with_text(&updated),
            );
            el.push(r);
            *count += hits;
        }
        return;
    }
    for child in el.elements_mut() {
        replace_in_container(
            child,
            needle,
            replacement,
            case_sensitive,
            replace_all,
            count,
        );
        if !replace_all && *count > 0 {
            break;
        }
    }
}

fn replace_string(
    haystack: &str,
    needle: &str,
    replacement: &str,
    case_sensitive: bool,
    replace_all: bool,
) -> (String, usize) {
    if case_sensitive {
        if !haystack.contains(needle) {
            return (haystack.to_owned(), 0);
        }
        if replace_all {
            let hits = haystack.matches(needle).count();
            (haystack.replace(needle, replacement), hits)
        } else {
            (haystack.replacen(needle, replacement, 1), 1)
        }
    } else {
        let hay_chars: Vec<char> = haystack.chars().collect();
        let hay_low: Vec<char> = haystack.to_lowercase().chars().collect();
        let needle_low: Vec<char> = needle.to_lowercase().chars().collect();
        if needle_low.is_empty()
            || needle_low.len() > hay_low.len()
            || hay_low.len() != hay_chars.len()
        {
            // Fallback for rare Unicode case-folding length changes
            let hl = haystack.to_lowercase();
            let nl = needle.to_lowercase();
            if !hl.contains(&nl) {
                return (haystack.to_owned(), 0);
            }
            let hits = if replace_all {
                hl.matches(&nl).count()
            } else {
                1
            };
            let out = if replace_all {
                hl.replace(&nl, replacement)
            } else {
                hl.replacen(&nl, replacement, 1)
            };
            return (out, hits);
        }
        let mut out = String::with_capacity(haystack.len());
        let mut i = 0usize;
        let mut hits = 0usize;
        while i < hay_chars.len() {
            if (replace_all || hits == 0)
                && i + needle_low.len() <= hay_low.len()
                && hay_low[i..i + needle_low.len()] == needle_low[..]
            {
                out.push_str(replacement);
                i += needle_low.len();
                hits += 1;
            } else {
                out.push(hay_chars[i]);
                i += 1;
            }
        }
        (out, hits)
    }
}
