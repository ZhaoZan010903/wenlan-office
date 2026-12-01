//! High-density WPS-style Ribbon primitives shared by Excel, Word, and PowerPoint workspaces:
//! left-aligned groups, compact pure-icon toggles, SplitButtons with live color bars, and inline checkboxes.
use crate::ui::{UiIcon, UiTheme};
use iced::{
    Alignment, Border, Color, Element, Length,
    widget::{Space, button, column, container, row},
};
use wenlan_model::drawing::ColorToken as T;

/// Compact left-aligned Ribbon group with optional subtle 1px right vertical divider.
pub fn wps_group<'a, M: 'a>(
    ui: &'a UiTheme,
    label: &'static str,
    content: impl Into<Element<'a, M>>,
    show_divider: bool,
) -> Element<'a, M> {
    let inner = column![
        container(content)
            .height(Length::Fixed(48.0))
            .align_y(Alignment::Center),
        ui.label(label, 10.5, T::SecondaryText),
    ]
    .align_x(Alignment::Center)
    .spacing(2)
    .padding([0, 6]);

    if show_divider {
        let divider = ui.panel(T::Border, None, 0.0, false);
        row![
            inner,
            container(Space::new())
                .width(1)
                .height(54)
                .style(move |_| divider)
        ]
        .align_y(Alignment::Center)
        .into()
    } else {
        inner.into()
    }
}

/// Compact 24x22px pure-icon Ribbon toggle button (for `B/I/U/ab`, 6-way alignment, indents, etc.).
pub fn icon_toggle<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    icon: UiIcon,
    active: bool,
    accent: T,
    enabled: bool,
    message: M,
) -> iced::widget::Button<'a, M> {
    let fg = if !enabled {
        T::SecondaryText
    } else if active {
        accent
    } else {
        T::ImportantText
    };
    let theme = ui.clone();
    button(
        container(icon.view(14.0, ui.color(fg)))
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(22.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .on_press_maybe(enabled.then_some(message))
    .style(move |_, status| {
        let bg = match status {
            button::Status::Pressed => Some(T::Selected),
            button::Status::Hovered if enabled => Some(T::SurfaceMuted),
            _ if active => Some(T::Selected),
            _ => None,
        };
        button::Style {
            background: bg.map(|tok| theme.color(tok).into()),
            text_color: theme.color(fg),
            border: Border {
                color: theme.color(accent),
                width: if active { 1.0 } else { 0.0 },
                radius: 4.0.into(),
            },
            ..Default::default()
        }
    })
}

/// WPS-style SplitButton: left side applies primary action (optionally showing a 3px color indicator
/// strip beneath the icon); right side `▾` opens the attached Popover menu.
pub fn split_button<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    icon: UiIcon,
    indicator_rgb: Option<[u8; 3]>,
    menu_open: bool,
    accent: T,
    on_primary: M,
    on_menu: M,
) -> Element<'a, M> {
    let fg = if menu_open { accent } else { T::ImportantText };
    let bar_color = indicator_rgb
        .map(|[r, g, b]| Color::from_rgb8(r, g, b))
        .unwrap_or_else(|| ui.color(T::StrongBorder));

    let icon_stack: Element<'a, M> = if indicator_rgb.is_some() {
        column![
            icon.view(13.0, ui.color(fg)),
            container(Space::new().width(14).height(3)).style(move |_| container::Style {
                background: Some(bar_color.into()),
                border: Border {
                    radius: 1.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
        ]
        .align_x(Alignment::Center)
        .spacing(1)
        .into()
    } else {
        icon.view(14.0, ui.color(fg))
    };

    let t1 = ui.clone();
    let left = button(
        container(icon_stack)
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(22.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .on_press(on_primary)
    .style(move |_, status| {
        let bg = match status {
            button::Status::Pressed => Some(T::Selected),
            button::Status::Hovered => Some(T::SurfaceMuted),
            _ if menu_open => Some(T::Selected),
            _ => None,
        };
        button::Style {
            background: bg.map(|tok| t1.color(tok).into()),
            text_color: t1.color(fg),
            border: Border {
                color: t1.color(accent),
                width: if menu_open { 1.0 } else { 0.0 },
                radius: 4.0.into(),
            },
            ..Default::default()
        }
    });

    let t2 = ui.clone();
    let right = button(
        container(UiIcon::ChevronDown.view(10.0, ui.color(fg)))
            .width(Length::Fixed(12.0))
            .height(Length::Fixed(22.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .on_press(on_menu)
    .style(move |_, status| {
        let bg = match status {
            button::Status::Pressed => Some(T::Selected),
            button::Status::Hovered => Some(T::SurfaceMuted),
            _ if menu_open => Some(T::Selected),
            _ => None,
        };
        button::Style {
            background: bg.map(|tok| t2.color(tok).into()),
            text_color: t2.color(fg),
            border: Border {
                color: t2.color(accent),
                width: if menu_open { 1.0 } else { 0.0 },
                radius: 4.0.into(),
            },
            ..Default::default()
        }
    });

    row![left, right]
        .spacing(1)
        .align_y(Alignment::Center)
        .into()
}

/// Compact inline Ribbon checkbox (`☑ 编辑栏`, `☑ 网格线`, `☑ 高亮行列`, etc.).
pub fn ribbon_checkbox<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    label: &'static str,
    checked: bool,
    accent: T,
    on_toggle: M,
) -> Element<'a, M> {
    let t_box = ui.clone();
    let check_box = container(if checked {
        ui.label("✓", 10.0, T::OnPrimary)
    } else {
        ui.label("", 10.0, T::Text)
    })
    .width(Length::Fixed(14.0))
    .height(Length::Fixed(14.0))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(move |_| container::Style {
        background: Some(t_box.color(if checked { accent } else { T::Paper }).into()),
        border: Border {
            color: t_box.color(if checked { accent } else { T::StrongBorder }),
            width: 1.0,
            radius: 3.0.into(),
        },
        ..Default::default()
    });

    let t_btn = ui.clone();
    button(
        row![check_box, ui.label(label, 11.5, T::ImportantText)]
            .spacing(5)
            .align_y(Alignment::Center),
    )
    .padding([2, 5])
    .on_press(on_toggle)
    .style(move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: hovered.then(|| t_btn.color(T::SurfaceMuted).into()),
            text_color: t_btn.color(T::ImportantText),
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    })
    .into()
}
