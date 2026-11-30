use super::*;
use crate::ui::{Button, text_input};
use iced::widget::{column, row};
use std::ops::Range;

#[derive(Clone, Debug)]
pub enum FindEvent {
    Open(bool),
    Close,
    Query(String),
    Replacement(String),
    Step(bool),
    Replace(bool),
    Case,
    Whole,
    Formulas,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Location {
    Word(word_edit::Target),
    Sheet(workbook::Pos),
}
#[derive(Clone, Debug)]
pub(super) struct Match {
    pub location: Location,
    pub bytes: Range<usize>,
}
#[derive(Clone, Default)]
pub(super) struct Find {
    pub open: bool,
    replace: bool,
    query: String,
    replacement: String,
    case: bool,
    whole: bool,
    pub formulas: bool,
    current: usize,
    hits: Vec<Match>,
}
impl Find {
    pub(super) fn replacing(&self) -> bool {
        self.replace
    }
    pub fn collect(&self, source: &str, location: Location, hits: &mut Vec<Match>) {
        if self.query.is_empty() {
            return;
        }
        let mut record = |bytes: Range<usize>| {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            if !self.whole
                || !(source[..bytes.start].chars().next_back().is_some_and(word)
                    || source[bytes.end..].chars().next().is_some_and(word))
            {
                hits.push(Match { location, bytes });
            }
        };
        if self.case {
            for (i, s) in source.match_indices(&self.query) {
                record(i..i + s.len());
            }
        } else if source.is_ascii() {
            for (i, s) in source
                .to_ascii_lowercase()
                .match_indices(&self.query.to_ascii_lowercase())
            {
                record(i..i + s.len());
            }
        } else {
            // Case conversion can change length. Map only complete source scalars back to UTF-8.
            let mut folded = String::new();
            let mut offsets = Vec::new();
            for (i, c) in source.char_indices() {
                offsets.push((folded.len(), i));
                folded.extend(c.to_lowercase());
            }
            offsets.push((folded.len(), source.len()));
            let original = |i| {
                offsets
                    .binary_search_by_key(&i, |(f, _)| *f)
                    .ok()
                    .map(|n| offsets[n].1)
            };
            for (i, s) in folded.match_indices(&self.query.to_lowercase()) {
                if let (Some(a), Some(b)) = (original(i), original(i + s.len())) {
                    record(a..b);
                }
            }
        }
    }
    pub fn view<'a>(&'a self, ui: &'a UiTheme, sheet: bool) -> Element<'a, Message> {
        let msg = Message::Find;
        let control = |label, event, active| {
            ui.action(
                label,
                msg(event),
                if active {
                    Button::Active
                } else {
                    Button::Plain
                },
            )
            .padding([2, 5])
        };
        let count = self.hits.len();
        let mut tools = row![
            text_input("查找", &self.query)
                .id("office-find")
                .width(142)
                .size(13)
                .on_input(|s| Message::Find(FindEvent::Query(s)))
                .on_submit(msg(FindEvent::Step(true))),
            ui.label(
                format!(
                    "{} / {count}",
                    if count == 0 { 0 } else { self.current + 1 }
                ),
                12.,
                T::SecondaryText
            ),
            control("上一项", FindEvent::Step(false), false),
            control("下一项", FindEvent::Step(true), false),
            control("区分大小写", FindEvent::Case, self.case),
            control("全词", FindEvent::Whole, self.whole)
        ]
        .spacing(3)
        .align_y(iced::Alignment::Center);
        if sheet {
            tools = tools.push(control(
                if self.formulas {
                    "按公式"
                } else {
                    "按显示值"
                },
                FindEvent::Formulas,
                self.formulas,
            ));
        }
        tools = tools
            .push(control(
                "替换",
                FindEvent::Open(!self.replace),
                self.replace,
            ))
            .push(control("关闭", FindEvent::Close, false));
        let mut bar = column![tools.wrap()].spacing(3);
        if self.replace {
            bar = bar.push(
                row![
                    text_input("替换为", &self.replacement)
                        .width(142)
                        .size(13)
                        .on_input(|s| Message::Find(FindEvent::Replacement(s)))
                        .on_submit(msg(FindEvent::Replace(false))),
                    control("替换此项", FindEvent::Replace(false), false),
                    control("全部替换", FindEvent::Replace(true), false)
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            );
        }
        container(bar)
            .width(Fill)
            .padding([4, 8])
            .style(move |_| ui.panel(T::Toolbar, Some(T::Border), 0., false))
            .into()
    }
}
#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;

impl Preview {
    pub fn finding(&self) -> bool {
        self.find.open
    }
    pub fn find_scroll(&self) -> iced::Task<Message> {
        let offset = self.find.hits.get(self.find.current).and_then(|hit| {
            let Location::Word(target) = hit.location else {
                return None;
            };
            let page = self.doc.pages.get(self.current)?;
            let bounds = self
                .doc
                .word_hits
                .get(self.current)?
                .iter()
                .find(|h| h.target == target)?
                .rect;
            Some(((bounds.y + bounds.height / 2.) / page.display.page.height as f32).clamp(0., 1.))
        });
        if self.find.open
            && let Some(y) = offset
        {
            iced::widget::operation::snap_to(
                "office-word-page",
                iced::widget::scrollable::RelativeOffset { x: 0., y },
            )
        } else {
            iced::Task::none()
        }
    }
    pub(super) fn refresh_find(&mut self) {
        let mut hits = Vec::new();
        if !self.find.query.is_empty() {
            if let Some(w) = &self.word {
                w.find_matches(&self.find, &mut hits);
            }
            if let Some(b) = &self.book {
                b.find_matches(&self.find, &mut hits);
            }
        }
        self.find.hits = hits;
        self.find.current = self
            .find
            .current
            .min(self.find.hits.len().saturating_sub(1));
    }
    pub(super) fn find_event(&mut self, event: FindEvent) -> io::Result<Option<PageRender>> {
        if self.book.is_none() && self.word.is_none() {
            return Ok(None);
        }
        if matches!(event, FindEvent::Close) {
            self.find.open = false;
            return Ok(None);
        }
        if !self.find.open && !matches!(event, FindEvent::Open(_)) {
            return Ok(None);
        }
        let before = self.revision;
        if !matches!(event, FindEvent::Replacement(_)) {
            self.commit_entry()?;
        }
        let replaced = if matches!(event, FindEvent::Replace(false)) {
            self.find.hits.get(self.find.current).cloned()
        } else {
            None
        };
        let mut reset = true;
        match event {
            FindEvent::Open(replace) => {
                self.find.open = true;
                self.find.replace = replace;
            }
            FindEvent::Query(q) => self.find.query = q,
            FindEvent::Replacement(s) => {
                self.find.replacement = s;
                return Ok(None);
            }
            FindEvent::Case => self.find.case = !self.find.case,
            FindEvent::Whole => self.find.whole = !self.find.whole,
            FindEvent::Formulas => self.find.formulas = !self.find.formulas,
            FindEvent::Step(forward) => {
                let n = self.find.hits.len().max(1);
                self.find.current = (self.find.current + if forward { 1 } else { n - 1 }) % n;
                reset = false;
            }
            FindEvent::Replace(all) => {
                let hits = if all {
                    &self.find.hits[..]
                } else {
                    self.find
                        .hits
                        .get(self.find.current)
                        .map(std::slice::from_ref)
                        .unwrap_or_default()
                };
                if !hits.is_empty() {
                    if let Some(w) = &mut self.word
                        && !(all
                            && !self.find.whole
                            && w.plain_replace_all(
                                &self.find.query,
                                &self.find.replacement,
                                self.find.case,
                            )?)
                    {
                        w.replace_matches(hits, &self.find.replacement)?;
                    }
                    if let Some(b) = &mut self.book {
                        b.replace_matches(hits, &self.find.replacement, self.find.formulas)?;
                    }
                    self.revision += 1;
                }
            }
            FindEvent::Close => return Ok(None),
        }
        if reset {
            let prior = self.find.current;
            self.refresh_find();
            self.find.current = replaced
                .and_then(|old| {
                    let end = old.bytes.start + self.find.replacement.len();
                    self.find
                        .hits
                        .iter()
                        .enumerate()
                        .skip(prior)
                        .find(|(_, h)| h.location != old.location || h.bytes.start >= end)
                        .map(|(i, _)| i)
                })
                .unwrap_or(0);
        }
        let mut page = self.requested();
        if let Some(hit) = self.find.hits.get(self.find.current) {
            match hit.location {
                Location::Word(t) => {
                    if let Some(w) = &mut self.word {
                        w.target = t;
                        let mut entry = w.entry()?;
                        let value = entry.editor.committed();
                        if let (Some(start), Some(end)) =
                            (value.get(..hit.bytes.start), value.get(..hit.bytes.end))
                        {
                            entry.editor.select_acp(
                                start.encode_utf16().count()..end.encode_utf16().count(),
                            );
                        }
                        self.entry = Some(entry);
                        page = self
                            .doc
                            .word_hits
                            .iter()
                            .position(|v| v.iter().any(|h| h.target == t))
                            .unwrap_or(page);
                    }
                }
                Location::Sheet(pos) => {
                    if let Some(b) = &mut self.book {
                        b.reveal_cell(pos);
                    }
                }
            }
        }
        if self.word.is_some()
            && (before != self.revision
                || self
                    .layout_request
                    .as_ref()
                    .is_some_and(|(i, _)| *i != page))
        {
            return Ok(Some(self.rebuild_at(page)));
        }
        if self.word.is_some() && page != self.requested() {
            return self.request(page);
        }
        Ok(None)
    }
}
