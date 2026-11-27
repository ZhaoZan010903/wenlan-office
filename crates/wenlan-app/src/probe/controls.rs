use super::*;
use crate::viewport::Viewport;
use iced::{
    Alignment, Border, Color, ContentFit, Fill, Shadow, Vector,
    widget::{Shader, Space, button, column, container, image, row, text},
};
use wenlan_model::drawing::ColorToken as T;

impl Probe {
    pub(super) fn color(&self, t: T) -> Color {
        let c = self.theme.color(t);
        Color::from_rgba8(c.r, c.g, c.b, f32::from(c.a) / 255.)
    }
    fn control(&self, label: &'static str, msg: Message, active: bool) -> Element<'_, Message> {
        button(text(label).size(14))
            .padding([6, 10])
            .style(move |_, status| {
                let (bg, fg, edge) = match (active, status) {
                    (true, button::Status::Hovered) => {
                        (T::Interaction, T::OnInteraction, T::Interaction)
                    }
                    (true, _) => (T::Primary, T::OnPrimary, T::Focus),
                    (_, button::Status::Hovered | button::Status::Pressed) => {
                        (T::Hover, T::Text, T::StrongBorder)
                    }
                    _ => (T::Card, T::ImportantText, T::Border),
                };
                button::Style {
                    background: Some(self.color(bg).into()),
                    text_color: self.color(fg),
                    border: Border {
                        color: self.color(edge),
                        width: 1.,
                        radius: 5.into(),
                    },
                    ..Default::default()
                }
            })
            .on_press(msg)
            .into()
    }
    pub(super) fn view(&self) -> Element<'_, Message> {
        let heading = row![
            text("文澜").size(27).color(self.color(T::Text)),
            text("原生渲染与输入探针")
                .size(18)
                .color(self.color(T::ImportantText)),
            Space::new().width(Fill),
            self.control(
                if self.software {
                    "CPU 软件 · 切换 GPU"
                } else {
                    "GPU 混合 · 切换 CPU"
                },
                Message::Backend,
                true
            ),
        ]
        .align_y(Alignment::Center)
        .spacing(14);
        let mut controls = row![text("缩放").size(14).color(self.color(T::SecondaryText))]
            .align_y(Alignment::Center)
            .spacing(6);
        for (pct, label) in [(100, "100%"), (125, "125%"), (150, "150%"), (200, "200%")] {
            controls = controls.push(self.control(
                label,
                Message::Zoom(pct),
                (self.transform.zoom * 100.).round() as u16 == pct,
            ));
        }
        controls = controls
            .push(Space::new().width(6))
            .push(self.control("冻结偏移", Message::Freeze, self.frozen))
            .push(Space::new().width(Fill));
        for (label, x, y) in [
            ("←", -24., 0.),
            ("→", 24., 0.),
            ("↑", 0., -24.),
            ("↓", 0., 24.),
        ] {
            controls = controls.push(self.control(label, Message::Scroll(x, y), false));
        }
        controls = controls.push(self.control("复位", Message::ResetView, false));
        let content: Element<'_, Message> = if self.software
            && let Some(bitmap) = &self.bitmap
        {
            image(bitmap.clone())
                .content_fit(ContentFit::Fill)
                .width(Fill)
                .height(Fill)
                .into()
        } else if !self.software
            && let Some(frame) = &self.frame
        {
            Shader::new(frame.primitive(DIP_PER_POINT))
                .width(Fill)
                .height(Fill)
                .into()
        } else {
            Space::new().width(Fill).height(Fill).into()
        };
        let caret = self.scene.caret;
        let [x, y] = self.transform.to_window([caret.x, caret.y]);
        let native_caret =
            (self.native && self.focused && self.window_focus).then_some(Rectangle {
                x,
                y,
                width: caret.width * self.transform.zoom,
                height: caret.height * self.transform.zoom,
            });
        let viewport: Element<'_, Message> = Element::new(Viewport {
            content,
            bounds: self.bounds,
            native_caret,
            software_shell: self.software_shell,
        });
        let card = container(viewport)
            .width(Fill)
            .height(Fill)
            .padding(2)
            .style(|_| container::Style {
                background: Some(self.color(T::Card).into()),
                text_color: Some(self.color(T::Text)),
                border: Border {
                    color: self.color(T::Border),
                    width: 1.,
                    radius: 7.into(),
                },
                shadow: Shadow {
                    color: self.color(T::Shadow),
                    offset: Vector::new(0., 2.),
                    blur_radius: 6.,
                },
                ..Default::default()
            });
        let phase = match self.editor.phase() {
            InputPhase::Preedit => "组合中",
            InputPhase::Opened => "已开启",
            InputPhase::Committed => "已确认",
            InputPhase::Closed => "就绪",
        };
        let host = if self.native {
            "iced / winit"
        } else if self.attached {
            "Windows TSF"
        } else {
            "TSF 未连接"
        };
        let compositor = if self.software_shell {
            "整窗软件"
        } else {
            "wgpu 合成"
        };
        let info = format!(
            "{host} · {phase}    {compositor}    偏移 {:.0}, {:.0}    DPI {:.0}%    撤销 {}",
            self.transform.scroll[0],
            self.transform.scroll[1],
            self.transform.dpi * 100.,
            self.editor.undo_depth()
        );
        let footer = row![
            text(info).size(13).color(self.color(T::SecondaryText)),
            Space::new().width(Fill),
            text(if self.status.is_empty() {
                "Shift + 滚轮横移"
            } else {
                self.status.as_str()
            })
            .size(13)
            .color(self.color(T::ImportantText))
        ]
        .spacing(8);
        container(column![heading, controls, card, footer].spacing(14))
            .width(Fill)
            .height(Fill)
            .padding(20)
            .into()
    }
}

impl Probe {
    pub(super) fn update(&mut self, msg: Message) -> Task<Message> {
        #[cfg(windows)]
        if self.attached && self.drain_tsf() {
            self.edited();
        }
        if let Some(reason) = wenlan_app::render::take_device_loss() {
            self.log(format!("device lost {reason}"));
            return self.restart(Restart::DeviceLost);
        }
        if !self.software
            && let Some(e) = self.frame.as_ref().and_then(Frame::graphics_error)
        {
            self.log(format!("graphics fallback {e}"));
            self.status = e;
            return self.restart(Restart::Software);
        }
        match msg {
            Message::Wake => {
                if self.diagnostic && !self.software && wenlan_app::render::destroy_probe_device() {
                    self.log("diagnostic: destroyed active iced compositor device");
                    self.report(
                        supervisor::notify(Notice::DeviceDestroyed).map_err(|e| e.to_string()),
                    );
                    // Drain the driver loss notification before iced can request another frame.
                    if let Some(detail) = wenlan_app::render::take_device_loss() {
                        self.log(format!("diagnostic: device_lost_callback {detail}"));
                        return self.restart(Restart::DeviceLost);
                    }
                }
            }
            Message::Viewport(bounds, cpu) => {
                self.bounds = bounds;
                self.software_shell = cpu;
                if cpu {
                    self.software = true;
                }
                self.layout_text();
                self.render();
                self.checkpoint();
                if self.diagnostic && cpu && self.bitmap.is_some() {
                    self.log(
                        "diagnostic: rendered restored composition on the software compositor",
                    );
                    self.report(
                        supervisor::notify(Notice::SoftwareRestored).map_err(|e| e.to_string()),
                    );
                    return iced::exit();
                }
            }
            Message::Dpi(dpi) => {
                self.transform.dpi = dpi;
                self.render();
            }
            Message::Zoom(value) => {
                self.transform.zoom = f32::from(value) / 100.;
                self.edited();
            }
            Message::Scroll(x, y) => {
                self.adjust_scroll(x, y);
                self.render();
                self.checkpoint();
            }
            Message::Freeze => {
                self.frozen = !self.frozen;
                self.edited();
            }
            Message::ResetView => {
                self.transform.scroll = [0.; 2];
                self.transform.zoom = 1.;
                self.frozen = false;
                self.edited();
            }
            Message::Backend => {
                if self.software_shell {
                    return self.restart(Restart::Gpu);
                }
                self.software = !self.software;
                self.status.clear();
                self.render();
            }
            Message::Handle(result) => {
                #[cfg(windows)]
                if !self.native {
                    match result.and_then(platform::attach) {
                        Ok(()) => {
                            self.attached = true;
                            self.report(platform::focus(self.focused && self.window_focus));
                            self.log(format!("host TSF {:?}", platform::profile_description()));
                            self.sync();
                        }
                        Err(e) => self.report(Err(e)),
                    }
                } else if std::env::var_os("WENLAN_PROBE_MICROSOFT_PINYIN").as_deref()
                    == Some(std::ffi::OsStr::new("1"))
                {
                    self.report(platform::use_test_pinyin());
                    self.log(format!("host iced {:?}", platform::profile_description()));
                }
                #[cfg(not(windows))]
                let _ = result;
            }
            Message::Event(id, event) => match event {
                Event::Window(window::Event::Opened { .. }) => {
                    return Task::batch([
                        window::scale_factor(id).map(Message::Dpi),
                        window::run(id, |handle| {
                            use raw_window_handle::RawWindowHandle;
                            match handle.window_handle().map_err(|e| e.to_string())?.as_raw() {
                                RawWindowHandle::Win32(h) => Ok(h.hwnd.get()),
                                _ => Err("no HWND".into()),
                            }
                        })
                        .map(Message::Handle),
                    ]);
                }
                Event::Window(window::Event::Rescaled(dpi)) => {
                    self.transform.dpi = dpi;
                    self.render();
                }
                Event::Window(window::Event::Moved(_)) =>
                {
                    #[cfg(windows)]
                    if self.attached {
                        self.report(platform::layout_changed());
                    }
                }
                Event::Window(window::Event::Unfocused) => {
                    self.window_focus = false;
                    let remembered = self.focused;
                    self.focus(false);
                    self.focused = remembered;
                    self.shift = false;
                    self.edited();
                }
                Event::Window(window::Event::Focused) => {
                    self.window_focus = true;
                    self.focus(self.focused);
                }
                Event::Mouse(mouse::Event::CursorMoved { position: p }) => {
                    self.mouse = Some(p);
                    if self.drag {
                        let [x, y] = self.transform.from_window([p.x, p.y]);
                        if self.editor.drag(&self.scene, x, y) {
                            self.edited();
                        }
                    }
                }
                Event::Mouse(mouse::Event::CursorLeft) => self.mouse = None,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    if let Some(p) = self.mouse
                        && self.bounds.contains(p)
                    {
                        let [x, y] = self.transform.from_window([p.x, p.y]);
                        self.focus(true);
                        #[cfg(windows)]
                        if self.attached {
                            self.report(platform::cancel());
                        }
                        self.editor.click(&self.scene, x, y, self.shift);
                        self.restored_preedit = false;
                        self.drag = true;
                        self.edited();
                    } else {
                        // Toolbar transformations keep the editor as the keyboard target.
                        self.cancel();
                        self.edited();
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    self.drag = false
                }
                Event::Mouse(mouse::Event::WheelScrolled { delta })
                    if self.mouse.is_some_and(|p| self.bounds.contains(p)) =>
                {
                    let (x, y) = match delta {
                        mouse::ScrollDelta::Lines { x, y } => (x * 28., y * 28.),
                        mouse::ScrollDelta::Pixels { x, y } => (x, y),
                    };
                    let zoom = self.transform.zoom;
                    if self.shift {
                        self.adjust_scroll(-(x + y) / zoom, 0.)
                    } else {
                        self.adjust_scroll(-x / zoom, -y / zoom)
                    }
                    self.render();
                    self.checkpoint();
                }
                Event::Keyboard(key) => {
                    if self.key(key) {
                        self.edited();
                    }
                }
                Event::InputMethod(e) if self.native && self.focused => {
                    self.log(format!("iced IME {e:?}"));
                    if self.native_event(e) {
                        self.edited();
                    }
                }
                _ => {}
            },
        }
        Task::none()
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        #[cfg(windows)]
        platform::detach();
    }
}
