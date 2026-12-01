//! Shared WPS-grade popover menus, presets, and high-density gallery strips for Wave 5.2 & Wave 6
//! across Excel, Word, and PowerPoint:
//! - Cell style preset gallery (12 semantic styles)
//! - Categorized Excel function library (7 categories, 52 real `wenlan-calc` functions)
//! - Workbook theme color scheme selector (5 10-slot palettes synced with `color_picker`)
//! - Word inline style gallery strip + line-spacing / page-margin / paper-size menus
//! - Excel column-header multi-select filter checklist popover (with search & sort)
use crate::ui::{Button, UiTheme, color_picker::SwatchColor};
use iced::{
    Alignment, Border, Color, Element, Length,
    widget::{Column, Row, Space, button, column, container, row, scrollable, text_input},
};
use wenlan_model::drawing::ColorToken as T;

/// Curated WPS/Excel cell style preset backed by semantic `SwatchColor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellStylePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub fill: SwatchColor,
    pub font: SwatchColor,
    pub bold: bool,
    pub font_size: Option<u16>,
    pub bottom_thin: bool,
    pub bottom_double: bool,
}

pub const CELL_STYLE_PRESETS: &[CellStylePreset] = &[
    // 好、差和适中
    CellStylePreset {
        id: "normal",
        label: "常规",
        category: "好、差和适中",
        fill: SwatchColor::None,
        font: SwatchColor::Auto,
        bold: false,
        font_size: Some(11),
        bottom_thin: false,
        bottom_double: false,
    },
    CellStylePreset {
        id: "good",
        label: "好",
        category: "好、差和适中",
        fill: SwatchColor::Rgb([198, 239, 206]),
        font: SwatchColor::Rgb([0, 97, 0]),
        bold: false,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    CellStylePreset {
        id: "bad",
        label: "差",
        category: "好、差和适中",
        fill: SwatchColor::Rgb([255, 199, 206]),
        font: SwatchColor::Rgb([156, 0, 6]),
        bold: false,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    CellStylePreset {
        id: "neutral",
        label: "适中",
        category: "好、差和适中",
        fill: SwatchColor::Rgb([255, 235, 156]),
        font: SwatchColor::Rgb([156, 101, 0]),
        bold: false,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    // 数据和模型
    CellStylePreset {
        id: "input",
        label: "输入",
        category: "数据和模型",
        fill: SwatchColor::Rgb([255, 204, 153]),
        font: SwatchColor::Rgb([63, 63, 118]),
        bold: false,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    CellStylePreset {
        id: "calc",
        label: "计算",
        category: "数据和模型",
        fill: SwatchColor::Rgb([242, 242, 242]),
        font: SwatchColor::Rgb([250, 125, 0]),
        bold: true,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    CellStylePreset {
        id: "note",
        label: "注释",
        category: "数据和模型",
        fill: SwatchColor::Rgb([255, 255, 204]),
        font: SwatchColor::Rgb([51, 51, 51]),
        bold: false,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    CellStylePreset {
        id: "accent1",
        label: "强调色 1",
        category: "数据和模型",
        fill: SwatchColor::Theme {
            slot: 4,
            tint_milli: 0,
            rgb: [30, 64, 175],
        },
        font: SwatchColor::Theme {
            slot: 0,
            tint_milli: 0,
            rgb: [255, 255, 255],
        },
        bold: true,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    // 标题和汇总
    CellStylePreset {
        id: "heading1",
        label: "标题 1",
        category: "标题和汇总",
        fill: SwatchColor::None,
        font: SwatchColor::Theme {
            slot: 3,
            tint_milli: 0,
            rgb: [51, 65, 85],
        },
        bold: true,
        font_size: Some(15),
        bottom_thin: true,
        bottom_double: false,
    },
    CellStylePreset {
        id: "heading2",
        label: "标题 2",
        category: "标题和汇总",
        fill: SwatchColor::None,
        font: SwatchColor::Theme {
            slot: 3,
            tint_milli: 0,
            rgb: [51, 65, 85],
        },
        bold: true,
        font_size: Some(13),
        bottom_thin: true,
        bottom_double: false,
    },
    CellStylePreset {
        id: "accent2_soft",
        label: "柔和绿",
        category: "标题和汇总",
        fill: SwatchColor::Theme {
            slot: 5,
            tint_milli: 800,
            rgb: [220, 241, 231],
        },
        font: SwatchColor::Theme {
            slot: 5,
            tint_milli: -250,
            rgb: [22, 73, 52],
        },
        bold: true,
        font_size: None,
        bottom_thin: false,
        bottom_double: false,
    },
    CellStylePreset {
        id: "total",
        label: "汇总",
        category: "标题和汇总",
        fill: SwatchColor::None,
        font: SwatchColor::Auto,
        bold: true,
        font_size: None,
        bottom_thin: false,
        bottom_double: true,
    },
];

/// Render the 12-preset WPS cell style gallery inside a popover.
pub fn cell_style_picker<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    on_pick: impl Fn(&'static CellStylePreset) -> M + 'a,
) -> Element<'a, M> {
    let mut col = Column::new().padding(8).spacing(6);
    for cat in ["好、差和适中", "数据和模型", "标题和汇总"] {
        col = col.push(ui.label(cat, 11.0, T::SecondaryText));
        let mut grid = Row::new().spacing(4);
        for preset in CELL_STYLE_PRESETS.iter().filter(|p| p.category == cat) {
            let bg = preset
                .fill
                .preview_rgb()
                .map(|[r, g, b]| Color::from_rgb8(r, g, b))
                .unwrap_or_else(|| ui.color(T::Paper));
            let fg = preset
                .font
                .preview_rgb()
                .map(|[r, g, b]| Color::from_rgb8(r, g, b))
                .unwrap_or_else(|| ui.color(T::ImportantText));
            let border_idle = ui.color(T::Border);
            let border_hover = ui.color(T::Focus);
            let chip = button(
                container(iced::widget::text(preset.label).size(11.5).color(fg))
                    .width(Length::Fixed(64.0))
                    .height(Length::Fixed(24.0))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .on_press(on_pick(preset))
            .style(move |_, status| {
                let active = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(bg.into()),
                    text_color: fg,
                    border: Border {
                        color: if active { border_hover } else { border_idle },
                        width: if active { 1.5 } else { 1.0 },
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }
            });
            grid = grid.push(chip);
        }
        col = col.push(grid);
    }
    container(col).width(Length::Fixed(288.0)).into()
}

/// One real formula function supported natively by `wenlan-calc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionEntry {
    pub name: &'static str,
    pub template: &'static str,
    pub summary: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionCategory {
    pub id: &'static str,
    pub label: &'static str,
    pub entries: &'static [FunctionEntry],
}

pub const FUNCTION_CATEGORIES: &[FunctionCategory] = &[
    FunctionCategory {
        id: "common",
        label: "常用函数",
        entries: &[
            FunctionEntry {
                name: "SUM",
                template: "=SUM(A1:A10)",
                summary: "计算区域内数值总和",
            },
            FunctionEntry {
                name: "AVERAGE",
                template: "=AVERAGE(A1:A10)",
                summary: "计算算术平均值",
            },
            FunctionEntry {
                name: "COUNT",
                template: "=COUNT(A1:A10)",
                summary: "统计数字单元格个数",
            },
            FunctionEntry {
                name: "COUNTA",
                template: "=COUNTA(A1:A10)",
                summary: "统计非空单元格个数",
            },
            FunctionEntry {
                name: "MAX",
                template: "=MAX(A1:A10)",
                summary: "返回区域内最大值",
            },
            FunctionEntry {
                name: "MIN",
                template: "=MIN(A1:A10)",
                summary: "返回区域内最小值",
            },
            FunctionEntry {
                name: "IF",
                template: "=IF(A1>0, \"是\", \"否\")",
                summary: "按逻辑条件返回不同结果",
            },
            FunctionEntry {
                name: "SUMIFS",
                template: "=SUMIFS(C2:C10, A2:A10, \"条件\")",
                summary: "多条件求和",
            },
        ],
    },
    FunctionCategory {
        id: "financial",
        label: "财务",
        entries: &[
            FunctionEntry {
                name: "PMT",
                template: "=PMT(0.05/12, 12, -10000)",
                summary: "固定利率每期还款额",
            },
            FunctionEntry {
                name: "FV",
                template: "=FV(0.05/12, 12, -1000)",
                summary: "定期投资的未来终值",
            },
            FunctionEntry {
                name: "PV",
                template: "=PV(0.05/12, 12, -1000)",
                summary: "系列未来现金流的现值",
            },
            FunctionEntry {
                name: "NPV",
                template: "=NPV(0.08, B2:B6)",
                summary: "按折现率计算净现值",
            },
            FunctionEntry {
                name: "IRR",
                template: "=IRR(B2:B6)",
                summary: "计算内部收益率",
            },
            FunctionEntry {
                name: "RATE",
                template: "=RATE(12, -856, 10000)",
                summary: "计算每期利率",
            },
            FunctionEntry {
                name: "NPER",
                template: "=NPER(0.05/12, -1000, 10000)",
                summary: "计算投资或贷款总期数",
            },
        ],
    },
    FunctionCategory {
        id: "logical",
        label: "逻辑",
        entries: &[
            FunctionEntry {
                name: "IF",
                template: "=IF(A1>=60, \"及格\", \"不及格\")",
                summary: "单条件分支判断",
            },
            FunctionEntry {
                name: "IFS",
                template: "=IFS(A1>=90, \"优\", A1>=60, \"中\", TRUE, \"差\")",
                summary: "多条件顺序判断",
            },
            FunctionEntry {
                name: "IFERROR",
                template: "=IFERROR(A1/B1, 0)",
                summary: "公式出错时返回备用值",
            },
            FunctionEntry {
                name: "IFNA",
                template: "=IFNA(XLOOKUP(A1,B:B,C:C), \"未找到\")",
                summary: "#N/A 时返回备用值",
            },
            FunctionEntry {
                name: "AND",
                template: "=AND(A1>0, B1>0)",
                summary: "所有条件同时成立返回 TRUE",
            },
            FunctionEntry {
                name: "OR",
                template: "=OR(A1>0, B1>0)",
                summary: "任一条件成立返回 TRUE",
            },
            FunctionEntry {
                name: "SWITCH",
                template: "=SWITCH(A1, 1, \"一\", 2, \"二\", \"其他\")",
                summary: "按枚举值匹配结果",
            },
        ],
    },
    FunctionCategory {
        id: "text",
        label: "文本",
        entries: &[
            FunctionEntry {
                name: "LEFT",
                template: "=LEFT(A1, 4)",
                summary: "从左侧截取指定字符数",
            },
            FunctionEntry {
                name: "RIGHT",
                template: "=RIGHT(A1, 4)",
                summary: "从右侧截取指定字符数",
            },
            FunctionEntry {
                name: "MID",
                template: "=MID(A1, 2, 4)",
                summary: "从指定位置截取子串",
            },
            FunctionEntry {
                name: "TEXTJOIN",
                template: "=TEXTJOIN(\",\", TRUE, A1:A5)",
                summary: "按分隔符拼接非空文本",
            },
            FunctionEntry {
                name: "TEXTSPLIT",
                template: "=TEXTSPLIT(A1, \",\")",
                summary: "按分隔符拆分为动态数组",
            },
            FunctionEntry {
                name: "SUBSTITUTE",
                template: "=SUBSTITUTE(A1, \"旧\", \"新\")",
                summary: "替换指定子字符串",
            },
            FunctionEntry {
                name: "TRIM",
                template: "=TRIM(A1)",
                summary: "去除首尾及多余空格",
            },
            FunctionEntry {
                name: "TEXT",
                template: "=TEXT(A1, \"#,##0.00\")",
                summary: "按指定格式转换为文本",
            },
        ],
    },
    FunctionCategory {
        id: "datetime",
        label: "日期与时间",
        entries: &[
            FunctionEntry {
                name: "TODAY",
                template: "=TODAY()",
                summary: "返回当前日期",
            },
            FunctionEntry {
                name: "NOW",
                template: "=NOW()",
                summary: "返回当前日期和时间",
            },
            FunctionEntry {
                name: "DATE",
                template: "=DATE(2026, 12, 1)",
                summary: "由年月日构造日期序列号",
            },
            FunctionEntry {
                name: "DATEDIF",
                template: "=DATEDIF(A1, B1, \"D\")",
                summary: "计算两日期间隔天/月/年",
            },
            FunctionEntry {
                name: "EDATE",
                template: "=EDATE(A1, 3)",
                summary: "前后偏移指定月数",
            },
            FunctionEntry {
                name: "EOMONTH",
                template: "=EOMONTH(A1, 0)",
                summary: "返回当月或偏移月末日期",
            },
            FunctionEntry {
                name: "NETWORKDAYS",
                template: "=NETWORKDAYS(A1, B1)",
                summary: "统计两个日期间的工作日数",
            },
        ],
    },
    FunctionCategory {
        id: "lookup",
        label: "查找与引用",
        entries: &[
            FunctionEntry {
                name: "XLOOKUP",
                template: "=XLOOKUP(A2, D2:D10, E2:E10, \"未找到\")",
                summary: "现代双向精准查找",
            },
            FunctionEntry {
                name: "VLOOKUP",
                template: "=VLOOKUP(A2, D2:F10, 2, FALSE)",
                summary: "按首列纵向查找",
            },
            FunctionEntry {
                name: "INDEX",
                template: "=INDEX(A2:C10, 2, 1)",
                summary: "按行列序号取值",
            },
            FunctionEntry {
                name: "MATCH",
                template: "=MATCH(A2, D2:D10, 0)",
                summary: "返回匹配项相对位置",
            },
            FunctionEntry {
                name: "CHOOSE",
                template: "=CHOOSE(A1, \"方案A\", \"方案B\")",
                summary: "按索引从列表选值",
            },
            FunctionEntry {
                name: "HLOOKUP",
                template: "=HLOOKUP(A2, A1:F4, 2, FALSE)",
                summary: "按首行横向查找",
            },
        ],
    },
    FunctionCategory {
        id: "math_array",
        label: "数学与动态数组",
        entries: &[
            FunctionEntry {
                name: "FILTER",
                template: "=FILTER(A2:C10, C2:C10>100)",
                summary: "按条件动态筛选溢出区域",
            },
            FunctionEntry {
                name: "UNIQUE",
                template: "=UNIQUE(A2:A20)",
                summary: "提取唯一值动态数组",
            },
            FunctionEntry {
                name: "SORT",
                template: "=SORT(A2:C10, 2, -1)",
                summary: "动态排序并溢出结果",
            },
            FunctionEntry {
                name: "SORTBY",
                template: "=SORTBY(A2:C10, C2:C10, -1)",
                summary: "按关联列动态排序",
            },
            FunctionEntry {
                name: "SEQUENCE",
                template: "=SEQUENCE(10, 1, 1, 1)",
                summary: "生成连续数字矩阵",
            },
            FunctionEntry {
                name: "SUMPRODUCT",
                template: "=SUMPRODUCT(A2:A10, B2:B10)",
                summary: "数组对应相乘再求和",
            },
            FunctionEntry {
                name: "ROUND",
                template: "=ROUND(A1, 2)",
                summary: "四舍五入至指定位数",
            },
            FunctionEntry {
                name: "SUBTOTAL",
                template: "=SUBTOTAL(9, B2:B20)",
                summary: "忽略隐藏行执行汇总",
            },
            FunctionEntry {
                name: "COUNTIFS",
                template: "=COUNTIFS(A2:A10, \">0\")",
                summary: "多条件计数",
            },
        ],
    },
];

/// Render a categorized Excel function dropdown popover menu.
pub fn function_category_menu<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    category: &'static FunctionCategory,
    on_insert: impl Fn(&'static FunctionEntry) -> M + 'a,
) -> Element<'a, M> {
    let mut list = Column::new().spacing(2).padding(6);
    list = list.push(container(ui.label(category.label, 11.0, T::SecondaryText)).padding([2, 6]));
    for entry in category.entries {
        let theme = ui.clone();
        let row_btn = button(
            column![
                row![
                    ui.label(entry.name, 12.0, T::ImportantText),
                    Space::new().width(Length::Fill),
                    ui.label(entry.summary, 10.5, T::SecondaryText),
                ]
                .align_y(Alignment::Center),
                ui.label(entry.template, 10.0, T::FileExcel),
            ]
            .spacing(1),
        )
        .width(Length::Fill)
        .padding([4, 6])
        .on_press(on_insert(entry))
        .style(move |_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: hover.then(|| theme.color(T::Hover).into()),
                text_color: theme.color(T::ImportantText),
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        });
        list = list.push(row_btn);
    }
    container(scrollable(list).height(Length::Shrink))
        .width(Length::Fixed(276.0))
        .max_height(310.0)
        .into()
}

/// Curated 10-slot workbook/document theme palette for Excel「页面」and Word「页面布局」.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkbookThemePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub slots: [[u8; 3]; 10],
}

pub const WORKBOOK_THEME_PRESETS: &[WorkbookThemePreset] = &[
    WorkbookThemePreset {
        id: "wenlan_corporate",
        label: "文澜商务 · 默认",
        slots: [
            [255, 255, 255],
            [15, 23, 42],
            [241, 245, 249],
            [51, 65, 85],
            [30, 64, 175],
            [30, 97, 70],
            [181, 74, 46],
            [89, 62, 138],
            [15, 118, 110],
            [217, 119, 6],
        ],
    },
    WorkbookThemePreset {
        id: "emerald_finance",
        label: "青松财务",
        slots: [
            [255, 255, 255],
            [15, 36, 29],
            [236, 253, 245],
            [51, 84, 73],
            [30, 97, 70],
            [16, 185, 129],
            [15, 118, 110],
            [30, 64, 175],
            [100, 116, 139],
            [217, 119, 6],
        ],
    },
    WorkbookThemePreset {
        id: "terracotta_report",
        label: "暖陶经营",
        slots: [
            [255, 253, 251],
            [39, 28, 25],
            [254, 243, 236],
            [92, 71, 66],
            [181, 74, 46],
            [217, 119, 6],
            [35, 75, 122],
            [124, 45, 18],
            [87, 83, 78],
            [13, 148, 136],
        ],
    },
    WorkbookThemePreset {
        id: "office_classic",
        label: "经典办公",
        slots: [
            [255, 255, 255],
            [0, 0, 0],
            [231, 230, 230],
            [68, 84, 106],
            [68, 114, 196],
            [237, 125, 49],
            [165, 165, 165],
            [255, 192, 0],
            [91, 155, 213],
            [112, 173, 71],
        ],
    },
    WorkbookThemePreset {
        id: "xuan_ink",
        label: "宣纸墨韵",
        slots: [
            [250, 247, 240],
            [44, 38, 32],
            [242, 236, 225],
            [92, 82, 72],
            [35, 75, 122],
            [140, 90, 60],
            [63, 98, 18],
            [107, 58, 91],
            [120, 113, 108],
            [180, 83, 9],
        ],
    },
];

/// Render the 5-theme workbook color scheme picker popover.
pub fn theme_scheme_menu<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    active_slots: [[u8; 3]; 10],
    on_pick: impl Fn(&'static WorkbookThemePreset) -> M + 'a,
) -> Element<'a, M> {
    let mut col = Column::new().padding(6).spacing(4);
    col = col.push(container(ui.label("文档主题色方案", 11.0, T::SecondaryText)).padding([2, 6]));
    for preset in WORKBOOK_THEME_PRESETS {
        let is_active = preset.slots[4..10] == active_slots[4..10];
        let mut chips = Row::new().spacing(2);
        for rgb in &preset.slots[4..10] {
            let c = Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
            chips = chips.push(
                container(Space::new().width(12).height(12)).style(move |_| container::Style {
                    background: Some(c.into()),
                    border: Border {
                        radius: 2.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }
        let theme = ui.clone();
        col = col.push(
            button(
                row![
                    chips,
                    ui.label(preset.label, 11.5, T::ImportantText),
                    Space::new().width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 6])
            .on_press(on_pick(preset))
            .style(move |_, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if is_active {
                        Some(theme.color(T::Selected).into())
                    } else if hover {
                        Some(theme.color(T::Hover).into())
                    } else {
                        None
                    },
                    text_color: theme.color(T::ImportantText),
                    border: Border {
                        color: theme.color(if is_active { T::Focus } else { T::Border }),
                        width: if is_active { 1.0 } else { 0.0 },
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }
            }),
        );
    }
    container(col).width(Length::Fixed(230.0)).into()
}

/// Inline Word paragraph style card preset for Word「开始」Ribbon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WordStylePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub font_pt: u16,
    pub bold: bool,
    pub color_rgb: Option<[u8; 3]>,
    pub preview_size: f32,
}

pub const WORD_STYLE_PRESETS: &[WordStylePreset] = &[
    WordStylePreset {
        id: "normal",
        label: "正文",
        font_pt: 11,
        bold: false,
        color_rgb: None,
        preview_size: 11.5,
    },
    WordStylePreset {
        id: "heading1",
        label: "标题 1",
        font_pt: 18,
        bold: true,
        color_rgb: Some([30, 64, 175]),
        preview_size: 14.0,
    },
    WordStylePreset {
        id: "heading2",
        label: "标题 2",
        font_pt: 14,
        bold: true,
        color_rgb: Some([35, 75, 122]),
        preview_size: 12.5,
    },
    WordStylePreset {
        id: "heading3",
        label: "标题 3",
        font_pt: 12,
        bold: true,
        color_rgb: Some([51, 65, 85]),
        preview_size: 11.5,
    },
    WordStylePreset {
        id: "quote",
        label: "引用",
        font_pt: 11,
        bold: false,
        color_rgb: Some([71, 85, 105]),
        preview_size: 11.0,
    },
];

/// Render WPS-style inline clickable typography preview cards inside Word「开始」Ribbon.
pub fn word_style_strip<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    active_id: Option<&str>,
    accent: T,
    on_pick: impl Fn(&'static WordStylePreset) -> M + 'a,
) -> Element<'a, M> {
    let mut strip = Row::new().spacing(4).align_y(Alignment::Center);
    for preset in WORD_STYLE_PRESETS {
        let active = active_id == Some(preset.id);
        let preview_color = preset
            .color_rgb
            .map(|[r, g, b]| Color::from_rgb8(r, g, b))
            .unwrap_or_else(|| ui.color(T::ImportantText));
        let theme = ui.clone();
        let card = button(
            column![
                iced::widget::text("Aa")
                    .size(preset.preview_size)
                    .color(preview_color),
                ui.label(preset.label, 10.0, T::SecondaryText),
            ]
            .align_x(Alignment::Center)
            .spacing(1),
        )
        .width(Length::Fixed(48.0))
        .height(Length::Fixed(42.0))
        .padding([3, 2])
        .on_press(on_pick(preset))
        .style(move |_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(
                    theme
                        .color(if active {
                            T::Selected
                        } else if hover {
                            T::SurfaceMuted
                        } else {
                            T::Paper
                        })
                        .into(),
                ),
                text_color: theme.color(T::ImportantText),
                border: Border {
                    color: theme.color(if active { accent } else { T::Border }),
                    width: if active { 1.5 } else { 1.0 },
                    radius: 5.0.into(),
                },
                ..Default::default()
            }
        });
        strip = strip.push(card);
    }
    strip.into()
}

/// Generic key-value menu choice for line spacing, margins, paper sizes, columns, etc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuChoice<V: Copy> {
    pub label: &'static str,
    pub detail: &'static str,
    pub value: V,
}

/// Standard Word line-spacing multipliers in hundredths (`100` = 1.0x, `150` = 1.5x).
pub const LINE_SPACING_CHOICES: &[MenuChoice<u16>] = &[
    MenuChoice {
        label: "单倍行距",
        detail: "1.0×",
        value: 100,
    },
    MenuChoice {
        label: "1.15 倍行距",
        detail: "1.15×",
        value: 115,
    },
    MenuChoice {
        label: "1.5 倍行距",
        detail: "1.5×",
        value: 150,
    },
    MenuChoice {
        label: "双倍行距",
        detail: "2.0×",
        value: 200,
    },
    MenuChoice {
        label: "2.5 倍行距",
        detail: "2.5×",
        value: 250,
    },
];

/// Standard Excel/Word page margin presets (millimeters `(top_bottom, left_right)`).
pub const MARGIN_PRESET_CHOICES: &[MenuChoice<(u16, u16)>] = &[
    MenuChoice {
        label: "常规",
        detail: "上下 25mm · 左右 25mm",
        value: (25, 25),
    },
    MenuChoice {
        label: "窄边距",
        detail: "上下 12mm · 左右 12mm",
        value: (12, 12),
    },
    MenuChoice {
        label: "适中",
        detail: "上下 25mm · 左右 19mm",
        value: (25, 19),
    },
    MenuChoice {
        label: "宽边距",
        detail: "上下 25mm · 左右 50mm",
        value: (25, 50),
    },
];

/// Standard paper size presets (`(width_mm, height_mm)`).
pub const PAPER_SIZE_CHOICES: &[MenuChoice<(u16, u16)>] = &[
    MenuChoice {
        label: "A4",
        detail: "210 × 297 mm",
        value: (210, 297),
    },
    MenuChoice {
        label: "A3",
        detail: "297 × 420 mm",
        value: (297, 420),
    },
    MenuChoice {
        label: "A5",
        detail: "148 × 210 mm",
        value: (148, 210),
    },
    MenuChoice {
        label: "Letter",
        detail: "216 × 279 mm",
        value: (216, 279),
    },
];

/// Render a clean single-column choice list inside a `ui::popover`.
pub fn choice_menu<'a, V: Copy + PartialEq + 'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    choices: &'a [MenuChoice<V>],
    current: Option<V>,
    width: f32,
    on_pick: impl Fn(V) -> M + 'a,
) -> Element<'a, M> {
    let mut col = Column::new().padding(5).spacing(2);
    for item in choices {
        let selected = current == Some(item.value);
        let theme = ui.clone();
        let btn = button(
            row![
                ui.label(if selected { "✓" } else { " " }, 11.0, T::Focus),
                ui.label(item.label, 12.0, T::ImportantText),
                Space::new().width(Length::Fill),
                ui.label(item.detail, 10.5, T::SecondaryText),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([5, 6])
        .on_press(on_pick(item.value))
        .style(move |_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if selected {
                    Some(theme.color(T::Selected).into())
                } else if hover {
                    Some(theme.color(T::Hover).into())
                } else {
                    None
                },
                text_color: theme.color(T::ImportantText),
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        });
        col = col.push(btn);
    }
    container(col).width(Length::Fixed(width)).into()
}

/// One distinct value entry inside an Excel column-header AutoFilter checklist popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterChecklistItem {
    pub label: String,
    pub count: usize,
    pub checked: bool,
}

/// Case-insensitive substring filter for `filter_checklist_popover`.
pub fn matching_filter_indices(items: &[FilterChecklistItem], search: &str) -> Vec<usize> {
    let needle = search.trim().to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| needle.is_empty() || item.label.to_lowercase().contains(&needle))
        .map(|(i, _)| i)
        .collect()
}

/// Render a WPS/Excel column-header AutoFilter popover with sort, search, multi-select checkboxes,
/// clear, and apply buttons.
#[allow(clippy::too_many_arguments)]
pub fn filter_checklist_popover<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    column_label: &str,
    search: &str,
    items: &'a [FilterChecklistItem],
    on_search: impl Fn(String) -> M + 'a,
    on_toggle_all: M,
    on_toggle_item: impl Fn(usize) -> M + 'a,
    on_sort_asc: M,
    on_sort_desc: M,
    on_clear: M,
    on_apply: M,
) -> Element<'a, M> {
    let visible = matching_filter_indices(items, search);
    let all_checked = !visible.is_empty() && visible.iter().all(|&i| items[i].checked);

    let mut list = Column::new().spacing(2);
    list = list.push(checklist_row(
        ui,
        "全选",
        Some(visible.len()),
        all_checked,
        on_toggle_all,
    ));
    for idx in visible {
        let item = &items[idx];
        let display = if item.label.is_empty() {
            "(空白)"
        } else {
            item.label.as_str()
        };
        list = list.push(checklist_row(
            ui,
            display,
            Some(item.count),
            item.checked,
            on_toggle_item(idx),
        ));
    }

    let search_input = text_input("搜索值...", search)
        .on_input(on_search)
        .size(11.5)
        .padding([4, 6]);

    let body = column![
        ui.label(format!("筛选列 · {column_label}"), 11.0, T::SecondaryText),
        row![
            ui.action("升序 A→Z", on_sort_asc, Button::Outline)
                .width(Length::Fill)
                .padding([3, 6]),
            ui.action("降序 Z→A", on_sort_desc, Button::Outline)
                .width(Length::Fill)
                .padding([3, 6]),
        ]
        .spacing(4),
        search_input,
        container(scrollable(list).height(Length::Fixed(164.0)))
            .width(Length::Fill)
            .padding(4)
            .style(move |_| ui.panel(T::Paper, Some(T::Border), 4.0, false)),
        row![
            ui.action("清除筛选", on_clear, Button::Plain)
                .padding([4, 8]),
            Space::new().width(Length::Fill),
            ui.action("确定", on_apply, Button::Primary)
                .padding([4, 12]),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(6)
    .padding(8);

    container(body).width(Length::Fixed(236.0)).into()
}

fn checklist_row<'a, M: Clone + 'a>(
    ui: &'a UiTheme,
    label: &str,
    count: Option<usize>,
    checked: bool,
    on_press: M,
) -> Element<'a, M> {
    let t_box = ui.clone();
    let box_el = container(if checked {
        ui.label("✓", 10.0, T::OnPrimary)
    } else {
        ui.label("", 10.0, T::Text)
    })
    .width(Length::Fixed(14.0))
    .height(Length::Fixed(14.0))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(move |_| container::Style {
        background: Some(
            t_box
                .color(if checked { T::FileExcel } else { T::Paper })
                .into(),
        ),
        border: Border {
            color: t_box.color(if checked {
                T::FileExcel
            } else {
                T::StrongBorder
            }),
            width: 1.0,
            radius: 3.0.into(),
        },
        ..Default::default()
    });

    let mut content = row![box_el, ui.label(label.to_owned(), 11.5, T::ImportantText)]
        .spacing(6)
        .align_y(Alignment::Center);
    if let Some(n) = count {
        content = content
            .push(Space::new().width(Length::Fill))
            .push(ui.label(format!("{n}"), 10.5, T::SecondaryText));
    }

    let theme = ui.clone();
    button(content)
        .width(Length::Fill)
        .padding([3, 4])
        .on_press(on_press)
        .style(move |_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: hover.then(|| theme.color(T::Hover).into()),
                text_color: theme.color(T::ImportantText),
                border: Border {
                    radius: 3.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wps_presets_and_filter_search_are_complete_and_valid() {
        assert_eq!(CELL_STYLE_PRESETS.len(), 12);
        assert_eq!(FUNCTION_CATEGORIES.len(), 7);
        assert_eq!(WORKBOOK_THEME_PRESETS.len(), 5);
        assert_eq!(WORD_STYLE_PRESETS.len(), 5);

        let total_fns: usize = FUNCTION_CATEGORIES.iter().map(|c| c.entries.len()).sum();
        assert!(total_fns >= 50);
        for cat in FUNCTION_CATEGORIES {
            for entry in cat.entries {
                assert!(
                    entry.template.starts_with('='),
                    "function template must start with '=': {}",
                    entry.name
                );
                assert!(!entry.summary.is_empty());
            }
        }

        let items = vec![
            FilterChecklistItem {
                label: "华东区".into(),
                count: 12,
                checked: true,
            },
            FilterChecklistItem {
                label: "华北区".into(),
                count: 5,
                checked: false,
            },
            FilterChecklistItem {
                label: "Alpha".into(),
                count: 3,
                checked: true,
            },
        ];
        assert_eq!(matching_filter_indices(&items, ""), vec![0, 1, 2]);
        assert_eq!(matching_filter_indices(&items, "华东"), vec![0]);
        assert_eq!(matching_filter_indices(&items, "alpha"), vec![2]);
    }
}
