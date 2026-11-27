use super::*;
use crate::ui::{Button, UiTheme};
use iced::{
    Element, Length,
    widget::{Column, column, container, row, scrollable, text_input},
};
use wenlan_model::drawing::ColorToken as T;

type E<'a> = Element<'a, WritingMsg>;

impl Writing {
    pub fn panel_tools<'a>(&'a self, ui: &'a UiTheme) -> Option<E<'a>> {
        if !self.panel.find && !self.panel.goto && self.job.is_none() {
            return None;
        }
        let plain = Button::Plain;
        let mut out = Column::new().spacing(4);
        if self.panel.find {
            let mut find = row![
                text_input("查找", &self.panel.query)
                    .id("writing-find")
                    .on_input(WritingMsg::Query)
                    .on_submit(WritingMsg::Search)
                    .width(Length::FillPortion(2)),
                ui.action("查找", WritingMsg::Search, Button::Outline),
                text_input("替换为", &self.panel.replacement)
                    .on_input(WritingMsg::Replacement)
                    .width(Length::FillPortion(2)),
                ui.action("替换", WritingMsg::ReplaceOne, plain),
                ui.action("全部", WritingMsg::ReplaceAll, plain)
            ]
            .spacing(4);
            if !self.panel.hits.is_empty() {
                let next = self
                    .panel
                    .hits
                    .iter()
                    .position(|r| r.start >= self.selected().end)
                    .unwrap_or(0);
                find = find.push(ui.action("下一处", WritingMsg::HitResult(next), plain));
            }
            out = out.push(find.push(ui.action("×", WritingMsg::ClosePanel, plain)));
        }
        if self.panel.goto {
            out = out.push(
                row![
                    text_input("输入行号", &self.panel.number)
                        .id("writing-goto")
                        .on_input(WritingMsg::Goto)
                        .on_submit(WritingMsg::Go)
                        .width(130),
                    ui.action("转到", WritingMsg::Go, Button::Primary),
                    ui.action("关闭", WritingMsg::ClosePanel, plain)
                ]
                .spacing(5),
            );
        }
        if self.job.is_some() {
            out = out.push(
                row![
                    ui.label(self.message.clone(), 12., T::SecondaryText),
                    ui.action("取消", WritingMsg::CancelJob, plain)
                ]
                .spacing(6),
            );
        }
        Some(container(out).width(Length::Fill).padding([4, 6]).into())
    }

    pub fn outline<'a>(&'a self, ui: &'a UiTheme) -> E<'a> {
        let mut out = Column::new().spacing(2);
        match &self.body {
            Body::Markdown { doc, .. } => {
                let current = self
                    .headings
                    .iter()
                    .rposition(|h| doc.blocks()[h.block].range.start <= doc.view.head);
                for (idx, h) in self.headings.iter().enumerate() {
                    out = out.push(
                        ui.action(
                            format!(
                                "{}{}",
                                "  ".repeat(h.level.saturating_sub(1).min(4) as usize),
                                h.title
                            ),
                            WritingMsg::JumpHeading(h.block),
                            if current == Some(idx) {
                                Button::Active
                            } else {
                                Button::Plain
                            },
                        )
                        .width(Length::Fill),
                    );
                }
            }
            Body::Text { doc, .. } => {
                out = out.push(ui.label("行书签", 12., T::ImportantText));
                for pos in doc.bookmarks().take(512) {
                    let n = doc.line_at_utf16(pos).unwrap_or(0) + 1;
                    out = out.push(ui.action(
                        format!("第 {n} 行"),
                        WritingMsg::BookmarkLine(n),
                        Button::Plain,
                    ));
                }
            }
        }
        scrollable(out).height(Length::Shrink).into()
    }

    pub fn references(&self) -> &BTreeMap<String, markdown::Reference> {
        &self.references
    }

    pub fn in_table(&self) -> bool {
        matches!(&self.body, Body::Markdown {doc,..} if matches!(doc.blocks().get(doc.block_at(doc.view.head)).map(|b|&b.kind),Some(BlockKind::Table)))
    }

    pub fn bookmark_lines(&self) -> Vec<usize> {
        match &self.body {
            Body::Text { doc, .. } => doc
                .bookmarks()
                .take(512)
                .filter_map(|pos| doc.line_at_utf16(pos).ok().map(|n| n + 1))
                .collect(),
            _ => vec![],
        }
    }

    pub fn stats(&self) -> &markdown::Statistics {
        &self.stats
    }

    pub fn view_modes(&self) -> (bool, bool, bool) {
        match &self.body {
            Body::Markdown { doc, .. } => (
                doc.view.mode == Mode::Source,
                doc.view.focus,
                doc.view.typewriter,
            ),
            _ => (false, false, false),
        }
    }

    pub fn encoding_label(&self) -> String {
        let (encoding, bom) = match &self.body {
            Body::Markdown { bom, .. } => (TextEncoding::Utf8, *bom),
            Body::Text { doc, .. } => {
                let f = doc.format();
                (f.encoding, f.bom)
            }
        };
        format!(
            "{}{}",
            encoding_name(encoding),
            if bom { " BOM" } else { "" }
        )
    }

    pub fn ending_label(&self) -> &'static str {
        match &self.body {
            Body::Text { doc, .. } => {
                let f = doc.format();
                if f.mixed_endings {
                    "混合"
                } else {
                    ending_name(f.preferred_ending)
                }
            }
            Body::Markdown { .. } => self.markdown_ending,
        }
    }

    pub fn current_line(&self) -> usize {
        self.line_at(self.selection().1) + 1
    }

    pub fn feedback(&self) -> &str {
        &self.message
    }

    pub fn language_picker<'a>(&'a self, ui: &'a UiTheme) -> Option<(Rect, E<'a>)> {
        if !self.panel.languages {
            return None;
        }
        let &(anchor, _, _) = self.tools.iter().find(|(_, i, msg)| {
            self.fence() == Some(*i) && matches!(msg, WritingMsg::LanguagePicker)
        })?;
        let mut options = Column::new();
        for language in markdown::languages::suggestions(&self.panel.language) {
            options = options.push(
                ui.action(
                    language,
                    WritingMsg::Language(language.into()),
                    Button::Plain,
                )
                .width(Length::Fill),
            );
        }
        let style = ui.panel(T::Popover, Some(T::Border), 5., true);
        Some((
            anchor,
            container(
                column![
                    text_input("搜索语言", &self.panel.language)
                        .id("writing-language")
                        .on_input(WritingMsg::LanguageQuery)
                        .size(13),
                    scrollable(options).height(136),
                    ui.action("关闭", WritingMsg::ClosePanel, Button::Plain)
                ]
                .spacing(3),
            )
            .padding(6)
            .width(190)
            .style(move |_| style)
            .into(),
        ))
    }
}
