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
impl Word {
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
    pub(super) fn review_drawer<'a>(&'a self, ui: &'a UiTheme) -> iced::Element<'a, Message> {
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
        for c in comments {
            review = review.push(card(column![
                ui.label(c.author, 12., T::SecondaryText),
                ui.label(c.text, 13., T::Text),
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
                ui.label(format!("{} · {kind}", r.author), 12., T::SecondaryText),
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
