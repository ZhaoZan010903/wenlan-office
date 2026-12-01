use super::*;
use iced::keyboard::{Key, key::Named};
impl Shell {
    pub(super) fn reframe(&mut self) -> Result<()> {
        let Some(i) = self.index(self.active) else {
            return Ok(());
        };
        let motion = self.motion_enabled();
        let Body::Writing(w) = &mut self.tabs[i].body else {
            self.frame = None;
            self.bitmap = None;
            return Ok(());
        };
        let r = self.region;
        if r.width <= 1. || r.height <= 1. {
            return Ok(());
        }
        w.motion_enabled = motion;
        w.caret_blink = motion && self.window_focus && self.text_focus;
        let f = w.frame(r.width, r.height, &self.ui.model)?;
        let remaining = w.animation_remaining_ms();
        if remaining > 0 {
            self.desktop.animate_for(remaining);
        }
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
        #[cfg(windows)]
        if let Body::Office(p) = &self.tab().body
            && self.attached
            && let Some(snap) = p.snapshot(self.dpi)
        {
            platform::sync(snap).map_err(anyhow::Error::msg)?;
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
        if self.composing
            && let Some(i) = self.index(self.active)
            && let Body::Office(p) = &mut self.tabs[i].body
        {
            p.ime(platform::ImeEvent::Cancel);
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
                if !self.text_focus || !self.window_focus {
                    continue;
                }
                let Some(i) = self.index(self.active) else {
                    continue;
                };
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
                if let Body::Office(p) = &mut self.tabs[i].body {
                    self.composing = matches!(
                        &e,
                        platform::ImeEvent::Start { .. } | platform::ImeEvent::Preedit { .. }
                    ) || (self.composing
                        && matches!(
                            &e,
                            platform::ImeEvent::Selection { .. } | platform::ImeEvent::Trace(_)
                        ));
                    p.ime(e);
                    changed = true;
                    continue;
                }
                let Some(Tab {
                    body: Body::Writing(w),
                    ..
                }) = self.tabs.get_mut(i)
                else {
                    continue;
                };
                if self.ime.is_none() {
                    self.ime = Some(w.input_window()?)
                }
                let ctx = self.ime.clone().context("输入会话已结束")?;
                match e {
                    platform::ImeEvent::Start { selection } => {
                        w.ime_select(&ctx, selection, false)?;
                        self.composing = true;
                        changed = true
                    }
                    platform::ImeEvent::Preedit { text, cursor } => {
                        w.set_preedit(Some((text, cursor)));
                        self.composing = true;
                        changed = true
                    }
                    platform::ImeEvent::Commit { text, selection } => {
                        w.set_preedit(None);
                        w.apply_ime(&ctx, selection, &text)?;
                        self.composing = false;
                        self.ime = None;
                        changed = true
                    }
                    platform::ImeEvent::Cancel => {
                        w.set_preedit(None);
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
                        w.ime_select(&ctx, range, active_at_start)?;
                        changed = true
                    }
                    platform::ImeEvent::Trace(_) => {}
                }
            }
            if changed {
                self.reframe()?;
                self.sync_input()?;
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
            Event::Window(window::Event::Opened { size, position }) => {
                self.width = size.width;
                self.height = size.height;
                self.window = Some(id);
                if let Some(p) = position {
                    self.desktop.position = Some([p.x, p.y]);
                }
                self.desktop.normal_size = Some([size.width, size.height]);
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
                if !self.narrow_review()
                    && matches!(&self.tab().body,Body::Office(p) if p.ribbon.menu==Some(wenlan_app::office::RibbonMenu::ReviewMore))
                {
                    let i = self.index(self.active).context("文档已关闭")?;
                    if let Body::Office(p) = &mut self.tabs[i].body {
                        p.ribbon.menu = None;
                    }
                    self.focus(matches!(&self.tab().body, Body::Office(p) if p.has_entry()))?;
                }
                if !platform::caption_state().maximized && s.width >= 510. && s.height >= 390. {
                    self.desktop.normal_size = Some([s.width, s.height]);
                }
            }
            Event::Window(window::Event::Rescaled(d)) => {
                self.dpi = d;
                self.reframe()?;
                if matches!(self.tab().body, Body::Pdf(_)) {
                    return self.pdf_msg(self.active, PdfMessage::ScaleFactor(f64::from(d)));
                }
            }
            Event::Window(window::Event::Moved(p)) => {
                if !platform::caption_state().maximized && p.x > -32000. && p.y > -32000. {
                    self.desktop.position = Some([p.x, p.y]);
                }
                #[cfg(windows)]
                if self.attached {
                    platform::layout_changed().map_err(anyhow::Error::msg)?
                }
            }
            Event::Window(window::Event::Focused) => {
                self.window_focus = true;
                self.focus(self.text_focus)?
            }
            Event::Window(window::Event::FileHovered(_)) => {
                self.desktop.dropped = true;
            }
            Event::Window(window::Event::FilesHoveredLeft) => {
                self.desktop.dropped = false;
            }
            Event::Window(window::Event::FileDropped(path)) => {
                self.desktop.dropped = false;
                if path.is_file() {
                    return self.drop_file(path);
                }
                if path.is_dir() {
                    return self.browse_place(&path, center::FolderPlace::Picked);
                }
            }
            Event::Window(window::Event::Unfocused) => {
                self.desktop.end_drag();
                self.desktop.dropped = false;
                self.window_focus = false;
                let was = self.text_focus;
                self.focus(false)?;
                self.text_focus = was;
                self.shift = false;
                self.reframe()?
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                self.mouse = Some(position);
                if self.desktop.drag_to(position.x, self.width) {
                    return Ok(Task::none());
                }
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
                #[cfg(not(windows))]
                if let Some(p) = self.mouse
                    && let Some(dir) = resize_edge(p, Size::new(self.width, self.height))
                {
                    return Ok(window::drag_resize(id, dir));
                }
                if !self.menu
                    && self.interactions.menu.is_none()
                    && self.modal.is_none()
                    && self.editor_menu.is_none()
                    && let Some(p) = self.mouse.filter(|p| self.region.contains(*p))
                    && self.writer_present()
                    && status != iced::event::Status::Captured
                {
                    self.cancel_composition()?;
                    self.focus(true)?;
                    self.ribbon = None;

                    let r = self.region;
                    let shift = self.shift;
                    let Some(w) = self.writer() else {
                        return Ok(Task::none());
                    };
                    let effect = w.pointer_down(p.x - r.x, p.y - r.y, shift)?;
                    if matches!(effect, writing::Effect::FocusLanguage) {
                        self.dragging = false;
                        return self.writing_effect(self.active, effect);
                    }
                    self.dragging = true;
                    return Ok(Task::batch([
                        iced::widget::operation::focus("wenlan-writing-surface"),
                        self.writing_effect(self.active, effect)?,
                    ]));
                } else if self.text_focus
                    && !self.composing
                    && status != iced::event::Status::Captured
                {
                    self.focus(false)?;
                    self.reframe()?
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if self.dragging && self.interactions.menu.is_none() {
                    self.interactions.selection_anchor = self.mouse.map(|p| (self.active, p));
                }
                self.dragging = false;
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if self.writer_present()
                    && status != iced::event::Status::Captured
                    && self.interactions.menu.is_none()
                    && self.modal.is_none()
                    && self.editor_menu.is_none()
                    && self.mouse.is_some_and(|p| self.region.contains(p)) =>
            {
                let (x, y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 3., y * 3.),
                    mouse::ScrollDelta::Pixels { x, y } => (x / 14., y / 14.),
                };
                let shift = self.shift;
                let Some(w) = self.writer() else {
                    return Ok(Task::none());
                };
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
                if self.interactions.menu.is_some() {
                    return self.context_key(key, modifiers);
                }
                if self.editor_menu.is_some() {
                    if let Some(task) = self.overlay_key(key, modifiers)? {
                        return Ok(task);
                    }
                    if key == &Key::Named(Named::Escape) {
                        return self.dispatch(Msg::EditorMenu(None));
                    }
                    return Ok(Task::none());
                }
                if self.menu || self.modal.is_some() {
                    if let Some(task) = self.overlay_key(key, modifiers)? {
                        return Ok(task);
                    }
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
                if status != iced::event::Status::Captured
                    && let Some(action) = self.review_access_key(key)
                {
                    return self.dispatch(action);
                }
                if let Body::Office(p) = &self.tab().body
                    && let Some(menu) = p.ribbon.menu
                {
                    use wenlan_app::office::{Message as O, RibbonEvent as R, RibbonMenu};
                    if status == iced::event::Status::Captured {
                        return Ok(Task::none());
                    }
                    let event = match key.as_ref() {
                        Key::Named(Named::Escape) => Some(R::Close),
                        Key::Named(Named::ArrowLeft) => Some(R::Move(-1, 0)),
                        Key::Named(Named::ArrowRight) => Some(R::Move(1, 0)),
                        Key::Named(Named::ArrowUp) => Some(R::Move(0, -1)),
                        Key::Named(Named::ArrowDown) => Some(R::Move(0, 1)),
                        Key::Named(Named::Enter)
                            if matches!(
                                menu,
                                RibbonMenu::Font | RibbonMenu::Fill | RibbonMenu::SlideBackground
                            ) =>
                        {
                            Some(R::ApplyFocused)
                        }
                        _ => None,
                    };
                    return if let Some(e) = event {
                        self.office_action(self.active, O::Ribbon(e))
                    } else {
                        Ok(Task::none())
                    };
                }
                if key == &Key::Named(Named::F1) && !modifiers.alt() {
                    return self.command(if modifiers.command() {
                        Command::Collapse
                    } else {
                        Command::Shortcuts
                    });
                }
                if let Body::Office(p) = &self.tab().body
                    && let Some(m) = p.key_message(k)
                    && (status != iced::event::Status::Captured
                        || p.finding() && matches!(m, wenlan_app::office::Message::Find(_)))
                {
                    return self.office_action(self.active, m);
                }
                if let Some(c) = commands::shortcut(self.scope(), key, modifiers) {
                    if status == iced::event::Status::Captured
                        && matches!(
                            c,
                            Command::OpenRow
                                | Command::Recycle
                                | Command::Up
                                | Command::SelectRow(_)
                                | Command::PdfUnderline
                                | Command::PdfStrike
                                | Command::PastePlain
                        )
                    {
                        return Ok(Task::none());
                    }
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
                            if let Some(cmd) = cmds.get(pos) {
                                return self.command(*cmd);
                            }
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
#[cfg(not(windows))]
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
