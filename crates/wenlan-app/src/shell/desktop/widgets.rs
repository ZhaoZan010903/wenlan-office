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
    pub(crate) fn smart_tip<'a>(
        &'a self,
        contents: impl Into<Element<'a, Msg>>,
        action: &'static str,
        chord: &'static str,
    ) -> Element<'a, Msg> {
        let text = if chord.is_empty() {
            action.to_owned()
        } else {
            format!("{action}   {chord}")
        };
        let tip = self.ui.label(text, 12., T::Text);
        let bg = self.ui.panel(T::Popover, Some(T::Border), 4., true);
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
