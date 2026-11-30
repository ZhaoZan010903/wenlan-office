use super::*;
use crate::ui::Button as B;
use crate::ui::floating_scroll;
use iced::{
    Alignment, Length,
    widget::{Column, Row, canvas, column, container, image, row},
};
use wenlan_model::drawing::ColorToken as T;
fn label_for(kind: PageTextKind) -> &'static str {
    match kind {
        PageTextKind::Text => "可选择文字",
        PageTextKind::MissingUnicodeMapping => "此页文字暂不可选",
        PageTextKind::ScannedImage => "扫描页",
        PageTextKind::GraphicsOnly => "图形页",
        PageTextKind::Blank => "空白页",
    }
}
impl PdfView {
    pub fn copy_tools() -> [(crate::ui::UiIcon, &'static str, PdfMessage); 2] {
        [
            (crate::ui::UiIcon::Watermark, "水印", PdfMessage::Watermark),
            (
                crate::ui::UiIcon::LockPdf,
                "加密另存为",
                PdfMessage::EncryptedCopy,
            ),
        ]
    }
    pub(super) fn controls<'a>(
        &'a self,
        ui: &'a UiTheme,
        sidebar_width: f32,
        drawer_width: f32,
    ) -> Element<'a, PdfMessage> {
        use PdfMessage as M;
        let mut top = Column::new().spacing(4).padding([3, 10]);
        if self.tab == PdfTab::Organize {
            top = top.push(
                row![
                    ui.label("提取页码", 12., T::ImportantText),
                    text_input("1,3-5", &self.range)
                        .id("wenlan-pdf-range")
                        .on_input(M::Range)
                        .width(110)
                        .size(12)
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            );
        }
        if self.show_find {
            let n = self.hits.hits.len();
            let count = if self.searching {
                "搜索中…".into()
            } else if self.hits.more {
                format!("{} / {n}+", self.hit + 1)
            } else if n == 0 {
                "0 项命中".into()
            } else {
                format!("{} / {n}", self.hit + 1)
            };
            top = top.push(
                row![
                    text_input("查找 PDF 文字", &self.query)
                        .id("wenlan-pdf-find")
                        .on_input(M::SearchText)
                        .on_submit(M::NextHit(true))
                        .size(13)
                        .width(175),
                    ui.action(
                        if self.all_pages { "全文" } else { "本页" },
                        M::AllPages(!self.all_pages),
                        B::Active
                    ),
                    ui.action("上一项", M::NextHit(false), B::Plain),
                    ui.action("下一项", M::NextHit(true), B::Plain),
                    ui.label(count, 12., T::ImportantText)
                ]
                .spacing(3)
                .align_y(Alignment::Center)
                .wrap(),
            );
        }
        if self.note_position.is_some() {
            top = top.push(
                row![
                    text_input("便签内容", &self.note)
                        .id("wenlan-pdf-note")
                        .on_input(M::NoteText)
                        .on_submit(M::ApplyNote)
                        .size(14),
                    ui.action("添加便签", M::ApplyNote, B::Primary),
                    ui.action("取消", M::CancelNote, B::Plain)
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
        if let Some(note) = &self.opened_note {
            top = top.push(
                row![
                    floating_scroll(ui.label(note, 13., T::Text))
                        .height(64)
                        .width(Length::Fill),
                    ui.action("关闭便签", M::CancelNote, B::Plain)
                ]
                .spacing(6),
            );
        }
        if self.delete_confirm || self.original_confirm || self.copy_confirm.is_some() {
            let (msg, yes, no) = if self.delete_confirm {
                (
                    "从文档中移除这一页？",
                    M::ConfirmDelete(true),
                    M::ConfirmDelete(false),
                )
            } else if self.original_confirm {
                (
                    "将更改保存到原文件？你可以在历史备份中恢复上一次的版本。",
                    M::WriteOriginal,
                    M::CancelCopy,
                )
            } else {
                (
                    "修改后副本的原有数字签名将失效。签名原件会保留。",
                    M::ConfirmCopy,
                    M::CancelCopy,
                )
            };
            top = top.push(
                row![
                    ui.label(msg, 13., T::ImportantText),
                    ui.action("继续", yes, B::Primary),
                    ui.action("取消", no, B::Outline)
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .wrap(),
            );
        }
        if self.signed() {
            top = top.push(ui.label("数字签名保护 · 编辑结果仅可另存副本", 12., T::Danger));
        }
        let panel = ui.panel(T::Toolbar, Some(T::Border), 0., false);
        let top = container(top).width(Length::Fill).style(move |_| panel);
        let mut content = Row::new().height(Length::Fill);
        if sidebar_width > 0.5 {
            let mut nav = column![
                row![
                    ui.action(
                        "缩略图",
                        M::ShowOutlines(false),
                        if self.outlines { B::Plain } else { B::Active }
                    ),
                    ui.action(
                        "书签",
                        M::ShowOutlines(true),
                        if self.outlines { B::Active } else { B::Plain }
                    )
                ]
                .spacing(3)
            ]
            .spacing(8)
            .padding(8);
            if self.outlines
                && let Some(sheet) = self.history.sheets.get(self.page)
            {
                let mut items = Column::new().spacing(4);

                let mut outline = sheet
                    .source
                    .nav
                    .outlines
                    .iter()
                    .rev()
                    .map(|m| (0usize, m))
                    .collect::<Vec<_>>();
                let mut count = 0;
                while let Some((depth, b)) = outline.pop() {
                    if count == self.outline_offset.saturating_add(80) {
                        items =
                            items.push(ui.action("更多书签 ›", M::OutlineOffset(count), B::Plain));
                        break;
                    }
                    count += 1;
                    for child in b.children.iter().rev() {
                        outline.push((depth + 1, child));
                    }
                    if count <= self.outline_offset {
                        continue;
                    }
                    if self.outline_offset > 0 && count == self.outline_offset + 1 {
                        items = items.push(ui.action(
                            "‹ 上一组",
                            M::OutlineOffset(self.outline_offset.saturating_sub(80)),
                            B::Plain,
                        ));
                    }
                    if let Some(d) = &b.destination {
                        items = items.push(ui.action(
                            format!("{}{}", "  ".repeat(depth.min(4)), b.title),
                            M::GoDestination(d.clone()),
                            B::Plain,
                        ));
                    } else {
                        items = items.push(ui.label(&b.title, 12., T::SecondaryText));
                    }
                }
                if self.outline_offset > 0 && count <= self.outline_offset {
                    items = items.push(ui.action("返回目录首页", M::OutlineOffset(0), B::Plain));
                }
                if count == 0 {
                    items = items.push(ui.label("文稿未设置书签", 12., T::SecondaryText));
                }
                nav = nav.push(floating_scroll(items));
            } else {
                let range = self.thumbnail_range();
                let mut pages = Column::new()
                    .push(iced::widget::Space::new().height(range.start as f32 * 122.));
                for i in range.clone() {
                    let handle = self
                        .scene
                        .thumbs
                        .iter()
                        .find(|(j, _)| *j == i)
                        .map(|(_, h)| h.clone());
                    let bg = if i == self.page { T::Selected } else { T::Card };
                    let b = ui.panel(
                        bg,
                        Some(if i == self.page {
                            T::Primary
                        } else {
                            T::Border
                        }),
                        5.,
                        false,
                    );
                    let thumb = container(
                        column![
                            if let Some(handle) = handle {
                                iced::Element::from(image(handle).width(85).height(91))
                            } else {
                                iced::Element::from(iced::widget::Space::new().width(85).height(91))
                            },
                            ui.label(self.page_label(i), 12., T::ImportantText)
                        ]
                        .align_x(Alignment::Center),
                    )
                    .padding(4)
                    .width(Length::Fill)
                    .align_x(Alignment::Center)
                    .style(move |_| b);
                    pages = pages.push(
                        iced::widget::mouse_area(container(thumb).height(122))
                            .on_press(M::Goto(i))
                            .on_right_press(M::ContextThumbnail(i))
                            .interaction(iced::mouse::Interaction::Pointer),
                    );
                }
                pages = pages.push(
                    iced::widget::Space::new()
                        .height(self.page_count().saturating_sub(range.end) as f32 * 122.),
                );
                nav = nav.push(
                    floating_scroll(crate::ui::reorderable(
                        pages,
                        std::iter::once(None)
                            .chain(range.clone().map(Some))
                            .chain(std::iter::once(None))
                            .collect(),
                        M::Reorder,
                    ))
                    .id("wenlan-pdf-thumbnails")
                    .on_scroll(|v| M::ThumbnailViewport(v.absolute_offset().y, v.bounds().height)),
                );
            }
            let bg = ui.panel(T::Sidebar, Some(T::Border), 0., false);
            content = content.push(
                container(nav)
                    .width(sidebar_width)
                    .clip(true)
                    .height(Length::Fill)
                    .style(move |_| bg),
            );
        }
        content = content.push(
            canvas(viewport::Paper { pdf: self, ui })
                .width(Length::Fill)
                .height(Length::Fill),
        );

        if drawer_width > 0.5
            && let Some(sheet) = self.history.sheets.get(self.page)
        {
            use wenlan_pdf::annotations::Annotation;

            let mut entries = Column::new().spacing(7);
            for original in self.scene.notes.get(&self.page).into_iter().flatten() {
                let label = match original {
                    Annotation::Highlight { .. } => "文本高亮",
                    Annotation::TextLine { strike, .. } => {
                        if *strike {
                            "删除线"
                        } else {
                            "下划线"
                        }
                    }
                    Annotation::Note { contents, .. } => contents,
                };
                entries = entries.push(ui.label(label, 13., T::Text));
            }
            for mark in &sheet.marks {
                let label = match mark {
                    Mark::Highlight(..) => "文本高亮",
                    Mark::TextLine(_, _, strike) => {
                        if *strike {
                            "删除线"
                        } else {
                            "下划线"
                        }
                    }
                    Mark::Note(_, s) => s.as_str(),
                };
                entries = entries.push(ui.label(label, 13., T::Text));
            }
            if sheet.marks.is_empty() && self.scene.notes.get(&self.page).is_none_or(Vec::is_empty)
            {
                entries = entries.push(ui.label("此页暂无批注", 13., T::SecondaryText));
            }
            let side = ui.panel(T::Sidebar, Some(T::Border), 0., false);
            content = content.push(
                container(
                    column![
                        row![
                            ui.heading("本页批注", 14.),
                            iced::widget::Space::new().width(Length::Fill),
                            ui.action("×", M::Comments, B::Plain)
                        ]
                        .align_y(Alignment::Center),
                        floating_scroll(entries).height(Length::Fill)
                    ]
                    .spacing(10),
                )
                .padding(10)
                .width(drawer_width)
                .clip(true)
                .height(Length::Fill)
                .style(move |_| side),
            );
        }
        column![top, content].height(Length::Fill).into()
    }

    fn zoom_picker<'a>(&self, ui: &UiTheme) -> Element<'a, PdfMessage> {
        use PdfMessage as M;
        let zoom_label = self
            .layout
            .pages
            .get(self.page)
            .map_or_else(|| "缩放".to_owned(), |p| format!("{:.0}%", p.scale * 75.));
        let secondary = ui.color(T::ImportantText);
        let foreground = ui.color(T::Text);
        let edge = ui.color(T::Border);
        let fill = ui.color(T::Card);
        iced::widget::pick_list(
            [50, 75, 100, 125, 150, 200, 300, 400].map(Zoom::Percent),
            match self.zoom {
                Zoom::Percent(_) => Some(self.zoom),
                _ => None,
            },
            M::Zoom,
        )
        .placeholder(zoom_label)
        .style(move |theme, status| {
            let mut style = iced::widget::pick_list::default(theme, status);
            style.placeholder_color = secondary;
            style.text_color = foreground;
            style.handle_color = secondary;
            style.background = fill.into();
            style.border.color = edge;
            style
        })
        .width(74)
        .text_size(12)
        .padding([4, 6])
        .into()
    }

    pub fn status_controls<'a>(&'a self, ui: &'a UiTheme) -> Element<'a, PdfMessage> {
        use PdfMessage as M;
        let kind = match self.scene.layers.get(&self.page) {
            Some(layer) => label_for(layer.kind),
            None if self.rendering => "读取页面…",
            None => "文字层不可用",
        };
        let page = format!("/ {}", self.page_count());
        let mut controls = row![
            ui.action("‹", M::Goto(self.page.saturating_sub(1)), B::Plain)
                .padding([0, 6]),
            text_input("页", &self.jump)
                .id("wenlan-pdf-page")
                .on_input(M::PageNumber)
                .on_submit(M::JumpPage)
                .width(42)
                .size(12)
                .padding([1, 4]),
            ui.label(page, 12., T::SecondaryText),
            ui.action(
                "›",
                M::Goto((self.page + 1).min(self.page_count().saturating_sub(1))),
                B::Plain
            )
            .padding([0, 6]),
            ui.label(kind, 11., T::SecondaryText)
        ];
        if let Some((summary, details)) = self.scene.warning_text() {
            let panel = ui.panel(T::Popover, Some(T::Border), 8., true);
            let hint = iced::widget::tooltip(
                ui.label(summary, 12., T::ImportantText),
                ui.label(details, 12., T::Text),
                iced::widget::tooltip::Position::Top,
            )
            .padding(8)
            .gap(4)
            .snap_within_viewport(true)
            .style(move |_| panel);
            controls = controls.push(hint);
        }
        controls
            .push(iced::widget::Space::new().width(Length::Fill))
            .push(self.zoom_picker(ui))
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
    }
    fn page_label(&self, i: usize) -> String {
        let Some(s) = self.history.sheets.get(i) else {
            return "页面不可用".into();
        };
        let label = s
            .source
            .nav
            .page_labels
            .get(s.index)
            .map(String::as_str)
            .unwrap_or("");
        if !label.is_empty() && label != (i + 1).to_string() {
            format!("{} · {label}", i + 1)
        } else {
            format!("第 {} 页", i + 1)
        }
    }
}
