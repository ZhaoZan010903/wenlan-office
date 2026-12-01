//! WPS-grade 70-color theme color picker (10x6 ECMA-376 theme+tint matrix + 10 standard colors
//! + Auto/No-Fill + custom 6-digit Hex input), preserving theme-slot semantics for OOXML save.
use crate::ui::UiTheme;
use iced::{
    Alignment, Border, Color, Element, Length,
    widget::{Column, Row, Space, button, column, container, row},
};
use wenlan_model::drawing::ColorToken as T;

pub const GRID_COLS: usize = 10;
pub const THEME_ROWS: usize = 6;
pub const TOTAL_SWATCHES: usize = GRID_COLS * (THEME_ROWS + 1); // 60 theme + 10 standard = 70

/// Semantic color produced by the picker so workbook/slide saves retain theme+tint links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwatchColor {
    Auto,
    None,
    /// Excel/OOXML theme color slot (`0=lt1, 1=dk1, 2=lt2, 3=dk2, 4..9=accent1..6`) with
    /// signed tint in thousandths (`-500` = -0.50 shade, `+800` = +0.80 tint) and resolved sRGB.
    Theme {
        slot: u8,
        tint_milli: i16,
        rgb: [u8; 3],
    },
    Rgb([u8; 3]),
}

impl SwatchColor {
    pub fn preview_rgb(self) -> Option<[u8; 3]> {
        match self {
            Self::Auto | Self::None => None,
            Self::Theme { rgb, .. } | Self::Rgb(rgb) => Some(rgb),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerMode {
    Fill,
    Font,
}

/// Standard 10-color row matching WPS Spreadsheets and Excel.
pub const STANDARD_COLORS: [(&str, [u8; 3]); 10] = [
    ("深红", [192, 0, 0]),
    ("红色", [255, 0, 0]),
    ("橙色", [255, 192, 0]),
    ("黄色", [255, 255, 0]),
    ("浅绿", [146, 208, 80]),
    ("绿色", [0, 176, 80]),
    ("浅蓝", [0, 176, 240]),
    ("蓝色", [0, 112, 192]),
    ("深蓝", [0, 32, 96]),
    ("紫色", [112, 48, 160]),
];

/// Ten base theme colors in OOXML spreadsheet slot order:
/// `[lt1, dk1, lt2, dk2, accent1, accent2, accent3, accent4, accent5, accent6]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeColorPalette {
    pub base: [[u8; 3]; 10],
}

impl Default for ThemeColorPalette {
    fn default() -> Self {
        Self {
            base: [
                [255, 255, 255], // 0: lt1
                [15, 23, 42],    // 1: dk1
                [241, 245, 249], // 2: lt2
                [51, 65, 85],    // 3: dk2
                [30, 64, 175],   // 4: accent1
                [30, 97, 70],    // 5: accent2
                [181, 74, 46],   // 6: accent3
                [89, 62, 138],   // 7: accent4
                [15, 118, 110],  // 8: accent5
                [217, 119, 6],   // 9: accent6
            ],
        }
    }
}

impl ThemeColorPalette {
    pub fn from_slots(base: [[u8; 3]; 10]) -> Self {
        Self { base }
    }

    /// Return the 5 tint steps (in milli-units, `1000 == 1.0`) for column `col` (`0..10`),
    /// matching Excel/WPS luminance-adaptive tint ladders.
    pub fn tint_ladder(&self, col: usize) -> [i16; 5] {
        let rgb = self.base[col.min(9)];
        let (_, _, l) = rgb_to_hsl(rgb);
        if l >= 0.92 {
            // White / near-white column darkens progressively
            [-50, -150, -250, -350, -500]
        } else if l <= 0.12 {
            // Black / near-black column lightens progressively
            [500, 350, 250, 150, 50]
        } else if col == 2 {
            // Secondary light background slot (lt2)
            [-100, -250, -500, -750, -900]
        } else {
            // Accent & dk2 columns: 3 lighter tints + 2 darker shades
            [800, 600, 400, -250, -500]
        }
    }

    /// Resolve swatch at `(col: 0..10, row: 0..6)` where `row == 0` is base color (`tint = 0`).
    pub fn theme_swatch(&self, col: usize, row: usize) -> SwatchColor {
        let c = col.min(9);
        let base = self.base[c];
        let tint_milli = if row == 0 {
            0
        } else {
            self.tint_ladder(c)[(row - 1).min(4)]
        };
        let rgb = apply_ooxml_tint(base, tint_milli);
        SwatchColor::Theme {
            slot: c as u8,
            tint_milli,
            rgb,
        }
    }

    /// Flat index `0..60` = 10x6 theme matrix, `60..70` = 10 standard colors.
    pub fn swatch_at_index(&self, index: usize) -> Option<SwatchColor> {
        if index < GRID_COLS * THEME_ROWS {
            Some(self.theme_swatch(index % GRID_COLS, index / GRID_COLS))
        } else if index < TOTAL_SWATCHES {
            Some(SwatchColor::Rgb(
                STANDARD_COLORS[index - GRID_COLS * THEME_ROWS].1,
            ))
        } else {
            None
        }
    }
}

/// Move keyboard focus across the 7x10 swatch matrix (6 theme rows + 1 standard row).
pub fn move_grid_focus(current: Option<usize>, dx: i32, dy: i32) -> usize {
    let idx = current.unwrap_or(0).min(TOTAL_SWATCHES - 1);
    let rows = (THEME_ROWS + 1) as i32;
    let cols = GRID_COLS as i32;
    let r = ((idx as i32 / cols) + dy).rem_euclid(rows);
    let c = ((idx as i32 % cols) + dx).rem_euclid(cols);
    (r * cols + c) as usize
}

/// Parse `#RRGGBB` or `RRGGBB` into `[r, g, b]`.
pub fn parse_hex_rgb(input: &str) -> Option<[u8; 3]> {
    let s = input.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ])
}

/// ECMA-376 HSL tint/shade transform matching SpreadsheetML `<color theme="..." tint="..."/>`.
pub fn apply_ooxml_tint(base: [u8; 3], tint_milli: i16) -> [u8; 3] {
    if tint_milli == 0 {
        return base;
    }
    let t = (f64::from(tint_milli) / 1000.0).clamp(-1.0, 1.0);
    let (h, s, l) = rgb_to_hsl(base);
    let l2 = if t < 0.0 {
        l * (1.0 + t)
    } else {
        l * (1.0 - t) + t
    }
    .clamp(0.0, 1.0);
    hsl_to_rgb(h, s, l2)
}

fn rgb_to_hsl([r, g, b]: [u8; 3]) -> (f64, f64, f64) {
    let r = f64::from(r) / 255.0;
    let g = f64::from(g) / 255.0;
    let b = f64::from(b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-9 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-9 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-9 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    let (r, g, b) = if s < 1e-9 {
        (l, l, l)
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        let hue = |mut t: f64| -> f64 {
            t = t.rem_euclid(1.0);
            if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            }
        };
        (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
    };
    [
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn swatch_button<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    rgb: [u8; 3],
    selected: bool,
    focused: bool,
    on_press: M,
) -> Element<'a, M> {
    let fill = Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
    let edge_idle = ui.color(T::Border);
    let edge_active = ui.color(T::Focus);
    button(Space::new().width(16).height(16))
        .padding(0)
        .on_press(on_press)
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let highlight = selected || focused || hovered;
            button::Style {
                background: Some(fill.into()),
                border: Border {
                    color: if highlight { edge_active } else { edge_idle },
                    width: if highlight { 2.0 } else { 1.0 },
                    radius: 2.0.into(),
                },
                ..Default::default()
            }
        })
        .into()
}

/// Render the 70-color WPS theme color palette content (intended to be placed inside `ui::popover`).
#[allow(clippy::too_many_arguments)]
pub fn view<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    mode: ColorPickerMode,
    palette: &ThemeColorPalette,
    current: Option<[u8; 3]>,
    focus_index: Option<usize>,
    hex_input: &str,
    on_pick: impl Fn(SwatchColor) -> M + 'a,
    on_hex_change: impl Fn(String) -> M + 'a,
    on_hex_submit: M,
) -> Element<'a, M> {
    let (top_label, top_color, top_preview) = match mode {
        ColorPickerMode::Fill => ("无填充颜色", SwatchColor::None, Color::TRANSPARENT),
        ColorPickerMode::Font => ("自动", SwatchColor::Auto, Color::from_rgb8(15, 23, 42)),
    };

    let ui_top = ui.clone();
    let top_swatch =
        container(Space::new().width(14).height(14)).style(move |_| container::Style {
            background: (top_preview.a > 0.0).then_some(top_preview.into()),
            border: Border {
                color: ui_top.color(T::StrongBorder),
                width: 1.0,
                radius: 2.0.into(),
            },
            ..Default::default()
        });
    let ui_btn = ui.clone();
    let top_bar = button(
        row![top_swatch, ui.label(top_label, 12.0, T::Text)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([5, 6])
    .on_press(on_pick(top_color))
    .style(move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(
                ui_btn
                    .color(if hover { T::Hover } else { T::Popover })
                    .into(),
            ),
            text_color: ui_btn.color(T::Text),
            border: Border {
                color: ui_btn.color(T::Border),
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        }
    });

    // 10x6 Theme Color Matrix (row 0 separated slightly from rows 1..5, matching WPS)
    let mut base_row = Row::new().spacing(4);
    for col in 0..GRID_COLS {
        let swatch = palette.theme_swatch(col, 0);
        let rgb = swatch.preview_rgb().unwrap_or([0, 0, 0]);
        base_row = base_row.push(swatch_button(
            ui,
            rgb,
            current == Some(rgb),
            focus_index == Some(col),
            on_pick(swatch),
        ));
    }

    let mut shade_rows = Column::new().spacing(2);
    for r in 1..THEME_ROWS {
        let mut r_row = Row::new().spacing(4);
        for col in 0..GRID_COLS {
            let idx = r * GRID_COLS + col;
            let swatch = palette.theme_swatch(col, r);
            let rgb = swatch.preview_rgb().unwrap_or([0, 0, 0]);
            r_row = r_row.push(swatch_button(
                ui,
                rgb,
                current == Some(rgb),
                focus_index == Some(idx),
                on_pick(swatch),
            ));
        }
        shade_rows = shade_rows.push(r_row);
    }

    // 10 Standard Colors row
    let mut std_row = Row::new().spacing(4);
    for (col, &(_, rgb)) in STANDARD_COLORS.iter().enumerate() {
        let idx = GRID_COLS * THEME_ROWS + col;
        std_row = std_row.push(swatch_button(
            ui,
            rgb,
            current == Some(rgb),
            focus_index == Some(idx),
            on_pick(SwatchColor::Rgb(rgb)),
        ));
    }

    // Custom Hex input bar
    let parsed_hex = parse_hex_rgb(hex_input);
    let ui_hex = ui.clone();
    let hex_preview =
        container(Space::new().width(18).height(18)).style(move |_| container::Style {
            background: parsed_hex.map(|[r, g, b]| Color::from_rgb8(r, g, b).into()),
            border: Border {
                color: ui_hex.color(T::StrongBorder),
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        });
    let hex_field = crate::ui::text_input("#RRGGBB", hex_input)
        .on_input(on_hex_change)
        .on_submit(on_hex_submit.clone())
        .size(12)
        .padding([3, 6])
        .width(Length::Fixed(92.0));
    let apply_btn = ui
        .action("应用", on_hex_submit, crate::ui::Button::Outline)
        .padding([3, 8]);

    let section_bar = |title: &'static str| {
        let style = ui.panel(T::SurfaceMuted, None, 3.0, false);
        container(ui.label(title, 11.0, T::SecondaryText))
            .width(Length::Fill)
            .padding([2, 6])
            .style(move |_| style)
    };

    container(
        column![
            top_bar,
            section_bar("主题颜色"),
            base_row,
            shade_rows,
            section_bar("标准色"),
            std_row,
            ui.rule(),
            row![
                ui.label("自定义", 11.0, T::SecondaryText),
                hex_preview,
                hex_field,
                apply_btn
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(6),
    )
    .width(Length::Fixed(218.0))
    .padding(10)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_matrix_generates_70_distinct_semantic_swatches_with_exact_tints() {
        let pal = ThemeColorPalette::default();
        // Column 0 (white) darkens progressively
        let SwatchColor::Theme {
            slot: s0,
            tint_milli: t0,
            rgb: r0,
        } = pal.theme_swatch(0, 0)
        else {
            panic!("expected theme swatch")
        };
        assert_eq!((s0, t0, r0), (0, 0, [255, 255, 255]));
        let SwatchColor::Theme {
            tint_milli: t5,
            rgb: r5,
            ..
        } = pal.theme_swatch(0, 5)
        else {
            panic!("expected shaded white")
        };
        assert_eq!(t5, -500);
        assert!(r5[0] < 140 && r5[0] == r5[1] && r5[1] == r5[2]);

        // Column 4 (accent1 #1E40AF): row 1 (+80%) is lighter, row 5 (-50%) is darker
        let base_acc = pal.theme_swatch(4, 0).preview_rgb().unwrap();
        let light_acc = pal.theme_swatch(4, 1).preview_rgb().unwrap();
        let dark_acc = pal.theme_swatch(4, 5).preview_rgb().unwrap();
        assert!(light_acc[0] > base_acc[0] && light_acc[2] > base_acc[2]);
        assert!(dark_acc[2] < base_acc[2]);

        // All 70 flat indices resolve cleanly
        for i in 0..TOTAL_SWATCHES {
            assert!(pal.swatch_at_index(i).is_some());
        }
        assert!(pal.swatch_at_index(TOTAL_SWATCHES).is_none());
    }

    #[test]
    fn hex_parser_and_grid_keyboard_navigation_work() {
        assert_eq!(parse_hex_rgb("#1E40AF"), Some([0x1E, 0x40, 0xAF]));
        assert_eq!(parse_hex_rgb("10b981"), Some([0x10, 0xB9, 0x81]));
        assert_eq!(parse_hex_rgb("#12345"), None);
        assert_eq!(parse_hex_rgb("ZZZZZZ"), None);

        assert_eq!(move_grid_focus(Some(0), 1, 0), 1);
        assert_eq!(move_grid_focus(Some(0), -1, 0), 9);
        assert_eq!(move_grid_focus(Some(0), 0, -1), 60);
        assert_eq!(move_grid_focus(Some(60), 0, 1), 0);
    }
}
