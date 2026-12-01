use super::{Message, T, UiTheme};
use crate::{
    editor::{Direction, Editor, StyledRange, TextEngine, TextScene},
    platform::{ImeEvent, PixelRect, Snapshot},
};
use iced::{
    Element, Event, Fill, Point, Rectangle, Size,
    keyboard::{self, Key, key::Named},
    mouse,
    widget::{Action, canvas},
};
use std::cell::RefCell;
use unicode_segmentation::UnicodeSegmentation;
use wenlan_doc::pagination::RunStyle;
use wenlan_model::drawing::Theme;

thread_local! { static ENGINE: RefCell<TextEngine> = RefCell::new(TextEngine::new()); }
#[derive(Clone)]
pub struct Entry {
    pub editor: Editor,
    pub bounds: Rectangle,
    pub font: f32,
    pub(super) selecting: bool,
    pub(super) word: Option<WordText>,
}
#[derive(Clone)]
pub(super) struct WordText {
    pub source: String,
    pub styles: Vec<StyledRange>,
    pub typing: Option<(usize, RunStyle)>,
}
impl WordText {
    fn project(&self, text: &str) -> Vec<StyledRange> {
        if text == self.source {
            return self.styles.clone();
        }
        // Text still in a TSF composition uses the same run projection as committed input.
        let (old, new) = super::word_edit::changed_text(&self.source, text);
        let mut result = Vec::new();
        for (r, s) in self.styles.iter().take_while(|(r, _)| r.start < old.start) {
            result.push((r.start..r.end.min(old.start), s.clone()));
        }
        if !new.is_empty() {
            let style = self
                .typing
                .as_ref()
                .filter(|(byte, _)| *byte == old.start)
                .map(|(_, s)| s)
                .or_else(|| {
                    self.styles
                        .iter()
                        .find(|(r, _)| r.start <= old.start && old.start <= r.end)
                        .map(|(_, s)| s)
                });
            if let Some(s) = style {
                result.push((new.clone(), s.clone()));
            }
        }
        for (r, s) in self.styles.iter().filter(|(r, _)| r.end > old.end) {
            let shift = |p: usize| new.end + p.saturating_sub(old.end);
            result.push((shift(r.start)..shift(r.end), s.clone()));
        }
        result
    }
}
impl Entry {
    pub(super) fn inset(&self) -> (f32, f32) {
        if self.word.is_some() {
            (1., 0.)
        } else {
            (4., 2.)
        }
    }
    pub fn new(value: String, size: f32) -> Self {
        let end = value.encode_utf16().count();
        let mut editor = Editor::new(value);
        editor.select_acp(end..end);
        Self {
            editor,
            bounds: Rectangle::with_size(Size::new(170., 25.)),
            font: size,
            selecting: false,
            word: None,
        }
    }
    pub(super) fn scene(&self) -> TextScene {
        ENGINE.with(|e| {
            self.editor.styled_scene(
                &mut e.borrow_mut(),
                (self.bounds.width - self.inset().0 * 2.).max(12.),
                self.font,
                |text| {
                    self.word
                        .as_ref()
                        .map_or_else(Vec::new, |w| w.project(text))
                },
            )
        })
    }
    pub fn snapshot(&self, dpi: f32) -> Snapshot {
        let scene = self.scene();
        let r = self.bounds;
        let px = |x: f32, y: f32, w: f32, h: f32| PixelRect {
            left: (x * dpi).floor() as i32,
            top: (y * dpi).floor() as i32,
            right: ((x + w) * dpi).ceil() as i32,
            bottom: ((y + h) * dpi).ceil() as i32,
        };
        let (dx, dy) = self.inset();
        let convert =
            |b: crate::editor::Box2| px(r.x + dx + b.x, r.y + dy + b.y, b.width, b.height);
        let mut snap = Snapshot {
            text: scene.text.clone(),
            selection: scene.utf16_selection(),
            active_at_start: scene.active_at_start(),
            viewport: px(r.x, r.y, r.width, r.height),
            ..Default::default()
        };
        for (range, caret, glyph) in scene.acp_geometry() {
            snap.carets.push((range.start, convert(caret)));
            if !range.is_empty() {
                snap.glyphs.push((range, convert(glyph)));
            }
        }
        snap
    }
    pub fn ime(&mut self, e: ImeEvent) {
        match e {
            ImeEvent::Start { selection } => {
                self.editor.native_start(selection);
            }
            ImeEvent::Preedit { text, cursor } => {
                self.editor.native_preedit(&text, cursor);
            }
            ImeEvent::Commit { text, selection } => {
                self.editor.native_commit(&text, selection);
            }
            ImeEvent::Cancel => {
                self.editor.native_cancel();
            }
            ImeEvent::Selection {
                range,
                active_at_start,
            } => {
                if self.editor.phase() != crate::editor::InputPhase::Preedit {
                    self.editor.select_acp_directed(range, active_at_start);
                }
            }
            ImeEvent::Trace(_) => {}
        }
    }
    pub fn key(&mut self, event: &keyboard::Event) -> bool {
        let keyboard::Event::KeyPressed {
            key,
            modifiers,
            text,
            ..
        } = event
        else {
            return false;
        };
        if modifiers.command() {
            match key.as_ref() {
                Key::Character("a") => {
                    self.editor.select_all();
                }
                Key::Character("z") => {
                    self.editor.undo();
                }
                Key::Character("y") => {
                    self.editor.redo();
                }
                _ => return false,
            }
        } else {
            match key {
                Key::Named(Named::Backspace) => {
                    self.editor.backspace();
                }
                Key::Named(Named::Delete) => {
                    self.editor.delete();
                }
                Key::Named(
                    n @ (Named::Home
                    | Named::End
                    | Named::ArrowLeft
                    | Named::ArrowRight
                    | Named::ArrowUp
                    | Named::ArrowDown),
                ) => {
                    let dir = match n {
                        Named::Home => Direction::Home,
                        Named::End => Direction::End,
                        Named::ArrowLeft => Direction::Left,
                        Named::ArrowRight => Direction::Right,
                        Named::ArrowUp => Direction::Up,
                        _ => Direction::Down,
                    };
                    let scene = self.scene();
                    self.editor.navigate(&scene, dir, modifiers.shift());
                }
                _ => {
                    if let Some(value) = text
                        .as_ref()
                        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                    {
                        self.editor.insert(value);
                    } else {
                        return false;
                    }
                }
            }
        }
        true
    }
    pub fn point(&mut self, p: Point, extend: bool) {
        let scene = self.scene();
        let (dx, dy) = self.inset();
        self.editor.click(&scene, p.x - dx, p.y - dy, extend);
    }
    pub fn view<'a>(&'a self, ui: &'a UiTheme) -> Element<'a, Message> {
        self.field(ui, self.word.is_some())
    }
    pub(super) fn field<'a>(&'a self, ui: &'a UiTheme, document: bool) -> Element<'a, Message> {
        canvas(Field {
            entry: self,
            ui,
            document,
        })
        .width(Fill)
        .height(Fill)
        .into()
    }
}
struct Field<'a> {
    entry: &'a Entry,
    ui: &'a UiTheme,
    document: bool,
}
#[derive(Default)]
struct FieldState {
    held: bool,
    painted: RefCell<Option<PaintedEntry>>,
}
struct PaintedEntry {
    size: (u16, u16),
    scene: TextScene,
    theme: Theme,
    font: f32,
    image: iced::widget::image::Handle,
}
impl Field<'_> {
    fn rich_image(
        &self,
        state: &FieldState,
        scene: &TextScene,
        b: Rectangle,
    ) -> Option<iced::widget::image::Handle> {
        let size = (
            b.width.ceil().clamp(1., 4096.) as u16,
            b.height.ceil().clamp(1., 4096.) as u16,
        );
        let paper = UiTheme::document_model();
        if let Some(p) = state.painted.borrow().as_ref()
            && p.size == size
            && &p.theme == paper
            && p.font == self.entry.font
            && p.scene.text == scene.text
            && p.scene.styles == scene.styles
            && p.scene.width == scene.width
            && p.scene.caret == scene.caret
            && p.scene.selection == scene.selection
            && p.scene.preedit == scene.preedit
        {
            return Some(p.image.clone());
        }
        let (dx, dy) = self.entry.inset();
        let frame = crate::render::Frame::viewport(
            scene,
            paper.clone(),
            [dx, dy],
            1.,
            f32::from(size.0),
            f32::from(size.1),
        )
        .ok()?;
        let rgba = frame.cpu(size.0, size.1, 96. / 72.).ok()?;
        let image = iced::widget::image::Handle::from_rgba(size.0.into(), size.1.into(), rgba);
        *state.painted.borrow_mut() = Some(PaintedEntry {
            size,
            scene: scene.clone(),
            theme: paper.clone(),
            font: self.entry.font,
            image: image.clone(),
        });
        Some(image)
    }
}
impl canvas::Program<Message> for Field<'_> {
    type State = FieldState;
    fn update(
        &self,
        state: &mut FieldState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let msg = match event {
            Event::Window(iced::window::Event::RedrawRequested(_))
                if bounds != self.entry.bounds =>
            {
                Message::EntryBounds(bounds)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                state.held = true;
                Message::EntryPoint(p, false)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
                if state.held || self.entry.selecting =>
            {
                let p = cursor.position_from(bounds.position())?;
                // The Word document maps a drag outside the active paragraph to the
                // next paragraph. Other entry widgets keep their single-field bounds.
                let p = if self.document {
                    p
                } else {
                    Point::new(p.x.clamp(0., bounds.width), p.y.clamp(0., bounds.height))
                };
                Message::EntryPoint(p, true)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(iced::window::Event::Unfocused)
                if state.held || self.entry.selecting =>
            {
                state.held = false;
                Message::EntryReleased
            }
            _ => return None,
        };
        Some(Action::publish(msg).and_capture())
    }
    fn draw(
        &self,
        state: &FieldState,
        r: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(r, b.size());
        let scene = self.entry.scene();
        let color = |role| {
            if self.document {
                UiTheme::document_color(role)
            } else {
                self.ui.color(role)
            }
        };
        frame.fill_rectangle(Point::ORIGIN, b.size(), color(T::Paper));
        if self.entry.word.is_some()
            && let Some(image) = self.rich_image(state, &scene, b)
        {
            let visible = Size::new(b.width.min(4096.), b.height.min(4096.));
            frame.draw_image(
                Rectangle::with_size(visible),
                iced::advanced::image::Image::new(image),
            );
            return vec![frame.into_geometry()];
        }
        for s in &scene.selection {
            frame.fill_rectangle(
                Point::new(s.x + 4., s.y + 2.),
                Size::new(s.width, s.height),
                color(T::Selected),
            );
        }
        let mut acp = 0;
        for g in scene.text.graphemes(true) {
            let end = acp + g.encode_utf16().count();
            if let Some(box2) = scene.rect_for_acp(acp..end)
                && !g.chars().all(char::is_control)
            {
                frame.fill_text(canvas::Text {
                    content: g.to_owned(),
                    position: Point::new(box2.x + 4., box2.y + 2.),
                    size: self.entry.font.into(),
                    color: color(T::ImportantText),
                    ..Default::default()
                });
            }
            acp = end;
        }
        for s in &scene.preedit {
            frame.fill_rectangle(
                Point::new(s.x + 4., s.y + s.height),
                Size::new(s.width, 1.),
                color(T::Primary),
            );
        }
        frame.fill_rectangle(
            Point::new(scene.caret.x + 4., scene.caret.y + 2.),
            Size::new(1., scene.caret.height),
            color(T::ImportantText),
        );
        vec![frame.into_geometry()]
    }
}
