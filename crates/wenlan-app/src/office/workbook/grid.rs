use super::super::entry::Entry;
use super::*;
use crate::ui::{Button, text_input};
use iced::{
    Event, Point, Rectangle, Size, mouse,
    widget::{
        self, Action, Column, Row, Space,
        canvas::{Frame, Geometry, Program, Stroke, Text},
        row, stack,
    },
};
use std::time::Instant;
use wenlan_calc::style::Horizontal;
#[derive(Clone, Copy)]
struct Axis {
    rank: u32,
    start: f32,
    size: f32,
}
struct Axes {
    rows: Vec<Axis>,
    cols: Vec<Axis>,
}
impl Book {
    fn focus_bounds(&self, axes: &Axes) -> Option<Rectangle> {
        let mut bounds = axes.cell(self.focus)?;
        if let Some(m) = self
            .sheet()
            .merges
            .iter()
            .find(|m| m.contains(self.focus.0, self.focus.1))
        {
            bounds.width = axes
                .cols
                .iter()
                .filter(|c| (m.left..=m.right).contains(&c.rank))
                .map(|c| c.size)
                .sum();
            bounds.height = axes
                .rows
                .iter()
                .filter(|r| (m.top..=m.bottom).contains(&r.rank))
                .map(|r| r.size)
                .sum();
        }
        Some(bounds)
    }
    fn axes(&self, size: Size) -> Axes {
        let s = self.sheet();
        let z = f32::from(self.zoom) / 100.;
        let axis = |col: bool| {
            let (mut x, limit, frozen, first, max) = if col {
                (
                    46.,
                    size.width,
                    s.pane.as_ref().map_or(0, |p| p.columns),
                    self.left,
                    MAX_COLUMNS,
                )
            } else {
                (
                    24.,
                    size.height,
                    s.pane.as_ref().map_or(0, |p| p.rows),
                    self.top,
                    MAX_ROWS,
                )
            };
            let mut entries = Vec::new();
            let mut ranks = (0..frozen.min(max)).chain(first.max(frozen)..max);
            while x < limit {
                let Some(rank) = ranks.next() else { break };
                let extent = if col {
                    let v = s.columns.iter().find(|v| v.first <= rank && rank <= v.last);
                    if v.is_some_and(|v| v.hidden) {
                        continue;
                    }
                    (v.and_then(|v| v.width)
                        .or(s.default_column_width)
                        .unwrap_or(13.)
                        * 7.
                        + 5.) as f32
                } else {
                    let v = s.rows.get(&rank);
                    if v.is_some_and(|v| v.hidden) {
                        continue;
                    }
                    if let Some(f) = &s.filter
                        && rank > f.area.top
                        && rank <= f.area.bottom
                        && !f.values.iter().all(|(c, values)| {
                            values.contains(
                                &s.cells
                                    .get(&(rank, c + f.area.left))
                                    .map(|v| v.value.to_string())
                                    .unwrap_or_default(),
                            )
                        })
                    {
                        continue;
                    }
                    (v.and_then(|v| v.height)
                        .or(s.default_row_height)
                        .unwrap_or(18.)
                        / 0.75) as f32
                };
                let sz = (extent * z).max(6.);
                entries.push(Axis {
                    rank,
                    start: x,
                    size: sz,
                });
                x += sz;
            }
            entries
        };
        Axes {
            rows: axis(false),
            cols: axis(true),
        }
    }
    pub fn view<'a>(&'a self, ui: &'a UiTheme, entry: Option<&'a Entry>) -> Element<'a, Message> {
        let send = Message::Sheet;
        let val = entry
            .map(|e| e.editor.committed().to_owned())
            .unwrap_or_else(|| self.value());
        let formula: Element<_> = if let Some(e) = entry.filter(|_| !self.inline) {
            e.view(ui)
        } else {
            widget::mouse_area(
                container(ui.label(
                    if val.is_empty() { " ".into() } else { val },
                    14.,
                    T::ImportantText,
                ))
                .width(Fill)
                .center_y(Fill)
                .padding([0, 5]),
            )
            .on_press(send(SheetEvent::Edit(false)))
            .into()
        };
        let bar = row![
            text_input("名称框", &self.name)
                .on_input(|s| Message::Sheet(SheetEvent::Address(s)))
                .on_submit(send(SheetEvent::Jump))
                .size(13)
                .padding([2, 6])
                .width(88),
            ui.action("×", send(SheetEvent::Cancel), Button::Plain)
                .padding([1, 6]),
            ui.action("✓", send(SheetEvent::Commit), Button::Plain)
                .padding([1, 6]),
            ui.action(
                "ƒx",
                send(SheetEvent::Cmd(SheetCmd::Functions)),
                Button::Plain
            )
            .padding([1, 6]),
            container(formula)
                .width(Fill)
                .height(26)
                .style(move |_| ui.panel(T::Paper, Some(T::Border), 0., false))
        ]
        .align_y(iced::Alignment::Center)
        .spacing(3)
        .padding([1, 5])
        .height(30);
        let grid = widget::responsive(move |size| {
            let surface = widget::canvas(Grid { book: self, ui })
                .width(Fill)
                .height(Fill);
            let mut layers = stack![surface];
            if let Some(e) = entry.filter(|_| self.inline)
                && let Some(b) = self.focus_bounds(&self.axes(size))
            {
                layers = layers.push(
                    widget::pin(container(e.field(ui, true)).width(b.width).height(b.height))
                        .position(b.position()),
                );
            }
            layers.into()
        });
        let mut tabs = Row::new().align_y(iced::Alignment::Center).spacing(3);
        for (i, s) in self.data.book.sheets.iter().enumerate() {
            tabs = tabs.push(
                widget::mouse_area(
                    ui.action(
                        &s.name,
                        send(SheetEvent::Tab(i)),
                        if i == self.active {
                            Button::Active
                        } else {
                            Button::Plain
                        },
                    )
                    .padding([3, 12]),
                )
                .on_right_press(Message::Context(ContextTarget::SheetTab(i))),
            );
        }
        if !self.restricted {
            use crate::ui::UiIcon as U;
            for (icon, label, cmd, enabled) in [
                (U::SheetAdd, "新建工作表", SheetCmd::Add, true),
                (U::SheetRename, "重命名当前工作表", SheetCmd::Rename, true),
                (
                    U::SheetDelete,
                    "删除当前工作表",
                    SheetCmd::Delete,
                    self.sheet_count() > 1,
                ),
            ] {
                tabs = tabs.push(Preview::tool(
                    ui,
                    icon,
                    label,
                    enabled.then_some(send(SheetEvent::Cmd(cmd))),
                ));
            }
        }
        if let Some(name) = &self.rename {
            tabs = tabs
                .push(
                    text_input("工作表名称", name)
                        .id("office-sheet-name")
                        .on_input(|s| Message::Sheet(SheetEvent::Name(s)))
                        .on_submit(send(SheetEvent::Rename))
                        .width(140),
                )
                .push(ui.action("确定", send(SheetEvent::Rename), Button::Outline));
        }
        let mut all = Column::new();
        if self.functions {
            let catalog = wenlan_calc::formula::SUPPORTED_FUNCTIONS;
            all = all.push(
                row![
                    ui.label(
                        format!("函数库 · {} 个函数", catalog.len()),
                        13.,
                        T::ImportantText
                    ),
                    widget::pick_list(catalog, None::<&str>, |name| Message::Sheet(
                        SheetEvent::Function(name)
                    ))
                    .placeholder("选择函数")
                    .text_size(13)
                ]
                .align_y(iced::Alignment::Center)
                .spacing(8)
                .padding([4, 8]),
            );
        }
        let choices = self.validation_choices();
        if !choices.is_empty() {
            all = all.push(
                row![
                    ui.label("有效值", 12., T::SecondaryText),
                    iced::widget::pick_list(choices, None::<String>, |s| Message::Sheet(
                        SheetEvent::ValidationValue(s)
                    ))
                    .placeholder("选择列表值")
                    .text_size(12)
                ]
                .spacing(5),
            );
        }
        if self.restricted {
            all = all.push(
                row![
                    ui.label(
                        "宏已禁用 · 可编辑常量单元格，保存时保留 VBA 项目",
                        12.,
                        T::SecondaryText
                    ),
                    ui.action(
                        "查看 VBA",
                        send(SheetEvent::Cmd(SheetCmd::Vba)),
                        Button::Plain
                    )
                ]
                .spacing(10)
                .align_y(iced::Alignment::Center)
                .padding([2, 8]),
            );
        }
        if self.show_vba
            && let Some(code) = &self.vba
        {
            all = all.push(scrollable(ui.label(code.as_str(), 13., T::ImportantText)).height(130));
        }
        let mut workspace = row![grid].height(Fill);
        if self.inspecting {
            workspace = workspace.push(self.inspection(ui));
        }
        all.push(bar)
            .push(workspace)
            .push(
                row![
                    widget::scrollable(tabs)
                        .direction(widget::scrollable::Direction::Horizontal(Default::default()))
                        .width(Fill),
                    Space::new().width(5)
                ]
                .height(31),
            )
            .into()
    }
}
impl Axes {
    fn cell(&self, p: Pos) -> Option<Rectangle> {
        let row = self.rows.iter().find(|a| a.rank == p.0)?;
        let col = self.cols.iter().find(|a| a.rank == p.1)?;
        Some(Rectangle {
            x: col.start,
            y: row.start,
            width: col.size,
            height: row.size,
        })
    }
    fn hit(&self, p: Point) -> Option<Pos> {
        let hit = |range: &[Axis], px: f32| {
            range
                .iter()
                .find(|v| px >= v.start && px < v.start + v.size)
                .map(|v| v.rank)
        };
        Some((hit(&self.rows, p.y)?, hit(&self.cols, p.x)?))
    }
    fn edge(&self, p: Point) -> Option<(bool, Axis)> {
        let (c, axis, at) = if p.y < 24. {
            (true, &self.cols, p.x)
        } else if p.x < 46. {
            (false, &self.rows, p.y)
        } else {
            return None;
        };
        axis.iter()
            .find(|v| (at - v.start - v.size).abs() < 5.)
            .map(|v| (c, *v))
    }
}
#[derive(Clone, Copy)]
enum Drag {
    Select,
    Fill,
    Resize(bool, Axis),
}
#[derive(Default)]
struct State {
    drag: Option<Drag>,
    click: Option<(Pos, Instant)>,
}
struct Grid<'a> {
    book: &'a Book,
    ui: &'a UiTheme,
}
impl Program<Message> for Grid<'_> {
    type State = State;
    fn update(
        &self,
        s: &mut State,
        event: &Event,
        b: Rectangle,
        cur: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let p = cur.position_in(b);
        let ax = self.book.axes(b.size());
        let m = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                return Some(
                    Action::publish(Message::Context(ContextTarget::Grid(ax.hit(p?)?)))
                        .and_capture(),
                );
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = p?;
                if let Some((c, a)) = ax.edge(p) {
                    s.drag = Some(Drag::Resize(c, a));
                    return Some(Action::capture());
                }
                if self.book.focus_bounds(&ax).is_some_and(|r| {
                    (p.x - r.x - r.width).abs() < 6. && (p.y - r.y - r.height).abs() < 6.
                }) {
                    s.drag = Some(Drag::Fill);
                    return Some(Action::capture());
                }
                let pos = ax.hit(p)?;
                let double = s
                    .click
                    .is_some_and(|(last, t)| pos == last && t.elapsed().as_millis() < 420);
                s.click = Some((pos, Instant::now()));
                s.drag = Some(Drag::Select);
                if double {
                    SheetEvent::Edit(true)
                } else {
                    SheetEvent::Select(pos, false)
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
                if matches!(s.drag, Some(Drag::Select)) =>
            {
                let pos = ax.hit(p?)?;
                if pos == self.book.focus {
                    return None;
                }
                SheetEvent::Select(pos, true)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let drag = s.drag.take()?;
                let p = cur.position_from(b.position())?;
                match drag {
                    Drag::Fill => SheetEvent::FillTo(ax.hit(p)?),
                    Drag::Resize(c, a) => SheetEvent::Resize(
                        c,
                        a.rank,
                        ((if c { p.x } else { p.y }) - a.start)
                            / (f32::from(self.book.zoom) / 100.),
                    ),
                    Drag::Select => return None,
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if p.is_some() => {
                let (x, y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (*x * 3., *y * 3.),
                    mouse::ScrollDelta::Pixels { x, y } => (*x / 15., *y / 15.),
                };
                SheetEvent::Scroll(-y.round() as i32, -x.round() as i32)
            }
            _ => return None,
        };
        Some(Action::publish(Message::Sheet(m)).and_capture())
    }
    fn mouse_interaction(&self, _: &State, b: Rectangle, c: mouse::Cursor) -> mouse::Interaction {
        match c
            .position_in(b)
            .and_then(|p| self.book.axes(b.size()).edge(p))
        {
            Some((true, _)) => mouse::Interaction::ResizingHorizontally,
            Some(_) => mouse::Interaction::ResizingVertically,
            None => mouse::Interaction::Crosshair,
        }
    }
    fn draw(
        &self,
        _: &State,
        renderer: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let book = self.book;
        let s = book.sheet();
        let ui = self.ui;
        let mut frame = Frame::new(renderer, b.size());
        let axes = book.axes(b.size());
        let area = book.area();
        let mut rules = self
            .book
            .data
            .book
            .conditional_rules(self.book.active)
            .iter()
            .collect::<Vec<_>>();
        rules.sort_by_key(|r| r.priority);
        frame.fill_rectangle(Point::ORIGIN, b.size(), UiTheme::document_color(T::Paper));
        let frame_size = b.size();
        let put = |f: &mut Frame,
                   content: String,
                   b: Rectangle,
                   size: f32,
                   color: iced::Color,
                   font: iced::Font,
                   align: iced::alignment::Horizontal| {
            let Some(clip) = b.intersection(&Rectangle::with_size(frame_size)) else {
                return;
            };
            if clip.height < size {
                return;
            }
            f.with_clip(clip, |f| {
                f.fill_text(Text {
                    content,
                    position: Point::new(
                        b.x + match align {
                            iced::alignment::Horizontal::Right => b.width - 4.,
                            iced::alignment::Horizontal::Center => b.width / 2.,
                            _ => 4.,
                        },
                        b.y + b.height / 2.,
                    ),
                    size: size.into(),
                    color,
                    font,
                    align_x: align.into(),
                    align_y: iced::alignment::Vertical::Center,
                    shaping: iced::widget::text::Shaping::Advanced,
                    ..Default::default()
                })
            });
        };
        let mut selected = None;
        for r in &axes.rows {
            for c in &axes.cols {
                let pos = (r.rank, c.rank);
                let mut rect = Rectangle {
                    x: c.start,
                    y: r.start,
                    width: c.size,
                    height: r.size,
                };
                if let Some(m) = s.merges.iter().find(|m| m.contains(r.rank, c.rank)) {
                    if pos != (m.top, m.left) {
                        continue;
                    }
                    rect.width = axes
                        .cols
                        .iter()
                        .filter(|v| (m.left..=m.right).contains(&v.rank))
                        .map(|v| v.size)
                        .sum();
                    rect.height = axes
                        .rows
                        .iter()
                        .filter(|v| (m.top..=m.bottom).contains(&v.rank))
                        .map(|v| v.size)
                        .sum();
                }
                let cell = s.cells.get(&pos);
                let xf = cell.and_then(|c| book.data.book.styles.get(c.style));
                let overlay = book.effective_colors(pos, &rules);
                let content_color = |rgb: [u8; 3]| iced::Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
                let bg = if area.contains(r.rank, c.rank)
                    && (area.top != area.bottom || area.left != area.right)
                {
                    Some(UiTheme::document_color(T::Selected))
                } else {
                    overlay
                        .fill
                        .or_else(|| xf.and_then(|x| x.style.fill))
                        .map(content_color)
                };
                if let Some(color) = bg {
                    frame.fill_rectangle(rect.position(), rect.size(), color);
                }
                frame.stroke_rectangle(
                    rect.position(),
                    rect.size(),
                    Stroke::default()
                        .with_color(ui.color(T::Border))
                        .with_width(0.6),
                );
                if let Some(v) = cell {
                    let default = Default::default();
                    let style = xf.map(|v| &v.style).unwrap_or(&default);
                    let value = super::super::sheets::cell_value(v, xf);
                    let align = match style.horizontal {
                        Some(Horizontal::Center) => iced::alignment::Horizontal::Center,
                        Some(Horizontal::Right) => iced::alignment::Horizontal::Right,
                        None if matches!(v.value, Scalar::Number(_)) => {
                            iced::alignment::Horizontal::Right
                        }
                        _ => iced::alignment::Horizontal::Left,
                    };
                    put(
                        &mut frame,
                        value,
                        rect,
                        14. * f32::from(book.zoom) / 100.,
                        overlay
                            .color
                            .or(style.color)
                            .map(content_color)
                            .unwrap_or(UiTheme::document_color(T::ImportantText)),
                        iced::Font {
                            weight: if style.bold == Some(true) {
                                iced::font::Weight::Bold
                            } else {
                                iced::font::Weight::Normal
                            },
                            ..iced::Font::with_name("Microsoft YaHei UI")
                        },
                        align,
                    );
                }
                if let Some(rule) = book.validation(pos) {
                    put(
                        &mut frame,
                        if rule.kind == "list" { "▾" } else { "◆" }.into(),
                        rect,
                        10.,
                        UiTheme::document_color(T::FileExcel),
                        iced::Font::default(),
                        iced::alignment::Horizontal::Right,
                    );
                }
                if pos == book.focus {
                    selected = Some(rect);
                }
            }
        }
        frame.fill_rectangle(Point::ORIGIN, Size::new(b.width, 24.), ui.color(T::Sidebar));
        frame.fill_rectangle(
            Point::ORIGIN,
            Size::new(46., b.height),
            ui.color(T::Sidebar),
        );
        for (rank, rect, is_col) in axes
            .cols
            .iter()
            .map(|c| {
                (
                    c.rank,
                    Rectangle {
                        x: c.start,
                        y: 0.,
                        width: c.size,
                        height: 24.,
                    },
                    true,
                )
            })
            .chain(axes.rows.iter().map(|r| {
                (
                    r.rank,
                    Rectangle {
                        x: 0.,
                        y: r.start,
                        width: 46.,
                        height: r.size,
                    },
                    false,
                )
            }))
        {
            if (is_col && rank == book.focus.1) || (!is_col && rank == book.focus.0) {
                frame.fill_rectangle(rect.position(), rect.size(), ui.color(T::Selected));
            }
            put(
                &mut frame,
                if is_col {
                    super::super::sheets::column_name(rank)
                } else {
                    (rank + 1).to_string()
                },
                rect,
                12.,
                ui.color(T::SecondaryText),
                iced::Font::DEFAULT,
                iced::alignment::Horizontal::Center,
            );
        }
        if let Some(rect) = selected {
            frame.stroke_rectangle(
                rect.position(),
                rect.size(),
                Stroke::default()
                    .with_color(ui.color(T::FileExcel))
                    .with_width(2.),
            );
            frame.fill_rectangle(
                Point::new(rect.x + rect.width - 3., rect.y + rect.height - 3.),
                Size::new(6., 6.),
                ui.color(T::FileExcel),
            );
        }
        vec![frame.into_geometry()]
    }
}
