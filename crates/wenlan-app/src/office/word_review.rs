use super::*;
use iced::widget::column;

fn table(doc: &docx::Document, block: usize) -> io::Result<&Element> {
    doc.try_body()?
        .elements()
        .filter(|e| !e.is("w", "sectPr"))
        .nth(block)
        .filter(|e| e.is("w", "tbl"))
        .ok_or_else(|| invalid("请选择表格单元格"))
}
type Location = (usize, usize);

/// Map a directed selection through resolved revisions without splitting UTF-8 text.
pub(in crate::office) struct ReviewAnchor {
    doc: Arc<docx::Document>,
    target: Target,
    range: Range<usize>,
    flow: Option<(Location, Location)>,
}
impl ReviewAnchor {
    fn map(&self, doc: &docx::Document, t: Target, byte: usize) -> (Target, usize) {
        let before = target_content(&self.doc, t).ok();
        let old = before
            .map(|p| {
                if t.cell.is_some() {
                    cell_text(p)
                } else {
                    paragraph_text(p)
                }
            })
            .unwrap_or_default();
        let elements = || {
            doc.body()
                .elements()
                .filter(|e| !e.is("w", "sectPr"))
                .enumerate()
        };
        let mut next = t;
        if !std::ptr::eq(doc, self.doc.as_ref())
            && t.cell.is_none()
            && let Some(previous) = before
        {
            let id = previous.attr("w14:paraId");
            let candidate = elements()
                .filter(|(_, p)| {
                    p.is("w", "p") && (id.is_some() && p.attr("w14:paraId") == id || *p == previous)
                })
                .min_by_key(|(i, _)| i.abs_diff(t.block));
            if let Some((i, _)) = candidate {
                next.block = i;
            }
        }
        if target_content(doc, next).is_err() {
            next = elements()
                .filter(|(_, p)| p.is("w", "p"))
                .min_by_key(|(i, _)| i.abs_diff(t.block))
                .map_or_else(
                    || first_target(doc),
                    |(i, _)| Target {
                        block: i,
                        cell: None,
                    },
                );
        }
        let new = target_content(doc, next)
            .map(|p| {
                if next.cell.is_some() {
                    cell_text(p)
                } else {
                    paragraph_text(p)
                }
            })
            .unwrap_or_default();
        let (removed, added) = changed_text(&old, &new);
        let mapped = if byte <= removed.start {
            byte
        } else if byte >= removed.end {
            added.end + byte.saturating_sub(removed.end)
        } else {
            added.start
        };
        (next, mapped.min(new.len()))
    }
    pub(in crate::office) fn restore(self, word: &mut Word) -> io::Result<Range<usize>> {
        let map = |t, b| self.map(&word.doc, t, b);
        let (target, start) = map(self.target, self.range.start);
        let (_, end) = map(self.target, self.range.end);
        word.flow = self.flow.and_then(|(a, b)| {
            let cv = |(block, byte)| {
                let (t, v) = map(Target { block, cell: None }, byte);
                (t.block, v)
            };
            let a = cv(a);
            let b = cv(b);
            (a != b).then_some((a, b))
        });
        word.target = target;
        Ok(start.min(end)..start.max(end))
    }
}
impl Word {
    pub(in crate::office) fn review_anchor(&self, range: Range<usize>) -> ReviewAnchor {
        ReviewAnchor {
            doc: self.doc.clone(),
            target: self.target,
            range,
            flow: self.flow,
        }
    }
    /// Text positions use the same projected UTF-8 text as the editor. Ranges can span paragraphs.
    fn comment_ranges(&self) -> BTreeMap<i64, (Location, Location)> {
        fn walk(
            e: &Element,
            at: &mut Location,
            starts: &mut BTreeMap<i64, Location>,
            ends: &mut BTreeMap<i64, Location>,
        ) {
            let id = e.attr("w:id").and_then(|v| v.parse().ok());
            if e.is("w", "commentRangeStart") {
                if let Some(id) = id {
                    starts.insert(id, *at);
                }
                return;
            }
            if e.is("w", "commentRangeEnd") {
                if let Some(id) = id {
                    ends.insert(id, *at);
                }
                return;
            }
            if e.is("w", "commentReference") {
                if let Some(id) = id {
                    starts.entry(id).or_insert(*at);
                }
                return;
            }
            if ["del", "rPr", "pPr", "drawing", "pict"]
                .iter()
                .any(|k| e.is("w", k))
                || e.is("m", "oMath")
            {
                return;
            }
            if e.is("mc", "AlternateContent") {
                if let Some(b) = e.alternate_branch() {
                    walk(b, at, starts, ends);
                }
                return;
            }
            if e.is("w", "t") || e.is("w", "tab") || e.is("w", "br") || e.is("w", "cr") {
                at.1 += paragraph_text(e).len();
                return;
            }
            for c in e.elements() {
                walk(c, at, starts, ends);
            }
        }
        let (mut starts, mut ends) = (BTreeMap::new(), BTreeMap::new());
        for (i, p) in self
            .doc
            .body()
            .elements()
            .filter(|p| !p.is("w", "sectPr"))
            .enumerate()
        {
            if p.is("w", "p") {
                walk(p, &mut (i, 0), &mut starts, &mut ends);
            }
        }
        starts
            .into_iter()
            .map(|(id, a)| (id, (a, ends.get(&id).copied().unwrap_or(a))))
            .collect()
    }
    pub(in crate::office) fn select_comment(&mut self, id: i64) -> io::Result<entry::Entry> {
        let (a, b) = self
            .comment_ranges()
            .get(&id)
            .copied()
            .ok_or_else(|| invalid("未找到正文批注锚点"))?;
        self.target = Target {
            block: b.0,
            cell: None,
        };
        self.flow = (a.0 != b.0).then_some((a, b));
        let mut entry = self.entry()?;
        let text = entry.editor.committed();
        let acp = |n| text.get(..n).map_or(0, |s| s.encode_utf16().count());
        let selection = acp(if a.0 == b.0 { a.1 } else { 0 })..acp(b.1);
        entry.editor.select_acp(selection);
        Ok(entry)
    }
    pub(in crate::office) fn bands(&self) -> (String, String) {
        (
            self.doc.header_text().unwrap_or_default(),
            self.doc.footer_text().unwrap_or_default(),
        )
    }
    pub(in crate::office) fn comment_text(&self, id: i64) -> Option<String> {
        self.doc
            .comments()
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.text)
    }
    pub(super) fn review_command(&mut self, cmd: &WordCmd) -> io::Result<Option<bool>> {
        let t = self.target;
        match cmd {
            WordCmd::TableRow(insert) | WordCmd::TableColumn(insert) => {
                let n = t.cell.ok_or_else(|| invalid("请选择表格单元格"))?;
                let (mut row, mut col, _) = cells(table(&self.doc, t.block)?)
                    .nth(n)
                    .ok_or_else(|| invalid("单元格已移除"))?;
                self.edit(|doc| {
                    match (matches!(cmd, WordCmd::TableColumn(_)), insert) {
                        (false, true) => row = doc.insert_table_row(t.block, Some(row), None)?,
                        (false, false) => doc.delete_table_row(t.block, row)?,
                        (true, true) => col = doc.insert_table_column(t.block, Some(col), None)?,
                        (true, false) => doc.delete_table_column(t.block, col)?,
                    }
                    Ok(())
                })?;
                self.target.cell = cells(table(&self.doc, t.block)?)
                    .enumerate()
                    .min_by_key(|(_, (r, c, _))| (r.abs_diff(row), c.abs_diff(col)))
                    .map(|(i, _)| i);
                self.typing = None;
            }
            WordCmd::SetBands(header, footer) => {
                let (old_header, old_footer) = self.bands();
                if *header == old_header && *footer == old_footer {
                    return Ok(Some(false));
                }
                self.edit(|doc| {
                    if *header != old_header {
                        doc.set_header_text(header)?;
                    }
                    if *footer != old_footer {
                        doc.set_footer_text(footer)?;
                    }
                    Ok(())
                })?;
            }
            WordCmd::SaveComment(id, text) => {
                let text = text.trim();
                if text.is_empty() {
                    return Err(invalid("请输入批注内容"));
                }
                if id.is_some_and(|i| self.comment_text(i).as_deref() == Some(text)) {
                    return Ok(Some(false));
                }
                self.edit(|doc| {
                    let key = match id {
                        Some(id) => *id,
                        None => doc.add_comment_on_paragraph(t.block, "文澜", "", text)?,
                    }
                    .to_string();
                    let comment = doc
                        .parts
                        .values_mut()
                        .filter(|p| p.is("w", "comments"))
                        .flat_map(|p| p.elements_mut())
                        .find(|c| c.is("w", "comment") && c.attr("w:id") == Some(&key))
                        .ok_or_else(|| invalid("批注已移除"))?;
                    if comment.attr("w:date") == Some("") {
                        comment.remove_attr("w:date");
                    }
                    if id.is_some() {
                        comment
                            .children
                            .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "p")));
                        for line in text.lines() {
                            comment.push(docx::paragraph(line));
                        }
                    }
                    Ok(())
                })?;
                self.review = true;
            }
            WordCmd::AcceptNext => {
                let revisions = self.doc.list_revisions();
                if revisions.is_empty() {
                    return Ok(Some(false));
                }
                let idx = self
                    .next_revision
                    .and_then(|id| revisions.iter().position(|r| r.id == id))
                    .or_else(|| {
                        revisions
                            .iter()
                            .position(|r| r.block_index.is_some_and(|i| i >= t.block))
                    })
                    .unwrap_or(0);
                let selected = revisions[idx].id;
                self.edit(|doc| {
                    doc.resolve_revision_by_id(selected, docx::Decision::Accept)
                        .map(|_| ())
                })?;
                self.next_revision = revisions
                    .iter()
                    .cycle()
                    .skip(idx + 1)
                    .take(revisions.len() - 1)
                    .map(|r| r.id)
                    .next();
                self.review = true;
            }
            WordCmd::DeleteComment(id) => {
                if self.comment_text(*id).is_none() {
                    return Ok(Some(false));
                }
                self.edit(|doc| doc.delete_comment(*id).map(|_| ()))?;
            }
            WordCmd::ResolveOne(id, decision) => {
                if !self.doc.list_revisions().iter().any(|r| r.id == *id) {
                    return Ok(Some(false));
                }
                self.edit(|doc| doc.resolve_revision_by_id(*id, *decision).map(|_| ()))?;
                if target_content(&self.doc, t).is_err() {
                    self.target = first_target(&self.doc);
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(true))
    }
    pub(super) fn review_drawer<'a>(
        &'a self,
        ui: &'a UiTheme,
        selection: Option<Range<usize>>,
    ) -> iced::Element<'a, Message> {
        let cmd = |c| Message::Word(WordEvent::Cmd(c));
        let button = |label, c| ui.action(label, cmd(c), Button::Outline);
        let card = |body: widget::Column<'a, Message>| {
            container(body.spacing(4))
                .width(Fill)
                .padding(8)
                .style(move |_| ui.panel(T::Card, Some(T::Border), 6., false))
        };
        let revisions = self.doc.list_revisions();
        let comments = self.doc.comments();
        let mut review = column![
            row![
                ui.heading("批注与修订", 16.),
                widget::Space::new().width(Fill),
                button(
                    if self.markup {
                        "显示最终定稿"
                    } else {
                        "显示修订标记"
                    },
                    WordCmd::Markup
                ),
                button("×", WordCmd::Review)
            ]
            .align_y(iced::Alignment::Center),
            ui.label(
                if self.doc.is_tracking() {
                    "正在跟踪修订"
                } else {
                    "修订跟踪已关闭"
                },
                12.,
                T::SecondaryText
            ),
            ui.heading(format!("批注  {}", comments.len()), 14.)
        ]
        .spacing(8);
        if self.target.cell.is_none() {
            review = review.push(button("添加批注", WordCmd::Comment(None)));
        }
        let anchors = self.comment_ranges();
        let selected = self.flow.or_else(|| {
            selection.map(|r| ((self.target.block, r.start), (self.target.block, r.end)))
        });
        for c in comments {
            let anchor = anchors.get(&c.id);
            let active = anchor
                .zip(selected)
                .is_some_and(|(&(lo, hi), (a, b))| a.min(b) <= hi && b.max(a) >= lo);
            review = review.push(card(column![
                ui.label(c.author, 12., T::SecondaryText),
                ui.action(
                    c.text,
                    Message::Word(WordEvent::CommentAnchor(c.id)),
                    if active {
                        Button::Active
                    } else {
                        Button::Plain
                    }
                )
                .on_press_maybe(anchor.map(|_| Message::Word(WordEvent::CommentAnchor(c.id))))
                .width(Fill),
                row![
                    button("编辑", WordCmd::Comment(Some(c.id))),
                    Preview::tool(
                        ui,
                        crate::ui::UiIcon::CommentDelete,
                        "删除批注",
                        Some(cmd(WordCmd::DeleteComment(c.id)))
                    )
                ]
                .spacing(4)
            ]));
        }
        review = review.push(ui.heading(format!("修订  {}", revisions.len()), 14.));
        for r in revisions {
            let kind = match r.kind {
                docx::RevisionKind::Insertion => "插入",
                docx::RevisionKind::Deletion => "删除",
            };
            review = review.push(card(column![
                ui.label(
                    format!("{} · {kind}", r.author),
                    12.,
                    if self.next_revision == Some(r.id) {
                        T::Primary
                    } else {
                        T::SecondaryText
                    }
                ),
                ui.label(r.text, 13., T::Text),
                row![
                    button("接受", WordCmd::ResolveOne(r.id, docx::Decision::Accept)),
                    button("拒绝", WordCmd::ResolveOne(r.id, docx::Decision::Reject))
                ]
                .spacing(4)
            ]));
        }
        container(crate::ui::floating_scroll(review))
            .width(232)
            .height(Fill)
            .padding(10)
            .style(move |_| ui.panel(T::Sidebar, Some(T::Border), 0., false))
            .into()
    }
}
