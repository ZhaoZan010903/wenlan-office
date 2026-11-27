mod controls;
#[cfg(test)]
mod tests;
use crate::supervisor::{self, Notice, Restart, Resume};
use anyhow::Result;
use iced::{
    Element, Event, Point, Rectangle, Size, Subscription, Task,
    advanced::input_method,
    keyboard::{self, Key, key::Named},
    mouse, window,
};
use std::{io::Write, path::PathBuf};
use wenlan_app::{
    editor::{Box2, Direction, Editor, InputPhase, PaneTransform, TextEngine, TextScene},
    platform::{self, ImeEvent, PixelRect, Snapshot},
    render::Frame,
};
use wenlan_model::drawing::{ColorToken, Theme};

const DIP_PER_POINT: f64 = 96. / 72.;
const SAMPLE: &str = "在这里试写中文，或选中几个字，用微软拼音替换它们。\nWenLan · Chinese 中文 · café · Emoji 👩‍💻🌿\n\n滚动与缩放会移动输入行。拖选文本后输入，按 Ctrl+Z 撤销，再按 Ctrl+Y 重做。\n\nA long line wraps at the viewport edge. 混合排版保留字素边界，也支持用方向键逐行移动光标。\n\n结束段落。";

#[derive(Clone, Debug)]
pub(super) enum Message {
    Event(window::Id, Event),
    Viewport(Rectangle, bool),
    Dpi(f32),
    Handle(Result<isize, String>),
    Wake,
    Zoom(u16),
    Scroll(f32, f32),
    Freeze,
    Backend,
    ResetView,
}

pub(super) struct Probe {
    editor: Editor,
    engine: TextEngine,
    scene: TextScene,
    theme: Theme,
    transform: PaneTransform,
    bounds: Rectangle,
    frame: Option<Frame>,
    bitmap: Option<iced::widget::image::Handle>,
    software: bool,
    software_shell: bool,
    native: bool,
    attached: bool,
    focused: bool,
    window_focus: bool,
    mouse: Option<Point>,
    drag: bool,
    shift: bool,
    frozen: bool,
    status: String,
    trace: Option<PathBuf>,
    restored_preedit: bool,
    diagnostic: bool,
}

pub fn run(software: bool, native: bool, resume: Option<Resume>, diagnostic: bool) -> Result<()> {
    let editor = if let Some(saved) = &resume {
        Editor::restore(saved.editor.clone()).map_err(anyhow::Error::msg)?
    } else {
        Editor::new(SAMPLE)
    };
    if diagnostic && !software {
        wenlan_app::render::request_device_loss_probe();
    }
    iced::application(
        move || {
            Probe::boot(
                editor.clone(),
                software,
                native,
                resume.as_ref(),
                diagnostic,
            )
        },
        Probe::update,
        Probe::view,
    )
    .title("文澜 · 原生渲染与输入探针")
    .default_font(iced::Font::with_name("Microsoft YaHei UI"))
    .window(window::Settings {
        size: Size::new(990., 620.),
        min_size: Some(Size::new(760., 370.)),
        position: window::Position::Centered,
        ..Default::default()
    })
    .subscription(|_| {
        Subscription::batch([
            iced::event::listen_with(|event, status, id| {
                // View controls keep the current text client, including an open candidate list.
                if status == iced::event::Status::Captured
                    && matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_)))
                {
                    None
                } else {
                    Some(Message::Event(id, event))
                }
            }),
            Subscription::run(wenlan_app::wake_events).map(|()| Message::Wake),
        ])
    })
    .style(|state, _| iced::theme::Style {
        background_color: state.color(ColorToken::AppShell),
        text_color: state.color(ColorToken::Text),
    })
    .run()?;
    Ok(())
}

impl Probe {
    fn boot(
        editor: Editor,
        software: bool,
        native: bool,
        resume: Option<&Resume>,
        diagnostic: bool,
    ) -> Self {
        let mut engine = TextEngine::new();
        let scene = editor.scene(&mut engine, 810., 19.);
        let restored_preedit = editor.phase() == InputPhase::Preedit;
        Self {
            editor,
            engine,
            scene,
            theme: wenlan_app::theme(),
            transform: PaneTransform {
                scroll: resume.map_or([0.; 2], |r| r.scroll),
                zoom: resume.map_or(1., |r| r.zoom),
                ..Default::default()
            },
            bounds: Rectangle::default(),
            frame: None,
            bitmap: None,
            software,
            software_shell: software,
            native,
            attached: false,
            focused: true,
            window_focus: true,
            mouse: None,
            drag: false,
            shift: false,
            frozen: resume.is_some_and(|r| r.frozen),
            status: if restored_preedit {
                "已恢复预编辑 · Enter 确认或 Esc 取消".into()
            } else {
                String::new()
            },
            trace: std::env::var_os("WENLAN_PROBE_TRACE").map(PathBuf::from),
            restored_preedit,
            diagnostic,
        }
    }
    fn log(&self, message: impl AsRef<str>) {
        if let Some(path) = &self.trace
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
        {
            let _ = writeln!(f, "{}", message.as_ref());
        }
    }
    fn report(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.log(&e);
            self.status = e;
        }
    }
    fn checkpoint(&mut self) {
        let r = Resume {
            editor: self.editor.snapshot(),
            scroll: self.transform.scroll,
            zoom: self.transform.zoom,
            frozen: self.frozen,
        };
        self.report(supervisor::notify(Notice::State(r)).map_err(|e| e.to_string()));
    }
    fn restart(&mut self, reason: Restart) -> Task<Message> {
        self.checkpoint();
        match supervisor::notify(Notice::Restart(reason)) {
            Ok(()) => iced::exit(),
            Err(e) => {
                self.status = e.to_string();
                Task::none()
            }
        }
    }
    fn geometry(&mut self) {
        self.transform.origin = [self.bounds.x + 18., self.bounds.y + 16.];
        self.transform.frozen_inset = if self.frozen { [40., 28.] } else { [0.; 2] };
    }
    fn layout_text(&mut self) {
        self.geometry();
        let width = ((self.bounds.width - 36.) / self.transform.zoom
            - self.transform.frozen_inset[0])
            .max(160.);
        self.scene = self.editor.scene(&mut self.engine, width, 19.);
    }
    fn render(&mut self) {
        if self.bounds.width < 1. || self.bounds.height < 1. {
            return;
        }
        self.geometry();
        let [x, y] = self.transform.to_window([0., 0.]);
        let built = Frame::viewport(
            &self.scene,
            self.theme.clone(),
            [x - self.bounds.x, y - self.bounds.y],
            self.transform.zoom,
            self.bounds.width,
            self.bounds.height,
        );
        match built {
            Ok(frame) => {
                self.bitmap = None;
                if self.software {
                    let w = (self.bounds.width * self.transform.dpi).ceil().max(1.) as u32;
                    let h = (self.bounds.height * self.transform.dpi).ceil().max(1.) as u32;
                    match u16::try_from(w)
                        .ok()
                        .zip(u16::try_from(h).ok())
                        .ok_or_else(|| {
                            anyhow::anyhow!("viewport exceeds Vello's texture dimensions")
                        })
                        .and_then(|(w, h)| {
                            frame.cpu(w, h, DIP_PER_POINT * f64::from(self.transform.dpi))
                        }) {
                        Ok(bytes) => {
                            self.bitmap = Some(iced::widget::image::Handle::from_rgba(w, h, bytes))
                        }
                        Err(e) => self.status = e.to_string(),
                    }
                }
                self.frame = Some(frame);
            }
            Err(e) => {
                self.frame = None;
                self.bitmap = None;
                self.status = e.to_string();
            }
        }
        self.sync();
        if self.trace.is_some() {
            self.log(format!("frame software={} cpu_shell={} zoom={} dpi={} scroll={:?} frozen={} phase={:?} selection={:?} undo={} caret={:?} viewport={:?} status={:?}",
               self.software,self.software_shell,self.transform.zoom,self.transform.dpi,self.transform.scroll,self.frozen,self.editor.phase(),
               self.scene.utf16_selection(),self.editor.undo_depth(),self.transform.to_client_px(self.scene.caret),self.bounds,self.status));
        }
    }
    fn sync(&mut self) {
        #[cfg(windows)]
        if self.attached {
            let snap = snapshot(&self.scene, self.transform, self.bounds);
            self.report(platform::sync(snap));
        }
    }
    fn adjust_scroll(&mut self, x: f32, y: f32) {
        // Leave a last line visible, and allow either axis to be exercised on a short page.
        self.transform.scroll[0] =
            (self.transform.scroll[0] + x).clamp(0., self.scene.width.max(32.) - 32.);
        self.transform.scroll[1] =
            (self.transform.scroll[1] + y).clamp(0., self.scene.height.max(28.) - 28.);
    }
    fn caret_visible(&mut self) {
        let b = self.scene.caret;
        let [x, y] = self.transform.to_window([b.x, b.y]);
        let zoom = self.transform.zoom;
        let dx = x - x.clamp(
            self.bounds.x + 3.,
            (self.bounds.x + self.bounds.width - 4.).max(self.bounds.x + 3.),
        );
        let dy = y - y.clamp(
            self.bounds.y + 3.,
            (self.bounds.y + self.bounds.height - 4. - b.height * zoom).max(self.bounds.y + 3.),
        );
        self.adjust_scroll(dx / zoom, dy / zoom);
    }
    fn edited(&mut self) {
        // The display can fail on the first frame containing a new edit.
        self.checkpoint();
        let prior_scroll = self.transform.scroll;
        self.layout_text();
        if self.bounds.width > 0. {
            self.caret_visible();
        }
        if self.transform.scroll != prior_scroll {
            self.checkpoint();
        }
        self.render();
    }
    fn cancel(&mut self) {
        #[cfg(windows)]
        if self.attached {
            self.report(platform::cancel());
        }
        self.editor.ime_cancel();
        self.restored_preedit = false;
    }
    fn focus(&mut self, yes: bool) {
        #[cfg(windows)]
        if self.attached {
            self.report(platform::focus(yes && self.window_focus));
        }
        self.focused = yes;
        if !yes {
            self.cancel();
            self.drag = false;
        }
    }
    fn native_event(&mut self, event: input_method::Event) -> bool {
        use input_method::Event::*;
        match event {
            Opened => self.editor.ime_open(),
            Closed => self.editor.ime_close(),
            Preedit(s, r) => self.editor.ime_preedit(&s, r.map(|r| (r.start, r.end))),
            Commit(s) => {
                if self.editor.phase() == InputPhase::Closed {
                    self.editor.ime_open();
                }
                self.editor.ime_commit(&s)
            }
        }
    }
    #[cfg(windows)]
    fn drain_tsf(&mut self) -> bool {
        let mut dirty = false;
        for event in platform::drain() {
            if self.trace.is_some() {
                self.log(format!("tsf {event:?}"));
            }
            dirty |= match event {
                ImeEvent::Start { selection } => {
                    self.restored_preedit = false;
                    self.editor.native_start(selection)
                }
                ImeEvent::Preedit { text, cursor } => self.editor.native_preedit(&text, cursor),
                ImeEvent::Commit { text, selection } => {
                    self.restored_preedit = false;
                    self.editor.native_commit(&text, selection)
                }
                ImeEvent::Cancel => {
                    let changed = self.editor.native_cancel();
                    self.restored_preedit = self.editor.phase() == InputPhase::Preedit;
                    changed
                }
                ImeEvent::Selection {
                    range,
                    active_at_start,
                } => self.editor.select_acp_directed(range, active_at_start),
                ImeEvent::Trace(_) => false,
            };
        }
        dirty
    }
    fn key(&mut self, event: keyboard::Event) -> bool {
        if let keyboard::Event::ModifiersChanged(m) = event {
            self.shift = m.shift();
            return false;
        }
        let keyboard::Event::KeyPressed {
            key,
            modifiers,
            text,
            ..
        } = event
        else {
            return false;
        };
        if !self.focused || !self.window_focus {
            return false;
        }
        self.shift = modifiers.shift();
        if key == Key::Named(Named::Escape) {
            self.cancel();
            return true;
        }
        if self.restored_preedit && key == Key::Named(Named::Enter) {
            let draft = self
                .scene
                .preedit_bytes
                .clone()
                .and_then(|r| self.scene.text.get(r))
                .unwrap_or("")
                .to_owned();
            self.restored_preedit = false;
            return self.editor.ime_commit(&draft);
        }
        if modifiers.command() {
            if self.editor.phase() == InputPhase::Preedit {
                return false;
            }
            return match key.as_ref() {
                Key::Character("z" | "Z") if modifiers.shift() => self.editor.redo(),
                Key::Character("z" | "Z") => self.editor.undo(),
                Key::Character("y" | "Y") => self.editor.redo(),
                Key::Character("a" | "A") => self.editor.select_all(),
                _ => false,
            };
        }
        let direction = match key.as_ref() {
            Key::Named(Named::ArrowLeft) => Some(Direction::Left),
            Key::Named(Named::ArrowRight) => Some(Direction::Right),
            Key::Named(Named::ArrowUp) => Some(Direction::Up),
            Key::Named(Named::ArrowDown) => Some(Direction::Down),
            Key::Named(Named::Home) => Some(Direction::Home),
            Key::Named(Named::End) => Some(Direction::End),
            _ => None,
        };
        if let Some(d) = direction {
            return self.editor.navigate(&self.scene, d, modifiers.shift());
        }
        match key {
            Key::Named(Named::Backspace) => self.editor.backspace(),
            Key::Named(Named::Delete) => self.editor.delete(),
            Key::Named(Named::Enter) => self.editor.insert("\n"),
            _ => text
                .filter(|s| !s.chars().any(char::is_control))
                .is_some_and(|s| self.editor.insert(&s)),
        }
    }
}
fn physical(b: Box2) -> PixelRect {
    PixelRect {
        left: b.x.floor() as i32,
        top: b.y.floor() as i32,
        right: (b.x + b.width).ceil() as i32,
        bottom: (b.y + b.height).ceil() as i32,
    }
}
fn snapshot(scene: &TextScene, t: PaneTransform, viewport: Rectangle) -> Snapshot {
    let mut carets = Vec::new();
    let mut glyphs = Vec::new();
    for (range, caret, ink) in scene.acp_geometry() {
        carets.push((range.start, physical(t.to_client_px(caret))));
        if !range.is_empty() {
            glyphs.push((range, physical(t.to_client_px(ink))));
        }
    }
    Snapshot {
        text: scene.text.clone(),
        selection: scene.utf16_selection(),
        active_at_start: scene.active_at_start(),
        carets,
        glyphs,
        viewport: physical(Box2 {
            x: viewport.x * t.dpi,
            y: viewport.y * t.dpi,
            width: viewport.width * t.dpi,
            height: viewport.height * t.dpi,
        }),
    }
}
