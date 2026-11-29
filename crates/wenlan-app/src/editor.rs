//! The same local editing session is used by document text and formula input.
mod layout;
mod native;
mod transform;
pub(crate) use layout::StyledRange;
pub use layout::{Glyph, TextEngine, TextRun, TextScene};
use serde::{Deserialize, Serialize};
use std::ops::Range;
pub use transform::{Box2, PaneTransform};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    byte: usize,
    upstream: bool,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Span {
    anchor: Mark,
    focus: Mark,
}
impl Span {
    fn collapsed(byte: usize) -> Self {
        let m = Mark {
            byte,
            upstream: false,
        };
        Self {
            anchor: m,
            focus: m,
        }
    }
    fn range(self) -> Range<usize> {
        self.anchor.byte.min(self.focus.byte)..self.anchor.byte.max(self.focus.byte)
    }
    fn valid(self, s: &str) -> bool {
        [self.anchor, self.focus]
            .iter()
            .all(|m| m.byte <= s.len() && floor(s, m.byte) == m.byte)
    }
}
fn floor(s: &str, i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    s.grapheme_indices(true)
        .take_while(|(b, _)| *b <= i)
        .last()
        .map_or(0, |(b, _)| b)
}
fn ceil(s: &str, i: usize) -> usize {
    s.grapheme_indices(true)
        .find(|(b, _)| *b >= i)
        .map_or(s.len(), |(b, _)| b)
}
fn units(s: &str, byte: usize) -> usize {
    s[..byte].encode_utf16().count()
}
fn byte_at(s: &str, acp: usize) -> Option<usize> {
    let mut count = 0;
    for (index, c) in s.char_indices() {
        if count == acp {
            return Some(index);
        }
        count += c.len_utf16();
        if count > acp {
            return None;
        }
    }
    (count == acp).then_some(s.len())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputPhase {
    Closed,
    Opened,
    Preedit,
    Committed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Composition {
    text: String,
    cursor: Option<(usize, usize)>,
    #[serde(default)]
    active_at_start: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Change {
    at: usize,
    before: String,
    after: String,
    old: Span,
    new: Span,
}
impl Change {
    fn apply(&self, s: &mut String, forward: bool) -> bool {
        let (from, to) = if forward {
            (&self.before, &self.after)
        } else {
            (&self.after, &self.before)
        };
        let Some(end) = self.at.checked_add(from.len()) else {
            return false;
        };
        if s.get(self.at..end) != Some(from.as_str()) {
            return false;
        }
        s.replace_range(self.at..end, to);
        true
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    version: u32,
    text: String,
    span: Span,
    phase: InputPhase,
    draft: Option<Composition>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    preferred_x: Option<f32>,
}
#[derive(Clone, Debug)]
pub struct Editor {
    state: Session,
    native: Option<native::NativeBase>,
}
impl Editor {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            native: None,
            state: Session {
                version: 1,
                text: text.into(),
                span: Span::default(),
                phase: InputPhase::Closed,
                draft: None,
                undo: vec![],
                redo: vec![],
                preferred_x: None,
            },
        }
    }
    pub fn snapshot(&self) -> Session {
        self.state.clone()
    }
    pub fn restore(s: Session) -> Result<Self, String> {
        if s.version != 1
            || !s.span.valid(&s.text)
            || s.preferred_x.is_some_and(|x| !x.is_finite())
            || (s.phase == InputPhase::Preedit) != s.draft.is_some()
        {
            return Err("invalid editor session".into());
        }
        if let Some(d) = &s.draft {
            if d.cursor.is_some_and(|(a, b)| {
                a > b || !d.text.is_char_boundary(a) || !d.text.is_char_boundary(b)
            }) {
                return Err("invalid preedit cursor".into());
            }
        }
        for (steps, forward) in [(&s.undo, false), (&s.redo, true)] {
            let mut text = s.text.clone();
            for step in steps.iter().rev() {
                let (from, to) = if forward {
                    (step.old, step.new)
                } else {
                    (step.new, step.old)
                };
                if !from.valid(&text) || !step.apply(&mut text, forward) || !to.valid(&text) {
                    return Err("invalid editor history".into());
                }
            }
        }
        Ok(Self {
            state: s,
            native: None,
        })
    }
    pub fn committed(&self) -> &str {
        &self.state.text
    }
    pub fn phase(&self) -> InputPhase {
        self.state.phase
    }
    pub fn selection(&self) -> Range<usize> {
        self.state.span.range()
    }
    pub fn selected_text(&self) -> &str {
        &self.state.text[self.selection()]
    }
    pub fn undo_depth(&self) -> usize {
        self.state.undo.len()
    }
    pub fn redo_depth(&self) -> usize {
        self.state.redo.len()
    }
    pub fn scene(&self, engine: &mut TextEngine, width: f32, font_size: f32) -> TextScene {
        self.styled_scene(engine, width, font_size, |_| Vec::new())
    }
    pub(crate) fn styled_scene(
        &self,
        engine: &mut TextEngine,
        width: f32,
        font_size: f32,
        styles: impl FnOnce(&str) -> Vec<StyledRange>,
    ) -> TextScene {
        let (text, span, draft) = self.projection();
        let styles = styles(&text);
        engine.scene(text, span, draft, width, font_size, styles)
    }
    fn projection(&self) -> (String, Span, Option<Range<usize>>) {
        let Some(d) = &self.state.draft else {
            return (self.state.text.clone(), self.state.span, None);
        };
        let replace = self.selection();
        let mut text = self.state.text.clone();
        text.replace_range(replace.clone(), &d.text);
        let (a, b) = d.cursor.unwrap_or((d.text.len(), d.text.len()));
        let (a, b) = if d.active_at_start { (b, a) } else { (a, b) };
        let offset = replace.start;
        let span = Span {
            anchor: Mark {
                byte: offset + a,
                upstream: false,
            },
            focus: Mark {
                byte: offset + b,
                upstream: false,
            },
        };
        (text, span, Some(offset..offset + d.text.len()))
    }
    pub fn ime_open(&mut self) -> bool {
        if matches!(self.state.phase, InputPhase::Opened | InputPhase::Preedit) {
            return false;
        }
        self.state.phase = InputPhase::Opened;
        true
    }
    pub fn ime_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) -> bool {
        if text.is_empty() {
            let changed = self.state.draft.take().is_some();
            // winit sends an empty marker immediately before the actual commit.
            // Keep the replacement selection and the open transaction.
            let opened = self.state.phase != InputPhase::Opened;
            self.state.phase = InputPhase::Opened;
            return changed || opened;
        }
        let cursor = cursor.map(|(a, b)| {
            let a = floor(text, a);
            let b = ceil(text, b.max(a));
            (a, b)
        });
        let d = Composition {
            text: text.into(),
            cursor,
            active_at_start: false,
        };
        if self.state.draft.as_ref() == Some(&d) {
            return false;
        }
        self.state.phase = InputPhase::Preedit;
        self.state.draft = Some(d);
        true
    }
    pub fn ime_commit(&mut self, text: &str) -> bool {
        if matches!(self.state.phase, InputPhase::Closed | InputPhase::Committed) {
            return false;
        }
        self.state.draft = None;
        self.replace(self.selection(), text);
        self.state.phase = InputPhase::Committed;
        true
    }
    pub fn ime_cancel(&mut self) -> bool {
        self.ime_close()
    }
    pub fn ime_close(&mut self) -> bool {
        self.native = None;
        let changed = self.state.phase != InputPhase::Closed;
        self.state.phase = InputPhase::Closed;
        self.state.draft = None;
        changed
    }
    pub fn insert(&mut self, text: &str) -> bool {
        if text.is_empty() || self.state.phase == InputPhase::Preedit {
            return false;
        }
        self.ime_close();
        self.replace(self.selection(), text)
    }
    fn replace(&mut self, range: Range<usize>, text: &str) -> bool {
        let old = self.state.span;
        let before = self.state.text[range.clone()].to_string();
        self.state.text.replace_range(range.clone(), text);
        let new = Span::collapsed(ceil(&self.state.text, range.start + text.len()));
        self.state.span = new;
        self.state.preferred_x = None;
        if before == text {
            return old != new;
        }
        self.state.undo.push(Change {
            at: range.start,
            before,
            after: text.into(),
            old,
            new,
        });
        self.state.redo.clear();
        true
    }
    pub fn backspace(&mut self) -> bool {
        self.erase(true)
    }
    pub fn delete(&mut self) -> bool {
        self.erase(false)
    }
    fn erase(&mut self, back: bool) -> bool {
        if self.state.phase == InputPhase::Preedit {
            return false;
        }
        self.ime_close();
        let mut r = self.selection();
        if r.is_empty() {
            if back {
                r.start = floor(self.committed(), r.start.saturating_sub(1));
            } else {
                r.end = ceil(self.committed(), r.end.saturating_add(1));
            }
        }
        if r.is_empty() {
            return false;
        }
        self.replace(r, "")
    }
    pub fn undo(&mut self) -> bool {
        if self.state.phase == InputPhase::Preedit {
            return self.ime_cancel();
        }
        self.ime_close();
        let Some(step) = self.state.undo.pop() else {
            return false;
        };
        let ok = step.apply(&mut self.state.text, false);
        debug_assert!(ok);
        self.state.span = step.old;
        self.state.redo.push(step);
        self.state.preferred_x = None;
        true
    }
    pub fn redo(&mut self) -> bool {
        if self.state.phase == InputPhase::Preedit {
            return false;
        }
        self.ime_close();
        let Some(step) = self.state.redo.pop() else {
            return false;
        };
        let ok = step.apply(&mut self.state.text, true);
        debug_assert!(ok);
        self.state.span = step.new;
        self.state.undo.push(step);
        self.state.preferred_x = None;
        true
    }
    pub fn select_all(&mut self) -> bool {
        self.ime_close();
        self.set_span(Span {
            anchor: Mark::default(),
            focus: Mark {
                byte: self.state.text.len(),
                upstream: true,
            },
        })
    }
    fn set_span(&mut self, span: Span) -> bool {
        let changed = self.state.span != span;
        self.state.span = span;
        self.state.preferred_x = None;
        changed
    }
    pub fn set_acp_selection(&mut self, range: Range<usize>) -> bool {
        self.select_acp(range)
    }
    pub fn select_acp(&mut self, range: Range<usize>) -> bool {
        self.select_acp_directed(range, false)
    }
    pub fn select_acp_directed(&mut self, range: Range<usize>, active_at_start: bool) -> bool {
        if range.start > range.end {
            return false;
        }
        let (projected, _, composition) = self.projection();
        let Some((a, b)) = byte_at(&projected, range.start).zip(byte_at(&projected, range.end))
        else {
            return false;
        };
        if let Some(r) = composition {
            if a < r.start || b > r.end {
                return false;
            }
            let d = self.state.draft.as_mut().expect("composition exists");
            let lo = floor(&d.text, a - r.start);
            let hi = if range.is_empty() {
                lo
            } else {
                ceil(&d.text, b - r.start)
            };
            let next = Some((lo, hi));
            let directed = active_at_start && lo < hi;
            let changed = d.cursor != next || d.active_at_start != directed;
            d.cursor = next;
            d.active_at_start = directed;
            return changed;
        }
        let s = &self.state.text;
        let a = floor(s, a);
        let b = if range.is_empty() { a } else { ceil(s, b) };
        let (a, b) = if active_at_start { (b, a) } else { (a, b) };
        self.set_span(Span {
            anchor: Mark {
                byte: a,
                upstream: false,
            },
            focus: Mark {
                byte: b,
                upstream: false,
            },
        })
    }
    pub fn click(&mut self, scene: &TextScene, x: f32, y: f32, extend: bool) -> bool {
        let mut target = scene.hit_mark(x, y);
        if let Some(d) = &self.state.draft {
            let r = self.selection();
            let end = r.start + d.text.len();
            target.byte = if target.byte <= r.start {
                target.byte
            } else if target.byte < end {
                r.start
            } else {
                r.end + (target.byte - end)
            };
        }
        self.ime_close();
        target.byte = floor(self.committed(), target.byte);
        self.set_span(Span {
            anchor: if extend {
                self.state.span.anchor
            } else {
                target
            },
            focus: target,
        })
    }
    pub fn drag(&mut self, scene: &TextScene, x: f32, y: f32) -> bool {
        self.click(scene, x, y, true)
    }
    pub fn navigate(&mut self, scene: &TextScene, direction: Direction, extend: bool) -> bool {
        if self.state.phase == InputPhase::Preedit || scene.text != self.state.text {
            return false;
        }
        self.ime_close();
        let (span, x) =
            scene.move_selection(self.state.span, direction, extend, self.state.preferred_x);
        let changed = self.set_span(span);
        self.state.preferred_x = x;
        changed
    }
}
