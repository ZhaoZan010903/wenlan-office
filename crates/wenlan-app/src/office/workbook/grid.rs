mod labels;
mod overlays;

use super::super::entry::Entry;
use super::*;
use crate::ui::{Button, text_input};
use iced::{
    Event, Point, Rectangle, Size, mouse,
    widget::{
        self, Action, Column, Row, Space,
        canvas::{Frame, Geometry, LineDash, Path, Program, Stroke, Text},
        row, stack,
    },
};
use std::time::Instant;
use wenlan_calc::style::{Border, CellStyle, Horizontal, Side, Vertical};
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
                    if self.workspace.headings { 46. } else { 0. },
                    size.width,
                    s.pane.as_ref().map_or(0, |p| p.columns),
                    self.left,
                    MAX_COLUMNS,
                )
            } else {
                (
                    if self.workspace.headings { 24. } else { 0. },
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
                        && productivity::rejected(s, f, rank)
                    {
                        continue;
                    }
                    let fixed = v.and_then(|v| v.height);
                    let mut height = (fixed.or(s.default_row_height).unwrap_or(18.) / 0.75) as f32;
                    if fixed.is_none() {
                        for (&(_, col), cell) in s.cells.range((rank, 0)..=(rank, MAX_COLUMNS - 1))
                        {
                            if let Some(xf) = self.data.book.styles.get(cell.style)
                                && xf.style.wrap_text == Some(true)
                            {
                                let width = s
                                    .columns
                                    .iter()
                                    .find(|v| v.first <= col && col <= v.last)
                                    .and_then(|v| v.width)
                                    .or(s.default_column_width)
                                    .unwrap_or(13.);
                                let size = xf.style.size.unwrap_or(10.5) as f32 / 0.75;
                                let text = super::super::sheets::formatted(
                                    cell,
                                    Some(xf),
                                    self.data.book.date1904,
                                )
                                .text;
                                height = height.max(
                                    wrap_lines(&text, (width as f32 * 7. + 1.).max(1.), size).len()
                                        as f32
                                        * size
                                        * 1.25
                                        + 4.,
                                );
                            }
                        }
                    }
                    height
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
                container(
                    ui.label(
                        val.split(['\r', '\n'])
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                        14.,
                        T::ImportantText,
                    ),
                )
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
                .clip(true)
                .style(move |_| ui.panel(T::Paper, Some(T::Border), 0., false))
        ]
        .align_y(iced::Alignment::Center)
        .spacing(3)
        .padding([1, 5])
        .height(30);
        let grid = widget::responsive(move |size| {
            let labels = labels::Labels::default();
            let surface = widget::canvas(Grid {
                book: self,
                ui,
                labels: labels.clone(),
            })
            .width(Fill)
            .height(Fill);
            let axes = self.axes(size);
            let mut layers = stack![surface, labels.element()];
            if self.workspace.page_preview
                || self.workspace.breaks
                || self
                    .data
                    .book
                    .objects
                    .charts
                    .iter()
                    .any(|c| c.sheet == self.sheet().id)
            {
                layers = layers.push(
                    widget::canvas(overlays::Objects { book: self, ui })
                        .width(Fill)
                        .height(Fill),
                );
            }
            if let Some((card, position)) = self.tools_overlay(ui, &axes, size) {
                layers = layers.push(widget::pin(card).position(position));
            }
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
        if let Some(v) = self.validation(self.focus) {
            let refs = v
                .ranges
                .iter()
                .map(|&a| {
                    if a.top == a.bottom && a.left == a.right {
                        address((a.top, a.left))
                    } else {
                        productivity::area_text(a)
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(prompt) = self.sheet().validation_prompts.get(&refs) {
                all = all.push(container(ui.label(prompt, 12., T::SecondaryText)).padding([2, 8]));
            }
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
        if self.workspace.formula_bar {
            all = all.push(bar);
        }
        all.push(workspace)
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
    software_group: std::cell::OnceCell<iced::advanced::graphics::cache::Group>,
    drag: Option<Drag>,
    click: Option<(Pos, Instant)>,
}
struct Grid<'a> {
    labels: labels::Labels,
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
                if self.book.workspace.headings
                    && let Some((c, a)) = ax.edge(p)
                {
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
                if self.book.sheet().filter.as_ref().is_some_and(|f| {
                    f.area.top == pos.0 && (f.area.left..=f.area.right).contains(&pos.1)
                }) && ax.cell(pos).is_some_and(|r| p.x >= r.x + r.width - 19.)
                {
                    return Some(
                        Action::publish(Message::Sheet(SheetEvent::OpenFilter(pos.1)))
                            .and_capture(),
                    );
                }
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
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                if s.drag.is_none() =>
            {
                let hovered = p
                    .and_then(|p| ax.hit(p))
                    .filter(|pos| self.book.sheet().notes.contains_key(pos));
                if hovered == self.book.workspace.hover_note {
                    return None;
                }
                SheetEvent::HoverNote(hovered)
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
        state: &State,
        renderer: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let book = self.book;
        let s = book.sheet();
        let ui = self.ui;
        let mut frame = Frame::new(renderer, b.size());
        self.labels.clear();
        let software = matches!(renderer, iced::Renderer::Secondary(_));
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
                   align: iced::alignment::Horizontal,
                   vertical: Vertical,
                   rotation: u16,
                   decoration: Option<&CellStyle>| {
            let Some(clip) = b.intersection(&Rectangle::with_size(frame_size)) else {
                return;
            };
            if clip.height < size {
                return;
            }
            f.with_clip(clip, |f| {
                let pivot = Point::new(
                    b.x + match align {
                        iced::alignment::Horizontal::Right => b.width - 4.,
                        iced::alignment::Horizontal::Center => b.width / 2.,
                        _ => 4.,
                    },
                    b.y + match vertical {
                        Vertical::Top => 2.,
                        Vertical::Center => b.height / 2.,
                        Vertical::Bottom => b.height - 2.,
                    },
                );
                let position = if (1..=180).contains(&rotation) {
                    let angle = if rotation <= 90 {
                        -f32::from(rotation)
                    } else {
                        f32::from(rotation - 90)
                    };
                    f.translate(iced::Vector::new(pivot.x, pivot.y));
                    f.rotate(angle.to_radians());
                    Point::ORIGIN
                } else {
                    pivot
                };
                let content = if rotation == 255 {
                    content
                        .chars()
                        .map(|c| c.to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    content
                };
                if let Some(style) =
                    decoration.filter(|s| s.strike == Some(true) || s.underline.is_some())
                {
                    let line_height = size * 1.3;
                    let height = content.lines().count() as f32 * line_height;
                    let start_y = match vertical {
                        Vertical::Top => position.y,
                        Vertical::Center => position.y - height / 2.,
                        Vertical::Bottom => position.y - height,
                    };
                    for (i, line) in content.lines().enumerate() {
                        let width = text_units(line) * size;
                        let start = match align {
                            iced::alignment::Horizontal::Right => position.x - width,
                            iced::alignment::Horizontal::Center => position.x - width / 2.,
                            _ => position.x,
                        };
                        let top = start_y + i as f32 * line_height;
                        let mut line_at = |dy| {
                            f.stroke(
                                &Path::line(
                                    Point::new(start, top + dy),
                                    Point::new(start + width, top + dy),
                                ),
                                Stroke::default()
                                    .with_color(color)
                                    .with_width((size / 14.).max(1.)),
                            )
                        };
                        if style.strike == Some(true) {
                            line_at(size * 0.68);
                        }
                        if let Some(kind) = style.underline {
                            line_at(size * 1.12);
                            if kind == wenlan_calc::style::Underline::Double {
                                line_at(size * 1.25);
                            }
                        }
                    }
                }
                let run = Text {
                    content,
                    position,
                    size: size.into(),
                    color,
                    font,
                    align_x: align.into(),
                    align_y: match vertical {
                        Vertical::Top => iced::alignment::Vertical::Top,
                        Vertical::Center => iced::alignment::Vertical::Center,
                        Vertical::Bottom => iced::alignment::Vertical::Bottom,
                    },
                    shaping: iced::widget::text::Shaping::Advanced,
                    ..Default::default()
                };
                if software && !(1..=180).contains(&rotation) {
                    self.labels.push(clip, run);
                } else {
                    f.fill_text(run);
                }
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
                let spill = book.data.calc.spill_owner(s.id, pos.0, pos.1).map(|owner| {
                    let mut v = Cell::new(wenlan_calc::GridRead::cell(
                        book.data.calc.as_ref(),
                        s.id,
                        pos.0,
                        pos.1,
                    ));
                    v.style = s.cells.get(&owner).map_or(0, |c| c.style);
                    v
                });
                let cell = spill.as_ref().or_else(|| s.cells.get(&pos));
                let xf = book.data.book.styles.get(
                    spill
                        .as_ref()
                        .map_or_else(|| Book::style_index(s, pos), |c| c.style),
                );
                let overlay = book.effective_colors(pos, &rules);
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
                let bg = bg.or_else(|| {
                    s.tables
                        .iter()
                        .find(|t| t.area.contains(r.rank, c.rank))
                        .map(|t| {
                            ui.color(T::FileExcel).scale_alpha(if r.rank == t.area.top {
                                0.18
                            } else if (r.rank - t.area.top) % 2 == 1 {
                                0.07
                            } else {
                                0.02
                            })
                        })
                });
                if let Some(color) = bg {
                    frame.fill_rectangle(rect.position(), rect.size(), color);
                }
                if book.spotlight && (r.rank == book.focus.0 || c.rank == book.focus.1) {
                    frame.fill_rectangle(
                        rect.position(),
                        rect.size(),
                        ui.color(T::FileExcel).scale_alpha(0.12),
                    );
                }
                if book.workspace.gridlines {
                    frame.stroke_rectangle(
                        rect.position(),
                        rect.size(),
                        Stroke::default()
                            .with_color(ui.color(T::Border))
                            .with_width(0.6),
                    );
                }
                if let Some(v) = cell {
                    let default = Default::default();
                    let style = xf.map(|v| &v.style).unwrap_or(&default);
                    cell_borders(&mut frame, rect, style, f32::from(book.zoom) / 100.);
                    let mut shown = super::super::sheets::formatted(v, xf, book.data.book.date1904);
                    if book.workspace.formulas
                        && let Some(f) = &v.formula
                    {
                        shown.text = format!("={}", f.trim_start_matches('='));
                    }
                    let mut size =
                        style.size.unwrap_or(10.5) as f32 / 0.75 * f32::from(book.zoom) / 100.;
                    rect.x += f32::from(style.indent.unwrap_or(0)) * size;
                    rect.width = (rect.width - f32::from(style.indent.unwrap_or(0)) * size).max(1.);
                    if style.shrink_to_fit == Some(true) && style.wrap_text != Some(true) {
                        size = size
                            .min((rect.width - 6.) / text_units(&shown.text).max(1.))
                            .max(1.);
                    }
                    let value = if style.wrap_text == Some(true) {
                        wrap_lines(&shown.text, (rect.width - 8.).max(1.), size).join("\n")
                    } else {
                        let mut line = shown.text;
                        if let Some(end) = line.find(['\r', '\n']) {
                            line.truncate(end);
                        }
                        line
                    };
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
                        size,
                        overlay
                            .color
                            .or(shown.ink)
                            .or(style.color)
                            .map(content_color)
                            .unwrap_or(UiTheme::document_color(T::ImportantText)),
                        iced::Font {
                            weight: if style.bold == Some(true) {
                                iced::font::Weight::Bold
                            } else {
                                iced::font::Weight::Normal
                            },
                            style: if style.italic == Some(true) {
                                iced::font::Style::Italic
                            } else {
                                iced::font::Style::Normal
                            },
                            ..iced::Font::with_name(match style.font.as_deref() {
                                Some("宋体" | "SimSun") => "SimSun",
                                Some("等线" | "DengXian") => "DengXian",
                                Some("黑体" | "SimHei") => "SimHei",
                                Some("仿宋" | "FangSong") => "FangSong",
                                Some("Arial") => "Arial",
                                Some("Calibri") => "Calibri",
                                Some("Aptos") => "Aptos",
                                _ => "Microsoft YaHei UI",
                            })
                        },
                        align,
                        style.vertical.unwrap_or(Vertical::Bottom),
                        style.rotation.unwrap_or(0),
                        Some(style),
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
                        Vertical::Center,
                        0,
                        None,
                    );
                }
                if let Some(spark) = s.sparklines.get(&pos) {
                    overlays::spark(&mut frame, book, spark, rect, ui);
                }
                if s.notes.contains_key(&pos) {
                    let a = Point::new(rect.x + rect.width - 8., rect.y);
                    let corner = Path::new(|p| {
                        p.move_to(a);
                        p.line_to(Point::new(a.x + 8., a.y));
                        p.line_to(Point::new(a.x + 8., a.y + 8.));
                        p.close();
                    });
                    frame.fill(&corner, ui.color(T::Danger));
                }
                if s.filter.as_ref().is_some_and(|f| {
                    f.area.top == pos.0 && (f.area.left..=f.area.right).contains(&pos.1)
                }) {
                    let x = rect.x + rect.width - 8.;
                    let y = rect.y + rect.height / 2.;
                    frame.fill(
                        &Path::new(|p| {
                            p.move_to(Point::new(x - 4., y - 2.));
                            p.line_to(Point::new(x + 4., y - 2.));
                            p.line_to(Point::new(x, y + 3.));
                            p.close();
                        }),
                        ui.color(T::FileExcel),
                    );
                }
                if pos == book.focus {
                    selected = Some(rect);
                }
            }
        }
        if book.workspace.headings {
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
                    Vertical::Center,
                    0,
                    None,
                );
            }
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
        let geometry = frame.into_geometry();
        if software {
            // A scrolled grid changes as one viewport. Avoid registering each of its hundreds
            // of border paths as a separate damage rectangle in the software compositor.
            use iced::advanced::graphics::cache::{Cached, Group};
            let group = *state.software_group.get_or_init(Group::unique);
            vec![<Geometry<iced::Renderer> as Cached>::load(
                &geometry.cache(group, None),
            )]
        } else {
            vec![geometry]
        }
    }
}

fn content_color([r, g, b]: [u8; 3]) -> iced::Color {
    iced::Color::from_rgb8(r, g, b)
}
fn cell_borders(frame: &mut Frame, rect: Rectangle, style: &CellStyle, scale: f32) {
    let Some(borders) = &style.borders else {
        return;
    };
    for (side, border) in borders {
        let (a, b, inset) = match side {
            Side::Left => (
                rect.position(),
                Point::new(rect.x, rect.y + rect.height),
                iced::Vector::new(2., 0.),
            ),
            Side::Right => (
                Point::new(rect.x + rect.width, rect.y),
                Point::new(rect.x + rect.width, rect.y + rect.height),
                iced::Vector::new(-2., 0.),
            ),
            Side::Top => (
                rect.position(),
                Point::new(rect.x + rect.width, rect.y),
                iced::Vector::new(0., 2.),
            ),
            Side::Bottom => (
                Point::new(rect.x, rect.y + rect.height),
                Point::new(rect.x + rect.width, rect.y + rect.height),
                iced::Vector::new(0., -2.),
            ),
        };
        let segments: &[f32] = match border {
            Border::Dashed => &[5., 3.],
            Border::Dotted => &[1., 2.],
            Border::DashDot => &[5., 2., 1., 2.],
            Border::DashDotDot => &[5., 2., 1., 2., 1., 2.],
            _ => &[],
        };
        let color = style
            .border_colors
            .as_ref()
            .and_then(|map| map.get(side))
            .copied()
            .map(content_color)
            .unwrap_or(UiTheme::document_color(T::ImportantText));
        let stroke = Stroke {
            line_dash: LineDash {
                segments,
                offset: 0,
            },
            ..Stroke::default()
                .with_color(color)
                .with_width(scale * if *border == Border::Medium { 2. } else { 1. })
        };
        frame.stroke(&Path::line(a, b), stroke);
        if *border == Border::Double {
            frame.stroke(&Path::line(a + inset * scale, b + inset * scale), stroke);
        }
    }
}
fn text_units(text: &str) -> f32 {
    text.chars()
        .map(|c| if c.is_ascii() { 0.56 } else { 1. })
        .sum()
}
fn wrap_lines(text: &str, width: f32, size: f32) -> Vec<String> {
    let mut result = vec![];
    for line in text.split('\n') {
        let mut current = String::new();
        let mut n = 0.;
        for c in line.chars() {
            let advance = if c.is_ascii() { 0.56 * size } else { size };
            if n + advance > width && !current.is_empty() {
                result.push(std::mem::take(&mut current));
                n = 0.;
            }
            current.push(c);
            n += advance;
        }
        result.push(current);
    }
    result
}
