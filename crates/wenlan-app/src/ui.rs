//! Corporate Clean adapter shared by the workbench and editor widgets.
pub mod color_picker;
mod icons;
pub mod popover;
mod reorder;
pub mod ribbon_kit;
pub mod wps_menus;
pub use reorder::reorderable;
pub mod motion;
use iced::{
    Alignment, Border, Color, Element, Length, Shadow, Vector,
    widget::{button, container, text},
};
pub use icons::{Icon, UiIcon};
use wenlan_model::drawing::{ColorToken as T, Theme};

#[derive(Clone, Debug)]
pub struct UiTheme {
    pub model: Theme,
    native: iced::Theme,
    pub software: bool,
}
#[derive(Clone, Copy)]
pub enum Button {
    Plain,

    Outline,
    Active,
    Primary,
    Danger,
}
impl Default for UiTheme {
    fn default() -> Self {
        Self::new(Theme::corporate_clean_light())
    }
}
impl UiTheme {
    pub fn new(model: Theme) -> Self {
        use iced::theme::{
            Palette,
            palette::{Background, Danger, Extended, Pair, Primary, Secondary, Success, Warning},
        };
        let color = |t| resolve(&model, t);
        let pair = |bg, fg| Pair {
            color: color(bg),
            text: color(fg),
        };
        let palette = Palette {
            background: color(T::AppShell),
            text: color(T::Text),
            primary: color(T::Primary),
            success: color(T::Success),
            warning: color(T::Warning),
            danger: color(T::Danger),
        };
        let native = iced::Theme::custom_with_fn("WenLan", palette, |_| Extended {
            background: Background {
                base: pair(T::Paper, T::Text),
                weakest: pair(T::AppShell, T::Text),
                weaker: pair(T::Sidebar, T::Text),
                weak: pair(T::SurfaceMuted, T::Text),
                neutral: pair(T::Border, T::ImportantText),
                strong: pair(T::StrongBorder, T::Text),
                stronger: pair(T::SecondaryText, T::Paper),
                strongest: pair(T::Text, T::Paper),
            },
            primary: Primary {
                base: pair(T::Primary, T::OnPrimary),
                weak: pair(T::Selected, T::Primary),
                strong: pair(T::Focus, T::OnPrimary),
            },
            secondary: Secondary {
                base: pair(T::SecondaryText, T::OnPrimary),
                weak: pair(T::Paper, T::ImportantText),
                strong: pair(T::StrongBorder, T::Text),
            },
            success: Success {
                base: pair(T::Success, T::OnSuccess),
                weak: pair(T::Hover, T::Text),
                strong: pair(T::Success, T::OnSuccess),
            },
            warning: Warning {
                base: pair(T::Warning, T::OnWarning),
                weak: pair(T::Hover, T::Text),
                strong: pair(T::Warning, T::OnWarning),
            },
            danger: Danger {
                base: pair(T::Danger, T::OnDanger),
                weak: pair(T::Hover, T::Danger),
                strong: pair(T::Danger, T::OnDanger),
            },
            is_dark: color(T::Paper).r < color(T::Text).r,
        });
        Self {
            model,
            native,
            software: false,
        }
    }
    /// The default paper and ink of imported Office/PDF content are independent of window chrome.
    pub fn document_model() -> &'static Theme {
        static PAPER: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
        PAPER.get_or_init(Theme::corporate_clean_light)
    }
    pub fn document_color(role: T) -> Color {
        resolve(Self::document_model(), role)
    }
    pub fn iced(&self) -> iced::Theme {
        self.native.clone()
    }
    pub fn color(&self, t: T) -> Color {
        resolve(&self.model, t)
    }
    pub fn label<'a>(&self, s: impl Into<String>, size: f32, t: T) -> iced::widget::Text<'a> {
        text(s.into()).size(size).color(self.color(t))
    }
    pub fn heading<'a>(&self, s: impl Into<String>, size: f32) -> iced::widget::Text<'a> {
        self.label(s, size, T::Text).font(iced::Font {
            family: iced::font::Family::Name("Microsoft YaHei UI"),
            weight: iced::font::Weight::Bold,
            ..Default::default()
        })
    }
    pub fn panel(&self, bg: T, edge: Option<T>, radius: f32, shadow: bool) -> container::Style {
        container::Style {
            background: Some(self.color(bg).into()),
            text_color: Some(self.color(T::Text)),
            border: Border {
                radius: radius.into(),
                width: if edge.is_some() { 1. } else { 0. },
                color: self.color(edge.unwrap_or(bg)),
            },
            // Tiny-skia rasterizes a blur over the entire panel on every repaint.
            // Its one-pixel outline provides the card boundary on the CPU backend.
            shadow: if shadow && !self.software {
                Shadow {
                    color: self.color(T::Shadow),
                    offset: Vector::new(0., 2.),
                    blur_radius: 6.,
                }
            } else {
                Shadow::default()
            },
            ..Default::default()
        }
    }
    pub fn action<'a, M: Clone + 'a>(
        &self,
        title: impl Into<String>,
        msg: M,
        kind: Button,
    ) -> iced::widget::Button<'a, M> {
        let colors = self.clone();
        button(text(title.into()).size(13).align_y(Alignment::Center))
            .on_press(msg)
            .padding([5, 9])
            .style(move |_, status| {
                let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
                let (bg, fg, border) = match kind {
                    Button::Primary => (
                        if over { T::Focus } else { T::Primary },
                        T::OnPrimary,
                        Some(T::Primary),
                    ),
                    Button::Active => (T::Selected, T::Primary, None),
                    Button::Danger => (
                        if over { T::Hover } else { T::Paper },
                        T::Danger,
                        Some(T::Border),
                    ),
                    Button::Plain => (
                        if over { T::Hover } else { T::AppShell },
                        T::ImportantText,
                        None,
                    ),
                    Button::Outline => (
                        if over { T::Hover } else { T::Paper },
                        T::Text,
                        Some(T::Border),
                    ),
                };
                button::Style {
                    background: Some(colors.color(bg).into()),
                    text_color: colors.color(fg),
                    border: Border {
                        radius: 6.into(),
                        width: if border.is_some() { 1. } else { 0. },
                        color: colors.color(border.unwrap_or(bg)),
                    },
                    ..Default::default()
                }
            })
    }
    pub fn badge<'a, M: 'a>(&self, label: impl Into<String>, bg: T, fg: T) -> Element<'a, M> {
        let style = self.panel(bg, None, 6., false);
        container(self.label(label, 11., fg))
            .padding([3, 6])
            .style(move |_| style)
            .into()
    }
    pub fn rule<'a, M: 'a>(&self) -> Element<'a, M> {
        let style = self.panel(T::Border, None, 0., false);
        container(iced::widget::Space::new().width(Length::Fill).height(1))
            .style(move |_| style)
            .into()
    }
}
pub fn text_input<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
) -> iced::widget::TextInput<'a, M> {
    iced::widget::text_input(placeholder, value).style(|theme: &iced::Theme, status| {
        let mut style = iced::widget::text_input::default(theme, status);
        style.border.radius = 6.into();
        style.background = theme.extended_palette().secondary.weak.color.into();
        style
    })
}

/// A floating thumb keeps its mouse hit area when only its fine center line is visible.
pub fn floating_scroll<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
) -> iced::widget::Scrollable<'a, M> {
    use iced::widget::scrollable::{self, Direction, Scrollbar, Status};
    iced::widget::scrollable(content)
        .direction(Direction::Vertical(
            Scrollbar::new().width(9).scroller_width(7),
        ))
        .style(|theme: &iced::Theme, status| {
            let (vertical, horizontal) = match status {
                Status::Active { .. } => (false, false),
                Status::Hovered {
                    is_vertical_scrollbar_hovered,
                    is_horizontal_scrollbar_hovered,
                    ..
                } => (
                    is_vertical_scrollbar_hovered,
                    is_horizontal_scrollbar_hovered,
                ),
                Status::Dragged {
                    is_vertical_scrollbar_dragged,
                    is_horizontal_scrollbar_dragged,
                    ..
                } => (
                    is_vertical_scrollbar_dragged,
                    is_horizontal_scrollbar_dragged,
                ),
            };
            let palette = &theme.extended_palette().background;
            let rail = |expanded, angle| {
                let background = if expanded {
                    palette.stronger.color.scale_alpha(0.76).into()
                } else {
                    let thin = palette.strong.color.scale_alpha(0.90);
                    let clear = palette.strong.color.scale_alpha(0.);
                    iced::gradient::Linear::new(angle)
                        .add_stop(0.28, clear)
                        .add_stop(0.36, thin)
                        .add_stop(0.64, thin)
                        .add_stop(0.72, clear)
                        .into()
                };
                scrollable::Rail {
                    background: expanded.then(|| palette.neutral.color.scale_alpha(0.26).into()),
                    border: Border::default(),
                    scroller: scrollable::Scroller {
                        background,
                        border: iced::border::rounded(4),
                    },
                }
            };
            scrollable::Style {
                vertical_rail: rail(vertical, std::f32::consts::FRAC_PI_2),
                horizontal_rail: rail(horizontal, 0.),
                gap: None,
                ..scrollable::default(theme, status)
            }
        })
}
fn resolve(theme: &Theme, t: T) -> Color {
    let c = theme.color(t);
    Color::from_rgba8(c.r, c.g, c.b, f32::from(c.a) / 255.)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replaced_theme_flows_through_every_role_and_native_widgets() {
        let original = Theme::corporate_clean_light();
        let theme = Theme::try_from_fn(|t| {
            let light = matches!(
                t,
                T::Text
                    | T::SecondaryText
                    | T::ImportantText
                    | T::Link
                    | T::Primary
                    | T::Action
                    | T::Interaction
                    | T::Success
                    | T::Warning
                    | T::Danger
            );
            let value = if light { 251 } else { 9 };
            wenlan_model::drawing::Rgba::rgb(value, value, value)
        })
        .unwrap();
        let ui = UiTheme::new(theme.clone());
        for &token in T::ALL {
            assert_eq!(ui.color(token), resolve(&theme, token));
            assert_ne!(ui.color(token), resolve(&original, token));
        }
        assert_eq!(
            ui.iced().extended_palette().primary.base.color,
            ui.color(T::Primary)
        );
        assert_eq!(
            ui.panel(T::Card, Some(T::Border), 6., true).border.color,
            ui.color(T::Border)
        );
    }
}
