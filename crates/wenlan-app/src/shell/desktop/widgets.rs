use super::*;
use iced::{
    Alignment, Fill,
    widget::{self, Space, column, container, row},
};
impl Shell {
    pub(crate) fn divider(&self, pane: Pane) -> Element<'_, Msg> {
        let d = &self.desktop;
        let hot = d.divider_active(pane)
            || !self.motion_enabled() && d.hover.is_some_and(|(p, _)| p == pane);
        let color = self.ui.color(if hot { T::Interaction } else { T::Border });
        let line = container(Space::new().width(if hot { 3. } else { 1. }).height(Fill)).style(
            move |_| container::Style {
                background: Some(color.into()),
                ..Default::default()
            },
        );
        widget::mouse_area(container(line).center_x(6).height(Fill))
            .interaction(mouse::Interaction::ResizingHorizontally)
            .on_enter(Msg::Desktop(Interaction::DividerHover(pane, true)))
            .on_exit(Msg::Desktop(Interaction::DividerHover(pane, false)))
            .on_press(Msg::Desktop(Interaction::DragStart(pane)))
            .on_double_click(Msg::Desktop(Interaction::Reset(pane)))
            .into()
    }
    pub(crate) fn side_panel<'a>(
        &'a self,
        pane: Pane,
        contents: Element<'a, Msg>,
    ) -> Element<'a, Msg> {
        let width = self.desktop.side_width(pane).min(self.width * 0.56).max(0.);
        if width < 0.5 {
            return Space::new().width(0).height(Fill).into();
        }
        row![
            container(contents)
                .width((width - 6.).max(0.))
                .height(Fill)
                .clip(true),
            self.divider(pane)
        ]
        .width(width)
        .height(Fill)
        .into()
    }
    pub(crate) fn native_caption_tip(&self) -> Option<Element<'_, Msg>> {
        let (role, since) = self.desktop.native_hover?;
        if self.desktop.now.saturating_duration_since(since) < TIP_DELAY
            || platform::caption_state().pressed.is_some()
        {
            return None;
        }
        use platform::CaptionButton::*;
        let (title, chord, buttons_from_right) = match role {
            Minimize => ("最小化", "", 3.),
            Maximize if platform::caption_state().maximized => ("还原窗口", "", 2.),
            Maximize => ("最大化", "", 2.),
            Close => ("关闭窗口", "Alt+F4", 1.),
        };
        let mut content = row![self.ui.label(title, 12., T::Text)]
            .spacing(7)
            .align_y(Alignment::Center);
        if !chord.is_empty() {
            content = content.push(self.ui.badge(chord, T::SurfaceMuted, T::SecondaryText));
        }
        let style = self.ui.panel(T::Popover, Some(T::Border), 8., true);
        let width = if chord.is_empty() { 77. } else { 123. };
        let x = (self.width - buttons_from_right * platform::CAPTION_BUTTON_WIDTH as f32)
            .clamp(3., (self.width - width - 3.).max(3.));
        Some(
            widget::pin(container(content).padding(6).style(move |_| style))
                .position(Point::new(x, platform::CAPTION_HEIGHT as f32 + 4.))
                .into(),
        )
    }
    pub(crate) fn smart_tip<'a>(
        &'a self,
        contents: impl Into<Element<'a, Msg>>,
        action: &'static str,
        chord: &'static str,
    ) -> Element<'a, Msg> {
        let mut tip = row![self.ui.label(action, 12., T::Text)]
            .align_y(Alignment::Center)
            .spacing(7);
        if !chord.is_empty() {
            tip = tip.push(self.ui.badge(chord, T::SurfaceMuted, T::SecondaryText));
        }
        let bg = self.ui.panel(T::Popover, Some(T::Border), 8., true);
        let contents = widget::mouse_area(contents.into())
            .on_enter(Msg::Desktop(Interaction::TipEnter(action)))
            .on_exit(Msg::Desktop(Interaction::TipExit(action)));
        widget::tooltip(contents, tip, widget::tooltip::Position::Bottom)
            .delay(
                if self.desktop.tip_immediate && self.desktop.tip.is_some_and(|(s, _)| s == action)
                {
                    Duration::ZERO
                } else {
                    TIP_DELAY
                },
            )
            .gap(5)
            .padding(6)
            .snap_within_viewport(true)
            .style(move |_| bg)
            .into()
    }
    pub(crate) fn popover<'a>(&'a self, content: Element<'a, Msg>) -> Element<'a, Msg> {
        self.entrance(content, self.desktop.popup, T::Popover)
    }
    pub(crate) fn entrance<'a>(
        &self,
        content: Element<'a, Msg>,
        progress: f32,
        bg: T,
    ) -> Element<'a, Msg> {
        let progress = if self.motion_enabled() {
            progress.clamp(0., 1.)
        } else {
            1.
        };
        super::transition::Entrance::new(content, progress, self.ui.color(bg))
    }
    pub(crate) fn drop_overlay(&self) -> Element<'_, Msg> {
        let mut wash = self.ui.color(T::Selected);
        wash.a = 0.9;
        let line = self.ui.color(T::Focus);
        let dashed = widget::canvas(DropBorder(line)).width(Fill).height(Fill);
        let hint = column![
            self.ui.heading("松开即可打开文件", 22.),
            self.ui.label("支持同时打开多个文档", 13., T::SecondaryText)
        ]
        .spacing(8)
        .align_x(Alignment::Center);
        container(widget::stack![
            dashed,
            container(hint).center_x(Fill).center_y(Fill)
        ])
        .padding(18)
        .width(Fill)
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(wash.into()),
            ..Default::default()
        })
        .into()
    }
}
struct DropBorder(iced::Color);
impl widget::canvas::Program<Msg> for DropBorder {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<widget::canvas::Geometry> {
        use widget::canvas::{Frame, LineDash, Path, Stroke};
        let mut frame = Frame::new(renderer, bounds.size());
        let line = Path::rectangle(
            Point::new(1., 1.),
            Size::new((bounds.width - 2.).max(0.), (bounds.height - 2.).max(0.)),
        );
        frame.stroke(
            &line,
            Stroke {
                line_dash: LineDash {
                    segments: &[6., 4.],
                    offset: 0,
                },
                ..Stroke::default().with_width(2.).with_color(self.0)
            },
        );
        vec![frame.into_geometry()]
    }
}
