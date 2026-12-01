use super::*;
use crate::ui::wps_menus::filter_checklist_popover;
use wenlan_ooxml::{
    objects::{Anchor, Chart, ChartKind, Marker},
    xlsx::{Sparkline, SparklineKind},
};

impl Book {
    pub(super) fn tools_overlay<'a>(
        &'a self,
        ui: &'a UiTheme,
        ax: &Axes,
        size: Size,
    ) -> Option<(Element<'a, Message>, Point)> {
        let send = Message::Sheet;
        if let Some(f) = &self.workspace.filter {
            let area = ax.cell((f.area.top, f.col)).unwrap_or_default();
            let list = filter_checklist_popover(
                ui,
                &super::super::super::sheets::column_name(f.col),
                &f.search,
                &f.items,
                move |s| send(SheetEvent::Field(0, s)),
                send(SheetEvent::FilterAll),
                move |i| send(SheetEvent::FilterItem(i)),
                send(SheetEvent::FilterSort(true)),
                send(SheetEvent::FilterSort(false)),
                send(SheetEvent::FilterClear),
                send(SheetEvent::FilterApply),
            );
            let at = Point::new(
                area.x.min((size.width - 280.).max(0.)),
                (area.y + area.height).min((size.height - 200.).max(0.)),
            );
            return Some((
                container(list)
                    .style(move |_| ui.panel(T::Popover, Some(T::Border), 4., true))
                    .into(),
                at,
            ));
        }
        if let Some(f) = &self.workspace.form {
            let mut body =
                Column::new()
                    .padding(12)
                    .spacing(6)
                    .push(ui.label(f.title, 16., T::ImportantText));
            if f.tool == Tool::Name && !f.names.is_empty() {
                body = body.push(
                    widget::pick_list(
                        f.names
                            .iter()
                            .map(|(key, ..)| key.clone())
                            .collect::<Vec<_>>(),
                        None::<String>,
                        |s| Message::Sheet(SheetEvent::ChooseName(s)),
                    )
                    .placeholder("选择已有名称")
                    .text_size(12),
                );
            }
            for (i, (&label, val)) in f.labels.iter().zip(&f.values).enumerate() {
                if label == "原名称" {
                    continue;
                }
                if label == "作用域" {
                    body =
                        body.push(ui.label(label, 12., T::SecondaryText))
                            .push(widget::pick_list(
                                f.scopes.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>(),
                                Some(val.clone()),
                                move |v| send(SheetEvent::Field(i, v)),
                            ));
                    continue;
                }
                if matches!(label, "升序" | "次列升序" | "包含标题行") {
                    body = body.push(widget::checkbox(val == "1").label(label).on_toggle(
                        move |v| send(SheetEvent::Field(i, if v { "1" } else { "0" }.into())),
                    ));
                    continue;
                }
                body = body.push(ui.label(label, 12., T::SecondaryText));
                if label == "规则" {
                    body = body.push(widget::pick_list(
                        ["序列", "数值"],
                        Some(val.as_str()),
                        move |s| send(SheetEvent::Field(i, s.into())),
                    ));
                } else {
                    body = body.push(
                        text_input(label, val)
                            .size(13)
                            .on_input(move |v| send(SheetEvent::Field(i, v)))
                            .on_submit(send(SheetEvent::ApplyTool)),
                    );
                }
            }
            let mut actions = row![
                ui.action("确定", send(SheetEvent::ApplyTool), Button::Primary),
                ui.action("取消", send(SheetEvent::CloseTool), Button::Plain)
            ]
            .spacing(6);
            if f.tool == Tool::Name && !f.values[2].is_empty() {
                actions = actions.push(ui.action(
                    "删除名称",
                    send(SheetEvent::DeleteName),
                    Button::Plain,
                ));
            }
            let card = container(widget::scrollable(body.push(actions)))
                .max_height((size.height - 12.).max(60.))
                .width(274.)
                .style(move |_| ui.panel(T::Popover, Some(T::Border), 5., true));
            return Some((card.into(), Point::new((size.width - 282.).max(0.), 5.)));
        }
        let pos = self.workspace.hover_note.unwrap_or(self.focus);
        if self.workspace.chart.is_none()
            && let Some(note) = self.sheet().notes.get(&pos)
            && let Some(rect) = ax.cell(pos)
        {
            let card = container(
                Column::new()
                    .spacing(5)
                    .push(ui.label(&note.author, 12., T::FileExcel))
                    .push(ui.label(&note.text, 13., T::Text)),
            )
            .padding(9)
            .width(184)
            .style(move |_| ui.panel(T::Popover, Some(T::Border), 4., true));
            return Some((
                card.into(),
                Point::new(
                    (rect.x + rect.width + 4.).min((size.width - 190.).max(0.)),
                    rect.y.min((size.height - 85.).max(0.)),
                ),
            ));
        }
        None
    }
}
pub(super) struct Objects<'a> {
    pub book: &'a Book,
    pub ui: &'a UiTheme,
}
#[derive(Default)]
pub(super) struct ObjectState {
    drag: Option<(usize, Point, Rectangle, bool)>,
    pointer: Option<Point>,
}
fn mark(ax: &Axes, p: Point, zoom: f32) -> Option<Marker> {
    let (r, c) = ax.hit(p)?;
    let rect = ax.cell((r, c))?;
    Some(Marker {
        row: r,
        col: c,
        row_offset: ((p.y - rect.y) * 9525. / zoom).max(0.) as u32,
        col_offset: ((p.x - rect.x) * 9525. / zoom).max(0.) as u32,
    })
}
impl Objects<'_> {
    fn bounds(&self, ax: &Axes, anchor: Anchor) -> Option<Rectangle> {
        let z = f32::from(self.book.zoom) / 100.;
        let at = |marker: Marker| {
            let coord = |rank: u32, nodes: &[Axis], offset: u32, base: f32| {
                let v = nodes
                    .iter()
                    .find(|n| n.rank == rank)
                    .map(|n| n.start)
                    .or_else(|| {
                        let first = nodes.first()?;
                        let last = nodes.last()?;
                        Some(if rank < first.rank {
                            first.start - (first.rank - rank) as f32 * base * z
                        } else if rank > last.rank {
                            last.start + last.size + (rank - last.rank - 1) as f32 * base * z
                        } else {
                            nodes.iter().find(|n| n.rank > rank)?.start
                        })
                    })?;
                Some(v + offset as f32 / 9525. * z)
            };
            Some(Point::new(
                coord(marker.col, &ax.cols, marker.col_offset, 96.)?,
                coord(marker.row, &ax.rows, marker.row_offset, 24.)?,
            ))
        };
        let (p, w, h) = match anchor {
            Anchor::TwoCell { from, to } => {
                let a = at(from)?;
                let b = at(to)?;
                (a, b.x - a.x, b.y - a.y)
            }
            Anchor::OneCell {
                from,
                width,
                height,
            } => (
                at(from)?,
                width as f32 / 9525. * z,
                height as f32 / 9525. * z,
            ),
            Anchor::Absolute {
                x,
                y,
                width,
                height,
            } => {
                let base = at(Marker::cell(0, 0))?;
                (
                    Point::new(base.x + x as f32 / 9525. * z, base.y + y as f32 / 9525. * z),
                    width as f32 / 9525. * z,
                    height as f32 / 9525. * z,
                )
            }
        };
        Some(Rectangle::new(p, Size::new(w.max(1.), h.max(1.))))
    }
}
fn drag_rect(origin: Rectangle, start: Point, end: Point, resize: bool) -> Rectangle {
    let d = end - start;
    if resize {
        Rectangle {
            width: (origin.width + d.x).max(86.),
            height: (origin.height + d.y).max(64.),
            ..origin
        }
    } else {
        Rectangle {
            x: origin.x + d.x,
            y: origin.y + d.y,
            ..origin
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scaled_chart_move_and_corner_resize_map_to_native_two_cell_markers() {
        let axis = |count: u32, span: f32, origin: f32| {
            (0..count)
                .map(|rank| Axis {
                    rank,
                    start: origin + rank as f32 * span,
                    size: span,
                })
                .collect()
        };
        let ax = Axes {
            rows: axis(12, 30., 24.),
            cols: axis(8, 120., 46.),
        };
        let old = Rectangle::new(Point::new(166., 54.), Size::new(240., 120.));
        let moved = drag_rect(old, Point::new(200., 70.), Point::new(230., 85.), false);
        assert_eq!(moved.size(), old.size());
        let start = mark(&ax, moved.position(), 1.25).unwrap();
        assert_eq!(
            (start.row, start.col, start.row_offset, start.col_offset),
            (1, 1, 114300, 228600)
        );
        let resized = drag_rect(moved, Point::new(400., 160.), Point::new(460., 190.), true);
        assert_eq!(resized.position(), moved.position());
        let end = mark(
            &ax,
            Point::new(resized.x + resized.width, resized.y + resized.height),
            1.25,
        )
        .unwrap();
        assert_eq!(
            (end.row, end.col, end.row_offset, end.col_offset),
            (6, 3, 114300, 685800)
        );
    }
}

impl Program<Message> for Objects<'_> {
    type State = ObjectState;
    fn update(
        &self,
        s: &mut ObjectState,
        e: &Event,
        b: Rectangle,
        c: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if self.book.workspace.form.is_some() || self.book.workspace.filter.is_some() {
            return None;
        }
        let p = c.position_in(b);
        let ax = self.book.axes(b.size());
        match e {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = p?;
                let (i, rect) = self
                    .book
                    .data
                    .book
                    .objects
                    .charts
                    .iter()
                    .enumerate()
                    .rev()
                    .filter(|(_, g)| g.sheet == self.book.sheet().id)
                    .find_map(|(i, g)| {
                        let r = self.bounds(&ax, g.anchor)?;
                        r.contains(p).then_some((i, r))
                    })?;
                let resize = p.x > rect.x + rect.width - 12. && p.y > rect.y + rect.height - 12.;
                s.drag = Some((i, p, rect, resize));
                s.pointer = Some(p);
                Some(Action::publish(Message::Sheet(SheetEvent::SelectChart(i))).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                s.pointer = p;
                if s.drag.is_some() {
                    Some(Action::request_redraw().and_capture())
                } else {
                    None
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (i, start, rect, resize) = s.drag.take()?;
                let p = p.or(s.pointer)?;
                if p.distance(start) < 2. {
                    return Some(Action::capture());
                }
                let r = drag_rect(rect, start, p, resize);
                let z = f32::from(self.book.zoom) / 100.;
                let from = mark(&ax, r.position(), z)?;
                let anchor =
                    if let Some(to) = mark(&ax, Point::new(r.x + r.width, r.y + r.height), z) {
                        Anchor::TwoCell { from, to }
                    } else {
                        Anchor::OneCell {
                            from,
                            width: (r.width * 9525. / z) as u64,
                            height: (r.height * 9525. / z) as u64,
                        }
                    };
                Some(
                    Action::publish(Message::Sheet(SheetEvent::ChartAnchor(i, anchor)))
                        .and_capture(),
                )
            }
            _ => None,
        }
    }
    fn draw(
        &self,
        state: &ObjectState,
        r: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut f = Frame::new(r, b.size());
        let ax = self.book.axes(b.size());
        if self.book.workspace.page_preview || self.book.workspace.breaks {
            self.page_marks(&mut f, &ax);
        }
        for (i, c) in self
            .book
            .data
            .book
            .objects
            .charts
            .iter()
            .enumerate()
            .filter(|(_, c)| c.sheet == self.book.sheet().id)
        {
            let Some(mut rect) = self.bounds(&ax, c.anchor) else {
                continue;
            };
            if let Some((n, start, orig, resize)) = state.drag
                && i == n
                && let Some(p) = state.pointer
            {
                rect = drag_rect(orig, start, p, resize);
            }
            if rect.intersection(&Rectangle::with_size(b.size())).is_some() {
                chart(
                    &mut f,
                    c,
                    rect,
                    self.ui,
                    self.book.theme_slots,
                    self.book.workspace.chart == Some(i),
                );
            }
        }
        vec![f.into_geometry()]
    }
}
impl Objects<'_> {
    fn page_marks(&self, f: &mut Frame, ax: &Axes) {
        let Some((last_r, last_c)) = ax.rows.last().zip(ax.cols.last()) else {
            return;
        };
        let s = self.book.sheet();
        let Some((rows, cols)) = self
            .book
            .data
            .calc
            .rows(s.id)
            .zip(self.book.data.calc.columns(s.id))
        else {
            return;
        };
        let extent = s
            .cells
            .keys()
            .copied()
            .fold((last_r.rank, last_c.rank), |(r, c), (y, x)| {
                (r.max(y), c.max(x))
            });
        let Ok(area) = Area::new(0, 0, extent.0, extent.1) else {
            return;
        };
        let Ok(plan) = s.print.paginate_with_merges(rows, cols, area, &s.merges) else {
            return;
        };
        for page in plan.visible(ax.rows[0].rank, last_r.rank, ax.cols[0].rank, last_c.rank) {
            let color = self.ui.color(T::Interaction);
            let stroke = Stroke {
                line_dash: LineDash {
                    segments: &[4., 4.],
                    offset: 0,
                },
                ..Default::default()
            }
            .with_color(color);
            if let Some(row) = ax.rows.iter().find(|r| r.rank == page.rows.last) {
                let y = row.start + row.size;
                f.stroke(
                    &Path::line(Point::new(0., y), Point::new(f.width(), y)),
                    stroke,
                );
            }
            if let Some(col) = ax.cols.iter().find(|c| c.rank == page.columns.last) {
                let x = col.start + col.size;
                f.stroke(
                    &Path::line(Point::new(x, 0.), Point::new(x, f.height())),
                    stroke,
                );
            }
            if self.book.workspace.page_preview {
                let pos = ax
                    .cell((
                        page.rows.first.max(ax.rows[0].rank),
                        page.columns.first.max(ax.cols[0].rank),
                    ))
                    .map(|r| r.position())
                    .unwrap_or(Point::ORIGIN);
                f.fill_text(Text {
                    content: format!("第 {} 页", page.number),
                    position: Point::new(pos.x + 30., pos.y + 36.),
                    size: iced::Pixels(30.),
                    color: self.ui.color(T::SecondaryText).scale_alpha(0.38),
                    ..Default::default()
                });
            }
        }
    }
}
fn chart(
    f: &mut Frame,
    c: &Chart,
    r: Rectangle,
    ui: &UiTheme,
    palette: [[u8; 3]; 10],
    selected: bool,
) {
    if r.width < 24. || r.height < 24. {
        return;
    }
    f.fill_rectangle(r.position(), r.size(), ui.color(T::Paper));
    f.stroke_rectangle(
        r.position(),
        r.size(),
        Stroke::default()
            .with_color(ui.color(if selected { T::FileExcel } else { T::Border }))
            .with_width(if selected { 2. } else { 1. }),
    );
    let label = |f: &mut Frame, text: String, x, y, size| {
        f.fill_text(Text {
            content: text,
            position: Point::new(x, y),
            size: iced::Pixels(size),
            color: ui.color(T::ImportantText),
            ..Default::default()
        })
    };
    label(f, c.title.clone(), r.x + 10., r.y + 4., 14.);
    let left = r.x + 24.;
    let top = r.y + 30.;
    let w = (r.width - 42.).max(1.);
    let h = (r.height - 62.).max(1.);
    let series = &c.series;
    let count = series
        .iter()
        .map(|s| s.point_count)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let (lo, hi) = series
        .iter()
        .flat_map(|s| s.values.values())
        .fold((0.0f64, 0.0f64), |(a, b), &v| (a.min(v), b.max(v)));
    let unit = |n: f64| ((n - lo) / (hi - lo).max(1e-12)) as f32;
    let zero = unit(0.);
    for (j, s) in series.iter().enumerate() {
        let color = content_color(s.color.unwrap_or(palette[4 + j % 6]));
        let stride = (s.values.len() / 1024).max(1);
        if c.kind == ChartKind::Pie {
            if j > 0 {
                break;
            }
            let sum = s.values.values().filter(|n| **n > 0.).sum::<f64>();
            if sum <= 0. {
                continue;
            }
            let center = Point::new(left + w / 2., top + h / 2.);
            let radius = w.min(h) * 0.47;
            let mut angle = -std::f32::consts::FRAC_PI_2;
            for (&k, &v) in s.values.iter().filter(|(_, v)| **v > 0.) {
                let next = angle + (v / sum) as f32 * std::f32::consts::TAU;
                let steps = ((next - angle) * radius / 3.).ceil().clamp(2., 128.) as u32;
                let path = Path::new(|p| {
                    p.move_to(center);
                    for t in 0..=steps {
                        let a = angle + (next - angle) * t as f32 / steps as f32;
                        p.line_to(Point::new(
                            center.x + radius * a.cos(),
                            center.y + radius * a.sin(),
                        ));
                    }
                    p.close();
                });
                f.fill(&path, content_color(palette[4 + k as usize % 6]));
                angle = next;
            }
        } else {
            let mut prev = None;
            let series_n = series.len().max(1) as f32;
            for (&k, &v) in s.values.iter().step_by(stride) {
                let k = k as f32;
                let n = unit(v);
                match c.kind {
                    ChartKind::Line => {
                        let p = Point::new(left + (k + 0.5) / count * w, top + (1. - n) * h);
                        if let Some(last) = prev {
                            f.stroke(
                                &Path::line(last, p),
                                Stroke::default().with_color(color).with_width(2.),
                            );
                        }
                        f.fill(&Path::circle(p, 2.5), color);
                        prev = Some(p);
                    }
                    ChartKind::Column => {
                        let slot = w / count;
                        f.fill_rectangle(
                            Point::new(
                                left + slot * (k + 0.1 + j as f32 * 0.8 / series_n),
                                top + (1. - zero.max(n)) * h,
                            ),
                            Size::new(
                                (slot * 0.8 / series_n).max(1.),
                                ((zero - n).abs() * h).max(1.),
                            ),
                            color,
                        );
                    }
                    ChartKind::Bar => {
                        let slot = h / count;
                        f.fill_rectangle(
                            Point::new(
                                left + zero.min(n) * w,
                                top + slot * (k + 0.1 + j as f32 * 0.8 / series_n),
                            ),
                            Size::new(
                                ((zero - n).abs() * w).max(1.),
                                (slot * 0.8 / series_n).max(1.),
                            ),
                            color,
                        );
                    }
                    _ => {}
                }
            }
        }
        if j < 4 {
            let x = left + j as f32 * (w / series.len().min(4).max(1) as f32);
            f.fill_rectangle(
                Point::new(x, r.y + r.height - 14.),
                Size::new(7., 7.),
                color,
            );
            label(
                f,
                s.title.chars().take(10).collect(),
                x + 9.,
                r.y + r.height - 18.,
                10.,
            );
        }
    }
    if let Some(s) = series.first()
        && matches!(c.kind, ChartKind::Line | ChartKind::Column)
    {
        let step = (s.point_count / 5).max(1);
        for (&k, v) in s.categories.iter().filter(|(k, _)| **k % step == 0).take(6) {
            label(
                f,
                v.chars().take(6).collect(),
                left + (k as f32 + 0.1) / count * w,
                top + h + 1.,
                9.,
            );
        }
    }
    if selected {
        f.fill_rectangle(
            Point::new(r.x + r.width - 7., r.y + r.height - 7.),
            Size::new(7., 7.),
            ui.color(T::FileExcel),
        );
    }
}
pub(super) fn spark(f: &mut Frame, b: &Book, s: &Sparkline, r: Rectangle, ui: &UiTheme) {
    let Some((name, range)) = s.source.rsplit_once('!') else {
        return;
    };
    let name = name.trim_matches('\'').replace("''", "'");
    let Some(sheet) = b.data.book.sheets.iter().find(|s| s.name == name) else {
        return;
    };
    let Ok(a) = super::super::productivity::parse_area(range) else {
        return;
    };
    let data = sheet
        .cells
        .range((a.top, a.left)..=(a.bottom, a.right))
        .filter(|(p, _)| a.contains(p.0, p.1))
        .filter_map(|(&(y, x), c)| {
            if let Scalar::Number(n) = c.value {
                Some((y - a.top + x - a.left, n))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let (min, max) = data
        .iter()
        .fold((0f64, 0f64), |(lo, hi), (_, n)| (lo.min(*n), hi.max(*n)));
    let color = ui.color(T::FileExcel);
    let n = (a.bottom - a.top + a.right - a.left + 1) as f32;
    let mut prev = None;
    for (k, v) in data {
        let scaled = |v: f64| {
            r.y + r.height - 3. - ((v - min) / (max - min).max(1e-12)) as f32 * (r.height - 6.)
        };
        let p = Point::new(r.x + 3. + (k as f32 + 0.5) / n * (r.width - 6.), scaled(v));
        if s.kind == SparklineKind::Line {
            if let Some(q) = prev {
                f.stroke(
                    &Path::line(q, p),
                    Stroke::default().with_color(color).with_width(1.5),
                );
            }
            f.fill(&Path::circle(p, 1.3), color);
            prev = Some(p);
        } else {
            let zero = scaled(0.);
            f.fill_rectangle(
                Point::new(p.x, r.y.max(zero.min(p.y))),
                Size::new(
                    ((r.width - 6.) / n * 0.65).max(1.),
                    (p.y - zero).abs().max(1.),
                ),
                color,
            );
        }
    }
}
