use super::*;
use iced::keyboard::{Key, key::Named};
impl Shell {
    pub(super) fn reframe(&mut self) -> Result<()> {
        let Some(i) = self.index(self.active) else {
            return Ok(());
        };
        let Body::Writing(w) = &mut self.tabs[i].body else {
            self.frame = None;
            self.bitmap = None;
            return Ok(());
        };
        let r = self.region;
        if r.width <= 1. || r.height <= 1. {
            return Ok(());
        }
        let f = w.frame(r.width, r.height, &self.ui.model)?;
        self.bitmap = if self.cpu {
            let width = (r.width * self.dpi).ceil().clamp(1., 65535.) as u16;
            let height = (r.height * self.dpi).ceil().clamp(1., 65535.) as u16;
            let rgba = f.cpu(width, height, f64::from(self.dpi))?;
            Some(iced::widget::image::Handle::from_rgba(
                u32::from(width),
                u32::from(height),
                rgba,
            ))
        } else {
            None
        };
        self.frame = Some(f);
        self.sync_input()
    }
    pub(super) fn sync_input(&mut self) -> Result<()> {
        if !self.text_focus || !self.window_focus {
            return Ok(());
        }
        if let Some(i) = self.index(self.active)
            && let Body::Writing(w) = &self.tabs[i].body
        {
            if !self.composing || self.ime.is_none() {
                self.ime = Some(w.input_window()?)
            }
            #[cfg(windows)]
            if self.attached
                && let Some(ctx) = &self.ime
            {
                platform::sync(w.snapshot(ctx, self.region, self.dpi))
                    .map_err(anyhow::Error::msg)?;
            }
        }
        Ok(())
    }
    pub(super) fn cancel_composition(&mut self) -> Result<()> {
        #[cfg(windows)]
        if self.attached && self.composing {
            platform::cancel().map_err(anyhow::Error::msg)?;
            let _ = platform::drain();
        }
        self.composing = false;
        self.ime = None;
        if let Some(w) = self.writer() {
            w.set_preedit(None);
        }
        Ok(())
    }
    pub(super) fn focus(&mut self, on: bool) -> Result<()> {
        if !on {
            self.cancel_composition()?;
            self.dragging = false;
        }
        self.text_focus = on;
        #[cfg(windows)]
        if self.attached {
            platform::focus(on && self.window_focus).map_err(anyhow::Error::msg)?;
        }
        self.sync_input()
    }
    pub(super) fn drain_input(&mut self) -> Result<()> {
        #[cfg(windows)]
        {
            let events = platform::drain();
            if events.is_empty() {
                return Ok(());
            }
            let mut changed = false;
            for e in events {
                if !self.text_focus || !self.window_focus || !self.writer_present() {
                    continue;
                }
                if self.ime.is_none() {
                    self.ime = Some(self.writer().unwrap().input_window()?)
                }
                let ctx = self.ime.clone().context("输入会话已结束")?;
                if std::env::var_os("WENLAN_PROBE_MICROSOFT_PINYIN").is_some()
                    && let Some(path) = std::env::var_os("WENLAN_STEP6_IME_TRACE")
                {
                    use std::io::Write;
                    let name = match &e {
                        platform::ImeEvent::Start { .. } => "Start",
                        platform::ImeEvent::Commit { .. } => "Commit",
                        platform::ImeEvent::Preedit { .. } => "Preedit",
                        platform::ImeEvent::Cancel => "Cancel",
                        platform::ImeEvent::Selection { .. } => "Selection",
                        platform::ImeEvent::Trace(_) => "Trace",
                    };
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(path)
                    {
                        let selection = match &e {
                            platform::ImeEvent::Start { selection }
                            | platform::ImeEvent::Commit { selection, .. } => Some(selection),
                            _ => None,
                        };
                        if let Some(range) = selection {
                            let _ = writeln!(
                                f,
                                "tab={} acp={}..{} {name}",
                                self.active, range.start, range.end
                            );
                        } else {
                            let _ = writeln!(f, "tab={} {name}", self.active);
                        }
                    }
                }
                match e {
                    platform::ImeEvent::Start { selection } => {
                        self.writer().unwrap().ime_select(&ctx, selection, false)?;
                        self.composing = true;
                        changed = true
                    }
                    platform::ImeEvent::Preedit { text, cursor } => {
                        self.writer().unwrap().set_preedit(Some((text, cursor)));
                        self.composing = true;
                        changed = true
                    }
                    platform::ImeEvent::Commit { text, selection } => {
                        let w = self.writer().unwrap();
                        w.set_preedit(None);
                        w.apply_ime(&ctx, selection, &text)?;
                        self.composing = false;
                        self.ime = None;
                        changed = true
                    }
                    platform::ImeEvent::Cancel => {
                        self.writer().unwrap().set_preedit(None);
                        self.composing = false;
                        self.ime = None;
                        changed = true
                    }
                    platform::ImeEvent::Selection { .. } if self.composing => {
                        // The TSF selection indexes transient preedit text until commit.
                    }
                    platform::ImeEvent::Selection {
                        range,
                        active_at_start,
                    } => {
                        self.writer()
                            .unwrap()
                            .ime_select(&ctx, range, active_at_start)?;
                        changed = true
                    }
                    platform::ImeEvent::Trace(_) => {}
                }
            }
            if changed {
                self.reframe()?
            }
        }
        Ok(())
    }
    pub(super) fn event(
        &mut self,
        id: window::Id,
        e: Event,
        status: iced::event::Status,
    ) -> Result<Task<Msg>> {
        match e {
            Event::Window(window::Event::Opened { size, .. }) => {
                self.width = size.width;
                self.height = size.height;
                self.window = Some(id);
                let handle = window::run(id, |h| {
                    use raw_window_handle::RawWindowHandle;
                    match h.window_handle().map_err(|e| e.to_string())?.as_raw() {
                        RawWindowHandle::Win32(w) => Ok(w.hwnd.get()),
                        _ => Err("无 Windows 句柄".into()),
                    }
                })
                .map(Msg::Handle);
                return Ok(Task::batch([
                    handle,
                    window::scale_factor(id).map(Msg::Dpi),
                ]));
            }
            Event::Window(window::Event::CloseRequested) => return self.exit_request(),
            Event::Window(window::Event::Resized(s)) => {
                self.width = s.width;
                self.height = s.height;
            }
            Event::Window(window::Event::Rescaled(d)) => {
                self.dpi = d;
                self.reframe()?;
                if matches!(self.tab().body, Body::Pdf(_)) {
                    return self.pdf_msg(self.active, PdfMessage::ScaleFactor(f64::from(d)));
                }
            }
            Event::Window(window::Event::Moved(_)) =>
            {
                #[cfg(windows)]
                if self.attached {
                    platform::layout_changed().map_err(anyhow::Error::msg)?
                }
            }
            Event::Window(window::Event::Focused) => {
                self.window_focus = true;
                self.focus(self.text_focus)?
            }
            Event::Window(window::Event::Unfocused) => {
                self.window_focus = false;
                let was = self.text_focus;
                self.focus(false)?;
                self.text_focus = was;
                self.shift = false;
                self.reframe()?
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                self.mouse = Some(position);
                let r = self.region;
                if self
                    .writer()
                    .is_some_and(|w| w.hover_fence(position.x - r.x, position.y - r.y))
                {
                    self.reframe()?;
                }
                if self.dragging && self.text_focus {
                    let r = self.region;
                    if let Some(w) = self.writer() {
                        w.hit(position.x - r.x, position.y - r.y, true)?;
                    }
                    self.reframe()?
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = self.mouse
                    && let Some(dir) = resize_edge(p, Size::new(self.width, self.height))
                {
                    return Ok(window::drag_resize(id, dir));
                }
                if !self.menu
                    && self.modal.is_none()
                    && self.editor_menu.is_none()
                    && self.mouse.is_some_and(|p| self.region.contains(p))
                    && self.writer_present()
                    && status != iced::event::Status::Captured
                {
                    self.cancel_composition()?;
                    self.focus(true)?;
                    self.ribbon = None;
                    let p = self.mouse.unwrap();
                    let r = self.region;
                    let shift = self.shift;
                    let effect =
                        self.writer()
                            .unwrap()
                            .pointer_down(p.x - r.x, p.y - r.y, shift)?;
                    if matches!(effect, writing::Effect::FocusLanguage) {
                        self.dragging = false;
                        return self.writing_effect(self.active, effect);
                    }
                    self.dragging = true;
                    return Ok(Task::batch([
                        iced::widget::operation::focus("wenlan-writing-surface"),
                        self.writing_effect(self.active, effect)?,
                    ]));
                } else if self.text_focus {
                    self.focus(false)?;
                    self.reframe()?
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => self.dragging = false,
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if self.writer_present()
                    && self.modal.is_none()
                    && self.editor_menu.is_none()
                    && self.mouse.is_some_and(|p| self.region.contains(p)) =>
            {
                let (x, y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 3., y * 3.),
                    mouse::ScrollDelta::Pixels { x, y } => (x / 14., y / 14.),
                };
                let shift = self.shift;
                let w = self.writer().unwrap();
                if shift || x.abs() > y.abs() {
                    w.scroll_horizontal(-if shift { y } else { x }.round() as i32)
                } else {
                    w.scroll(-y.round() as i32)
                }
                self.reframe()?
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => self.shift = m.shift(),
            Event::Keyboard(
                ref k @ keyboard::Event::KeyPressed {
                    ref key, modifiers, ..
                },
            ) => {
                self.shift = modifiers.shift();
                if self.editor_menu.is_some() {
                    if key == &Key::Named(Named::Escape) {
                        return self.dispatch(Msg::EditorMenu(None));
                    }
                    return Ok(Task::none());
                }
                if self.menu || self.modal.is_some() {
                    if key == &Key::Named(Named::Escape) {
                        return self.dispatch(Msg::Cancel);
                    }
                    return Ok(Task::none());
                }
                if self.composing && self.text_focus {
                    if key == &Key::Named(Named::Escape) {
                        self.cancel_composition()?;
                        self.reframe()?
                    }
                    return Ok(Task::none());
                }
                if let Some(c) = commands::shortcut(key, modifiers) {
                    if let Body::Pdf(p) = &self.tab().body
                        && let Some(m) = match c {
                            Command::Copy => Some(PdfMessage::CopySelection),
                            Command::Undo => Some(PdfMessage::Undo),
                            Command::Redo => Some(PdfMessage::Redo),
                            _ => None,
                        }
                    {
                        let id = self.active;
                        return Ok(if status == iced::event::Status::Captured {
                            Task::none()
                        } else {
                            p.keyboard_command(m).map(move |m| Msg::Pdf(id, m))
                        });
                    }
                    let local_text = matches!(
                        c,
                        Command::Copy
                            | Command::Paste
                            | Command::Cut
                            | Command::Undo
                            | Command::Redo
                    );
                    if !(local_text
                        && !self.text_focus
                        && (self.writer_present() || status == iced::event::Status::Captured))
                    {
                        return self.command(c);
                    }
                }
                if let Some(pos) = self.ribbon {
                    let cmds = [
                        Command::Open,
                        Command::New,
                        Command::Search,
                        Command::Save,
                        Command::SaveAs,
                    ];
                    match key.as_ref() {
                        Key::Named(Named::ArrowRight) => self.ribbon = Some((pos + 1) % cmds.len()),
                        Key::Named(Named::ArrowLeft) => {
                            self.ribbon = Some((pos + cmds.len() - 1) % cmds.len())
                        }
                        Key::Named(Named::Home) => self.ribbon = Some(0),
                        Key::Named(Named::End) => self.ribbon = Some(cmds.len() - 1),
                        Key::Named(Named::Enter) => {
                            self.ribbon = None;
                            return self.command(cmds[pos]);
                        }
                        Key::Named(Named::Escape) => {
                            self.ribbon = None;
                            self.focus(self.writer_present())?
                        }
                        _ => {}
                    }
                    return Ok(Task::none());
                }
                if self.text_focus && self.window_focus && status != iced::event::Status::Captured {
                    if let Some(w) = self.writer() {
                        let e = w.keyboard(k)?;
                        if matches!(key, Key::Named(Named::Home | Named::ArrowRight))
                            && std::env::var_os("WENLAN_PROBE_MICROSOFT_PINYIN").is_some()
                            && let Some(path) = std::env::var_os("WENLAN_STEP6_IME_TRACE")
                            && let Ok(mut file) = std::fs::OpenOptions::new()
                                .create(true)
                                .append(true)
                                .open(path)
                        {
                            use std::io::Write;
                            let selection = w.input_window()?;
                            let _ = writeln!(
                                file,
                                "key={key:?} shift={} anchor={} head={}",
                                modifiers.shift(),
                                selection.anchor,
                                selection.head
                            );
                        }
                        return self.writing_effect(self.active, e);
                    }
                }
            }
            _ => {}
        }
        Ok(Task::none())
    }
}
fn resize_edge(p: Point, size: Size) -> Option<window::Direction> {
    use window::Direction::*;
    let left = p.x < 4.;
    let top = p.y < 4.;
    let right = p.x >= size.width - 4.;
    let bottom = p.y >= size.height - 4.;
    match (left, top, right, bottom) {
        (true, true, _, _) => Some(NorthWest),
        (true, _, _, true) => Some(SouthWest),
        (_, true, true, _) => Some(NorthEast),
        (_, _, true, true) => Some(SouthEast),
        (true, _, _, _) => Some(West),
        (_, true, _, _) => Some(North),
        (_, _, true, _) => Some(East),
        (_, _, _, true) => Some(South),
        _ => None,
    }
}
