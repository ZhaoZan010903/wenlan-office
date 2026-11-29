use super::*;
use crate::ui::{Button, UiTheme};
use crate::ui::{floating_scroll, text_input};
use iced::{
    Element, Length,
    widget::{Column, column, container, row},
};
use wenlan_model::drawing::ColorToken as T;

type E<'a> = Element<'a, WritingMsg>;
fn picker_bounds(anchor: Rect, viewport: iced::Size) -> Rect {
    let w = f64::from(viewport.width.max(0.));
    let h = f64::from(viewport.height.max(0.));
    let width = 222_f64.min(w);
    let below = (anchor.y + anchor.height + 4.).clamp(0., h);
    let above = (anchor.y - 4.).clamp(0., h);
    let open_down = h - below >= 240. || h - below >= above;
    let space = if open_down { h - below } else { above };
    // On a short viewport allow overlap with the trigger so the search row and results fit.
    let height = space.clamp(106., 240.).min(h);
    let y = if open_down { below } else { above - height };
    Rect {
        x: anchor.x.clamp(0., w - width),
        y: y.clamp(0., h - height),
        width,
        height,
    }
}

struct Caret {
    rect: Rect,
    color: iced::Color,
    epoch: std::time::Instant,
    steady: bool,
}
impl iced::widget::canvas::Program<WritingMsg> for Caret {
    type State = ();
    fn update(
        &self,
        _: &mut (),
        event: &iced::Event,
        _: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Option<iced::widget::Action<WritingMsg>> {
        if !self.steady
            && matches!(
                event,
                iced::Event::Window(iced::window::Event::RedrawRequested(_))
            )
        {
            return Some(iced::widget::Action::request_redraw_at(
                std::time::Instant::now() + std::time::Duration::from_millis(65),
            ));
        }
        None
    }
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        let mut frame = iced::widget::canvas::Frame::new(renderer, bounds.size());
        let time = self.epoch.elapsed().as_secs_f32();
        let alpha = if self.steady || time < 0.6 {
            1.
        } else {
            0.54 + 0.46 * ((time - 0.6) * std::f32::consts::TAU / 1.35).cos()
        };
        frame.fill_rectangle(
            iced::Point::new(self.rect.x as f32, self.rect.y as f32),
            iced::Size::new(self.rect.width as f32, self.rect.height as f32),
            self.color.scale_alpha(alpha),
        );
        vec![frame.into_geometry()]
    }
}

impl Writing {
    pub fn ribbon_active(&self, message: &WritingMsg) -> bool {
        use WritingMsg as W;
        match message {
            W::ToggleMode => self.view_modes().0,
            W::Focus => self.view_modes().1,
            W::Typewriter => self.view_modes().2,
            W::ToggleEndings => self.show_endings,
            W::PageWidth(wide) => self.wide == *wide,
            W::SetTheme(theme) => self.theme == *theme,
            W::OpenFind => self.panel.find,
            W::OpenGoto => self.panel.goto,
            W::ToggleCase => self.panel.case_sensitive,
            W::ToggleRegex => self.panel.regex,
            _ => match &self.body {
                Body::Text { doc, head, .. } => {
                    let format = doc.format();
                    match message {
                        W::ToggleWrap => self.text_wrap,
                        W::Bookmark => doc
                            .line_at_utf16(*head)
                            .and_then(|line| doc.line_range(line))
                            .is_ok_and(|r| doc.bookmarks().any(|b| b == r.start)),
                        W::FormatEncoding(e, bom) => format.encoding == *e && format.bom == *bom,
                        W::Ending(e) => !format.mixed_endings && format.preferred_ending == *e,
                        _ => false,
                    }
                }
                Body::Markdown { doc, .. } => {
                    let Some(block) = doc.blocks().get(doc.block_at(doc.view.head)) else {
                        return false;
                    };
                    let line = doc
                        .line_range(doc.line_at(doc.view.head))
                        .map(|r| doc.source()[r].trim_start())
                        .unwrap_or("");
                    match message {
                        W::ToggleWrap => doc.view.soft_wrap,
                        W::Mark(marker) => {
                            use markdown::InlineKind as K;
                            let kind = match *marker {
                                "**" => K::Strong,
                                "*" => K::Emphasis,
                                "<u>" => K::Underline,
                                "~~" => K::Strike,
                                "`" => K::Code,
                                "==" => K::Highlight,
                                _ => return false,
                            };
                            self.inline_styles.contains(&kind)
                                || (self.selected().is_empty()
                                    && commands::surrounding_mark(doc.source(), &self.selected())
                                        .is_some_and(|(open, _)| open == *marker))
                        }
                        W::Link => self
                            .inline_styles
                            .iter()
                            .any(|k| matches!(k, markdown::InlineKind::Link(_))),
                        W::List(ordered) => {
                            block.kind == BlockKind::List
                                && line.as_bytes().first().is_some_and(u8::is_ascii_digit)
                                    == *ordered
                        }
                        W::InsertBlock(kind) => match kind {
                            markdown::InsertBlock::Heading(n) => {
                                block.kind == BlockKind::Heading(*n)
                            }
                            markdown::InsertBlock::Paragraph => {
                                matches!(block.kind, BlockKind::Paragraph | BlockKind::Blank)
                            }
                            markdown::InsertBlock::Quote => block.kind == BlockKind::Quote,
                            markdown::InsertBlock::Task => {
                                block.kind == BlockKind::List
                                    && line
                                        .get(2..5)
                                        .is_some_and(|token| matches!(token, "[ ]" | "[x]" | "[X]"))
                            }
                            _ => false,
                        },
                        W::Align(a) => doc.current_alignment().is_some_and(|align| {
                            align == *a || (align == Alignment::Default && *a == Alignment::Left)
                        }),
                        _ => false,
                    }
                }
            },
        }
    }
    pub fn caret_overlay(&self, ui: &UiTheme) -> Option<E<'_>> {
        if !self.caret_visible || !self.caret_blink {
            return None;
        }
        let c = self.theme.apply(&ui.model).color(T::Focus);
        Some(
            iced::widget::canvas(Caret {
                rect: self.caret,
                color: iced::Color::from_rgba8(c.r, c.g, c.b, 1.),
                epoch: self.caret_epoch,
                steady: self.preedit.is_some(),
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        )
    }
    pub fn job_progress(&self) -> Option<f32> {
        self.job
            .as_ref()
            .map(|_| self.progress.load(Ordering::Relaxed).min(100) as f32)
    }
    pub fn panel_tools<'a>(&'a self, ui: &'a UiTheme) -> Option<E<'a>> {
        if !self.panel.find && !self.panel.goto {
            return None;
        }
        let plain = Button::Plain;
        let mut out = Column::new().spacing(4);
        if self.panel.find {
            let next = self
                .panel
                .hits
                .iter()
                .position(|r| r.start >= self.selected().end)
                .unwrap_or(0);
            out = out.push(
                row![
                    ui.heading("查找与替换", 14.),
                    iced::widget::Space::new().width(Length::Fill),
                    ui.action("×", WritingMsg::ClosePanel, plain)
                ]
                .align_y(iced::Alignment::Center),
            );
            out = out.push(
                row![
                    text_input("查找", &self.panel.query)
                        .id("writing-find")
                        .on_input(WritingMsg::Query)
                        .on_submit(WritingMsg::Search)
                        .size(13),
                    ui.action(
                        "Aa",
                        WritingMsg::ToggleCase,
                        if self.panel.case_sensitive {
                            Button::Active
                        } else {
                            plain
                        }
                    )
                ]
                .spacing(3),
            );
            if !self.is_markdown() {
                out = out.push(
                    row![
                        ui.action(
                            ".*",
                            WritingMsg::ToggleRegex,
                            if self.panel.regex {
                                Button::Active
                            } else {
                                plain
                            }
                        ),
                        ui.label(
                            format!(
                                "{}{} 处匹配",
                                self.panel.hits.len(),
                                if self.panel.limit { "+" } else { "" }
                            ),
                            12.,
                            T::SecondaryText
                        ),
                        ui.action("下一处", WritingMsg::HitResult(next), plain)
                    ]
                    .align_y(iced::Alignment::Center),
                );
            }
            out = out.push(
                row![
                    text_input("替换为", &self.panel.replacement)
                        .on_input(WritingMsg::Replacement)
                        .size(13),
                    ui.action("替换", WritingMsg::ReplaceOne, plain),
                    ui.action("全部", WritingMsg::ReplaceAll, plain)
                ]
                .spacing(3),
            );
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
        let panel = ui.panel(T::Popover, Some(T::Border), 8., true);
        Some(
            container(out)
                .width(340)
                .padding(9)
                .style(move |_| panel)
                .into(),
        )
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
        floating_scroll(out).height(Length::Shrink).into()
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

    pub fn language_picker<'a>(
        &'a self,
        ui: &'a UiTheme,
        viewport: iced::Size,
    ) -> Option<(Rect, E<'a>)> {
        if !self.panel.languages {
            return None;
        }
        let &(anchor, _, _) = self.tools.iter().find(|(_, i, msg)| {
            self.fence() == Some(*i) && matches!(msg, WritingMsg::LanguagePicker)
        })?;
        let bounds = picker_bounds(anchor, viewport);
        let matches = markdown::languages::suggestions(&self.panel.language);
        let mut options = Column::new().width(Length::Fill);
        if matches.is_empty() {
            options = options.push(ui.label("没有匹配的语言", 12., T::SecondaryText));
        }
        for language in matches {
            options = options.push(
                ui.action(
                    markdown::languages::display_name(language),
                    WritingMsg::Language(language.into()),
                    Button::Plain,
                )
                .width(Length::Fill),
            );
        }
        let style = ui.panel(T::Popover, Some(T::Border), 8., true);
        Some((
            bounds,
            container(
                column![
                    row![
                        text_input("搜索语言", &self.panel.language)
                            .id("writing-language")
                            .on_input(WritingMsg::LanguageQuery)
                            .padding([5, 7])
                            .size(13)
                            .width(Length::Fill),
                        ui.action("关闭", WritingMsg::ClosePanel, Button::Plain)
                            .padding([4, 6])
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                    ui.rule(),
                    floating_scroll(options)
                        .height(Length::Fill)
                        .width(Length::Fill)
                ]
                .height(Length::Fill)
                .spacing(5),
            )
            .padding(6)
            .width(bounds.width as f32)
            .height(bounds.height as f32)
            .clip(true)
            .style(move |_| style)
            .into(),
        ))
    }
}
