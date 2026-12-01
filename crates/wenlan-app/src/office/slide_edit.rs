use super::*;
use iced::{
    Event, Point, Rectangle, Size, mouse,
    widget::{
        self, Action, Column,
        canvas::{Frame, Geometry as CanvasGeometry, Path as CanvasPath, Program, Stroke},
        column, row,
    },
};
use std::{collections::VecDeque, time::Instant};
use wenlan_ooxml::pptx::{
    Geometry, ObjectId, ObjectKind, Presentation, Shape, ShapePreset, SlideChartKind, SlidePaint,
};
#[path = "deck_edit.rs"]
mod deck_edit;
pub use deck_edit::{Animation, SLIDE_BACKGROUNDS, ShowEvent};

/// Slide object alignment targets relative to the slide stage margins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideAlign {
    Left,
    CenterH,
    Right,
    Top,
    MiddleV,
    Bottom,
}

#[derive(Clone, Debug)]
pub enum SlideCmd {
    New,
    Duplicate,
    Up,
    Down,
    Delete,
    TextBox,
    Shape,
    InsertPreset(&'static ShapePreset),
    InsertChart(SlideChartKind),
    Align(SlideAlign),
    ZOrder(bool),
    ShapeFill(SlidePaint),
    ShapeStroke(SlidePaint),
    SlideBackground(SlidePaint),
    ChangeShapePreset(&'static str),
    ToggleGuides,
    Table,
    Palette(&'static wenlan_ooxml::pptx::ThemePalette),
    RemoveShape,
    Theme(&'static str),
    Transition(bool, Option<u32>),
    Animate(Option<Animation>),
    Picture(Arc<Vec<u8>>),
    Notes,
    Show(bool),
    Stop,
    Step(i32),
}
#[derive(Clone, Debug)]
pub enum SlideEvent {
    Cmd(SlideCmd),
    Select(Option<ObjectId>),
    Edit(ObjectId),
    EditCell(ObjectId, usize, usize),
    Geometry(ObjectId, Geometry),
    EditNotes,
    Page(usize),
    Reorder(usize, usize),
    TimedAdvance(usize, Instant),
    Playback(ShowEvent),
}
#[derive(Clone)]
struct Meta {
    objects: Vec<Shape>,
    tables: Vec<wenlan_ooxml::pptx::SlideTable>,
    notes: String,
    after_ms: Option<u32>,
    palette_slots: [[u8; 3]; 10],
}
#[derive(Clone)]
struct DeckState {
    bytes: Arc<[u8]>,
    pages: Vec<Meta>,
    size: (i64, i64),
}
impl DeckState {
    fn parse(bytes: Arc<[u8]>) -> io::Result<Self> {
        let mut p = Presentation::open(Cursor::new(&*bytes), Default::default())?;
        let size = p.page_size();
        let mut pages = vec![];
        for info in p.slides().to_vec() {
            let (layer, owners) = p.resolved_layer_with_owners(info.id)?;
            let objects = layer
                .objects
                .into_iter()
                .zip(owners)
                .filter_map(|(s, o)| (o == info.part).then_some(s))
                .collect();
            pages.push(Meta {
                objects,
                tables: p.slide_tables(info.id)?,
                notes: p.notes(info.id)?,
                after_ms: p
                    .transition(info.id)
                    .ok()
                    .flatten()
                    .and_then(|t| t.after_ms),
                palette_slots: p
                    .theme_palette_slots(info.id)
                    .unwrap_or_else(|_| crate::ui::color_picker::ThemeColorPalette::default().base),
            });
        }
        if pages.is_empty() {
            return Err(invalid("演示文稿中没有幻灯片"));
        }
        Ok(Self { bytes, pages, size })
    }
}
#[derive(Clone)]
pub struct Slides {
    data: Arc<DeckState>,
    past: VecDeque<Arc<DeckState>>,
    future: Vec<Arc<DeckState>>,
    pub page: usize,
    pub selected: Option<ObjectId>,
    pub notes: bool,
    pub editing_notes: bool,
    editing_cell: Option<(usize, usize)>,
    pub show: bool,
    pub show_guides: bool,
    playback: deck_edit::Playback,
}
impl Slides {
    pub fn read(bytes: Arc<[u8]>) -> io::Result<Self> {
        Ok(Self {
            data: Arc::new(DeckState::parse(bytes)?),
            past: VecDeque::new(),
            future: vec![],
            page: 0,
            selected: None,
            notes: true,
            editing_notes: false,
            editing_cell: None,
            show: false,
            show_guides: false,
            playback: Default::default(),
        })
    }
    fn meta(&self) -> &Meta {
        &self.data.pages[self.page]
    }
    /// Active slide master's 10 base theme colors in WPS/OOXML `[lt1, dk1, lt2, dk2, accent1..6]` order.
    pub fn theme_palette_slots(&self) -> [[u8; 3]; 10] {
        self.meta().palette_slots
    }
    /// Ready-to-render 70-color WPS theme palette for `crate::ui::color_picker::view`.
    pub fn theme_palette(&self) -> crate::ui::color_picker::ThemeColorPalette {
        crate::ui::color_picker::ThemeColorPalette::from_slots(self.meta().palette_slots)
    }
    pub fn bytes(&self) -> Arc<[u8]> {
        self.data.bytes.clone()
    }
    pub(super) fn edit_object(&self) -> Option<ObjectId> {
        self.selected.or_else(|| {
            self.meta()
                .objects
                .iter()
                .find(|o| o.geometry.is_some())
                .map(|o| o.id)
        })
    }
    fn selected_shape(&self) -> Option<&Shape> {
        let id = self.selected?;
        self.meta().objects.iter().find(|s| s.id == id)
    }
    pub fn value(&self) -> String {
        if self.editing_notes {
            self.meta().notes.clone()
        } else if let Some((r, c)) = self.editing_cell {
            self.meta()
                .tables
                .iter()
                .find(|t| Some(t.object_id) == self.selected)
                .and_then(|t| t.rows.get(r)?.get(c))
                .map(|c| c.text.clone())
                .unwrap_or_default()
        } else {
            self.selected_shape().map(Shape::text).unwrap_or_default()
        }
    }
    fn mutate(
        &mut self,
        f: impl FnOnce(&mut Presentation<Cursor<&[u8]>>, usize) -> io::Result<(usize, Option<ObjectId>)>,
    ) -> io::Result<()> {
        let mut p = Presentation::open(Cursor::new(&*self.data.bytes), Default::default())?;
        let (page, selected) = f(&mut p, self.page)?;
        let mut v = vec![];
        p.write_copy(p.digest(), &mut v)?;
        let new = Arc::new(DeckState::parse(v.into())?);
        self.past.push_back(self.data.clone());
        if self.past.len() > 25 {
            self.past.pop_front();
        }
        self.future.clear();
        self.data = new;
        self.page = page.min(self.data.pages.len() - 1);
        self.selected = selected;
        Ok(())
    }
    pub fn undo(&mut self, redo: bool) -> bool {
        let next = if redo {
            self.future
                .pop()
                .inspect(|_| self.past.push_back(self.data.clone()))
        } else {
            self.past
                .pop_back()
                .inspect(|_| self.future.push(self.data.clone()))
        };
        if let Some(s) = next {
            self.data = s;
            self.page = self.page.min(self.data.pages.len() - 1);
            self.selected = None;
            true
        } else {
            false
        }
    }
    pub fn write(&mut self, text: &str) -> io::Result<bool> {
        if self.value() == text {
            return Ok(false);
        }
        let notes = self.editing_notes;
        let cell = self.editing_cell;
        let selected = self.selected;
        self.mutate(|p, i| {
            let slide = p.slides()[i].clone();
            if notes {
                p.set_notes(slide.id, text)?;
            } else if let Some(id) = selected {
                if let Some((r, c)) = cell {
                    p.set_table_cell_text(&slide.part, id, r, c, text)?;
                } else {
                    p.set_shape_text(&slide.part, id, text)?;
                }
            } else {
                return Err(invalid("请选择一个文本框"));
            }
            Ok((i, selected))
        })?;
        Ok(true)
    }
    pub fn event(&mut self, event: SlideEvent) -> io::Result<bool> {
        let selected = self.selected;
        let count = self.data.pages.len();
        let previous = self.page;
        self.editing_cell = None;
        match event {
            SlideEvent::EditCell(id, r, c) => {
                self.meta()
                    .tables
                    .iter()
                    .find(|t| t.object_id == id)
                    .and_then(|t| t.rows.get(r)?.get(c))
                    .filter(|v| !v.h_merge && !v.v_merge)
                    .ok_or_else(|| invalid("请选择可编辑的表格单元格"))?;
                self.selected = Some(id);
                self.editing_notes = false;
                self.editing_cell = Some((r, c));
            }
            SlideEvent::TimedAdvance(page, since) => {
                if self.show && self.page == page && self.playback.entered == since {
                    self.page = (self.page + 1).min(count - 1);
                }
            }
            SlideEvent::Playback(e) => self.playback.update(e),
            SlideEvent::Page(i) => {
                self.page = i.min(count - 1);
                self.selected = None;
            }
            SlideEvent::Select(id) => {
                self.selected = id;
                self.editing_notes = false;
            }
            SlideEvent::Edit(id) => {
                if self.meta().tables.iter().any(|t| t.object_id == id) {
                    return self.event(SlideEvent::EditCell(id, 0, 0));
                }
                self.selected = Some(id);
                self.editing_notes = false;
            }
            SlideEvent::EditNotes => {
                self.editing_notes = true;
                self.notes = true;
            }
            SlideEvent::Cmd(SlideCmd::Show(first)) => {
                self.show = true;
                self.playback = Default::default();
                if first {
                    self.page = 0;
                }
                self.selected = None;
            }
            SlideEvent::Cmd(SlideCmd::Stop) => self.show = false,
            SlideEvent::Cmd(SlideCmd::Step(n)) => {
                self.page = self.page.saturating_add_signed(n as isize).min(count - 1)
            }
            SlideEvent::Cmd(SlideCmd::Notes) => self.notes = !self.notes,
            SlideEvent::Cmd(SlideCmd::ToggleGuides) => self.show_guides = !self.show_guides,
            other => {
                self.mutate(|p, i| {
                    let s = p.slides()[i].clone();
                    let mut next = i;
                    let mut object = selected;
                    match other {
                        SlideEvent::Reorder(from, to) => {
                            let moved = p
                                .slides()
                                .get(from)
                                .ok_or_else(|| invalid("幻灯片已移动"))?
                                .id;
                            if to >= count {
                                return Err(invalid("目标幻灯片已移动"));
                            }
                            p.move_slide(moved, to)?;
                            next = to;
                            object = None;
                        }
                        SlideEvent::Geometry(id, g) => {
                            p.set_geometry(&s.part, id, g)?;
                            object = Some(id);
                        }
                        SlideEvent::Cmd(SlideCmd::New | SlideCmd::Duplicate) => {
                            let id = if matches!(other, SlideEvent::Cmd(SlideCmd::New)) {
                                p.add_blank_slide("新幻灯片", "")?
                            } else {
                                p.duplicate_slide(s.id)?
                            };
                            next = i + 1;
                            p.move_slide(id, next)?;
                            object = None;
                        }
                        SlideEvent::Cmd(SlideCmd::Delete) => {
                            if count <= 1 {
                                return Err(invalid("至少保留一张幻灯片"));
                            }
                            p.delete_slide(s.id)?;
                            next = i.min(count - 2);
                            object = None;
                        }
                        SlideEvent::Cmd(SlideCmd::Up | SlideCmd::Down) => {
                            next = if matches!(other, SlideEvent::Cmd(SlideCmd::Up)) {
                                i.saturating_sub(1)
                            } else {
                                (i + 1).min(count - 1)
                            };
                            p.move_slide(s.id, next)?;
                        }
                        SlideEvent::Cmd(SlideCmd::Transition(fade, delay)) => {
                            Self::set_transition(p, i, fade, delay)?
                        }
                        SlideEvent::Cmd(SlideCmd::Animate(effect)) => {
                            Self::set_animation(p, i, object, effect)?
                        }
                        SlideEvent::Cmd(SlideCmd::Picture(bytes)) => {
                            let (w, h) =
                                image_reader(&bytes)?.into_dimensions().map_err(invalid)?;
                            let mime = match ::image::guess_format(&bytes).map_err(invalid)? {
                                ::image::ImageFormat::Png => "image/png",
                                ::image::ImageFormat::Jpeg => "image/jpeg",
                                _ => return Err(invalid("请选择 PNG 或 JPEG 图片")),
                            };
                            let (pw, ph) = p.page_size();
                            let scale = (pw as f64 * 0.65 / f64::from(w.max(1)))
                                .min(ph as f64 * 0.65 / f64::from(h.max(1)));
                            let (cx, cy) =
                                ((f64::from(w) * scale) as i64, (f64::from(h) * scale) as i64);
                            let id = p.next_object_id(&s.part)?;
                            p.add_picture(
                                &s.part,
                                id,
                                "图片",
                                Geometry {
                                    x: (pw - cx) / 2,
                                    y: (ph - cy) / 2,
                                    cx,
                                    cy,
                                    ..Default::default()
                                },
                                mime,
                                bytes.as_slice(),
                            )?;
                            object = Some(id);
                        }
                        SlideEvent::Cmd(SlideCmd::Palette(palette)) => {
                            p.apply_theme_palette(s.id, palette)?
                        }
                        SlideEvent::Cmd(SlideCmd::Table) => {
                            let rows = [
                                vec!["项目".into(), "负责人".into(), "状态".into()],
                                vec![String::new(); 3],
                                vec![String::new(); 3],
                            ];
                            object = Some(p.add_default_table(s.id, &rows)?);
                        }
                        SlideEvent::Cmd(SlideCmd::Theme(color)) => {
                            p.set_background(&s.part, color)?
                        }
                        SlideEvent::Cmd(SlideCmd::SlideBackground(paint)) => {
                            p.set_slide_background_paint(&s.part, paint)?
                        }
                        SlideEvent::Cmd(SlideCmd::ShapeFill(paint)) => {
                            let id = selected.ok_or_else(|| invalid("请选择需要设置填充的形状"))?;
                            p.set_shape_paint(&s.part, id, Some(paint), None)?;
                        }
                        SlideEvent::Cmd(SlideCmd::ShapeStroke(paint)) => {
                            let id = selected.ok_or_else(|| invalid("请选择需要设置轮廓的形状"))?;
                            p.set_shape_paint(&s.part, id, None, Some(paint))?;
                        }
                        SlideEvent::Cmd(SlideCmd::ChangeShapePreset(prst)) => {
                            let id = selected.ok_or_else(|| invalid("请选择需要更改类型的形状"))?;
                            p.set_shape_preset(&s.part, id, prst)?;
                        }
                        SlideEvent::Cmd(SlideCmd::InsertPreset(preset)) => {
                            let id = p.next_object_id(&s.part)?;
                            let x = ((1.0 - preset.default_w) * 0.5).clamp(0.06, 0.72);
                            let y = ((1.0 - preset.default_h) * 0.5).clamp(0.08, 0.72);
                            let mut obj = Shape::text_box(
                                id,
                                preset.label,
                                "",
                                Geometry::fractions(
                                    p.page_size(),
                                    x,
                                    y,
                                    preset.default_w,
                                    preset.default_h,
                                )?,
                            );
                            obj.kind = ObjectKind::Shape(preset.prst.into());
                            p.add_shape(&s.part, &obj)?;
                            p.set_shape_paint(
                                &s.part,
                                id,
                                Some(SlidePaint::from_theme_slot(4, 600)),
                                Some(SlidePaint::from_theme_slot(4, 0)),
                            )?;
                            object = Some(id);
                        }
                        SlideEvent::Cmd(SlideCmd::InsertChart(kind)) => {
                            let title = match kind {
                                SlideChartKind::Column => "季度对比柱形图",
                                SlideChartKind::Bar => "指标对比条形图",
                                SlideChartKind::Line => "季度趋势折线图",
                                SlideChartKind::Pie => "业务占比饼图",
                                SlideChartKind::Area => "累计增长面积图",
                            };
                            let series: &[(&str, &[f64])] = if kind == SlideChartKind::Pie {
                                &[("占比", &[38.0, 27.0, 21.0, 14.0])]
                            } else {
                                &[
                                    ("本季实际", &[120.0, 165.0, 210.0, 285.0]),
                                    ("目标计划", &[110.0, 150.0, 200.0, 250.0]),
                                ]
                            };
                            object = Some(p.add_chart(
                                s.id,
                                kind,
                                title,
                                &["Q1", "Q2", "Q3", "Q4"],
                                series,
                            )?);
                        }
                        SlideEvent::Cmd(SlideCmd::Align(align)) => {
                            let id = selected.ok_or_else(|| invalid("请选择需要对齐的对象"))?;
                            let layer = p.resolved_layer(s.id)?;
                            let mut g = layer
                                .objects
                                .iter()
                                .find(|o| o.id == id)
                                .and_then(|o| o.geometry)
                                .ok_or_else(|| invalid("选中对象不包含可对齐的几何坐标"))?;
                            let (pw, ph) = p.page_size();
                            let margin_x = pw / 20;
                            let margin_y = ph / 20;
                            match align {
                                SlideAlign::Left => g.x = margin_x,
                                SlideAlign::CenterH => g.x = ((pw - g.cx) / 2).max(0),
                                SlideAlign::Right => g.x = (pw - margin_x - g.cx).max(0),
                                SlideAlign::Top => g.y = margin_y,
                                SlideAlign::MiddleV => g.y = ((ph - g.cy) / 2).max(0),
                                SlideAlign::Bottom => g.y = (ph - margin_y - g.cy).max(0),
                            }
                            p.set_geometry(&s.part, id, g)?;
                        }
                        SlideEvent::Cmd(SlideCmd::ZOrder(front)) => {
                            let id = selected.ok_or_else(|| invalid("请选择需要调整层级的对象"))?;
                            p.set_object_z_order(&s.part, id, front)?;
                        }
                        SlideEvent::Cmd(SlideCmd::RemoveShape) => {
                            let id = selected.ok_or_else(|| invalid("请选择对象"))?;
                            p.delete_shape(&s.part, id)?;
                            object = None;
                        }
                        SlideEvent::Cmd(SlideCmd::TextBox | SlideCmd::Shape) => {
                            let shape = matches!(other, SlideEvent::Cmd(SlideCmd::Shape));
                            let id = p.next_object_id(&s.part)?;
                            let mut obj = Shape::text_box(
                                id,
                                if shape { "矩形" } else { "文本框" },
                                if shape { "" } else { "输入文字" },
                                Geometry::fractions(p.page_size(), 0.22, 0.35, 0.42, 0.18)?,
                            );
                            if shape {
                                obj.fill = Some("E8EDF3".into());
                                obj.stroke = Some("234B7A".into());
                            }
                            p.add_shape(&s.part, &obj)?;
                            object = Some(id);
                        }
                        _ => return Err(invalid("无法执行幻灯片操作")),
                    }
                    Ok((next, object))
                })?;
                return Ok(true);
            }
        }
        if self.show && previous != self.page {
            self.playback.entered = Instant::now();
        }
        Ok(false)
    }
    fn rect(&self, g: Geometry, size: Size) -> Rectangle {
        let (w, h) = self.data.size;
        Rectangle {
            x: g.x as f32 / w as f32 * size.width,
            y: g.y as f32 / h as f32 * size.height,
            width: g.cx as f32 / w as f32 * size.width,
            height: g.cy as f32 / h as f32 * size.height,
        }
    }
    pub fn stage<'a>(&'a self, p: &'a Preview, ui: &'a UiTheme) -> Element<'a, Message> {
        widget::responsive(move |area| {
            let aspect = self.data.size.0 as f32 / self.data.size.1.max(1) as f32;
            let w = area.width.min(area.height * aspect).max(1.);
            let h = w / aspect;
            let size = Size::new(w, h);
            let handle = if p.current == self.page {
                Some(p.handle.clone())
            } else {
                p.doc.thumbs.get(self.page).cloned()
            };
            let mut layers = widget::Stack::new().width(w).height(h);
            if let Some(handle) = handle {
                layers = layers.push(
                    image(handle)
                        .content_fit(iced::ContentFit::Fill)
                        .width(w)
                        .height(h),
                );
            }
            if !self.show {
                layers = layers.push(
                    widget::canvas(Stage { slides: self, ui })
                        .width(w)
                        .height(h),
                );
                if !self.editing_notes
                    && let Some(entry) = &p.entry
                    && let Some(g) = self.selected_shape().and_then(|o| o.geometry)
                {
                    let cell = self.editing_cell.and_then(|(r, c)| {
                        let table = self
                            .meta()
                            .tables
                            .iter()
                            .find(|t| Some(t.object_id) == self.selected)?;
                        super::slide_tables::TableLayout::new(table)?.cell(r, c)
                    });
                    let b = self.rect(cell.unwrap_or(g), size);
                    layers = layers.push(
                        widget::pin(
                            container(entry.field(ui, true))
                                .width(b.width.max(40.))
                                .height(b.height.max(28.))
                                .style(move |_| ui.panel(T::Paper, Some(T::FilePpt), 0., false)),
                        )
                        .position(b.position()),
                    );
                }
            }
            container(layers)
                .center(Fill)
                .style(move |_| {
                    let mut style = ui.panel(T::Canvas, None, 0., false);
                    if self.show {
                        style.background = Some(iced::Color::BLACK.into());
                    }
                    style
                })
                .into()
        })
        .into()
    }
    pub fn view<'a>(&'a self, p: &'a Preview, ui: &'a UiTheme) -> Element<'a, Message> {
        if self.show {
            return self.slideshow(p, ui);
        }
        let mut film = Column::new().spacing(8);
        for i in 0..self.data.pages.len() {
            let mut slide = Column::new();
            if let Some(h) = p.doc.thumbs.get(i) {
                slide = slide.push(image(h.clone()).width(122).height(70));
            }
            slide = slide.push(ui.label(format!("第 {} 张", i + 1), 12., T::SecondaryText));
            film = film.push(
                widget::mouse_area(
                    widget::button(slide)
                        .padding(4)
                        .style(move |_, status| {
                            let mut style = widget::button::Style::default();
                            if i == self.page || matches!(status, widget::button::Status::Hovered) {
                                style.background = Some(ui.color(T::Selected).into());
                                style.border = iced::Border::default()
                                    .color(ui.color(T::FilePpt))
                                    .width(1.)
                                    .rounded(4.);
                            }
                            style
                        })
                        .on_press(Message::Slide(SlideEvent::Page(i))),
                )
                .on_right_press(Message::Context(ContextTarget::SlideThumb(i))),
            );
        }
        use crate::ui::UiIcon as U;
        let mut tools = widget::Row::new().spacing(2);
        let total = self.data.pages.len();
        for (icon, label, cmd, enabled) in [
            (U::SlideNew, "新建幻灯片", SlideCmd::New, true),
            (
                U::SlideDuplicate,
                "复制当前幻灯片",
                SlideCmd::Duplicate,
                true,
            ),
            (U::MovePrevious, "上移一页", SlideCmd::Up, self.page > 0),
            (
                U::MoveNext,
                "下移一页",
                SlideCmd::Down,
                self.page + 1 < total,
            ),
            (
                U::SlideDelete,
                "删除当前幻灯片",
                SlideCmd::Delete,
                total > 1,
            ),
        ] {
            tools = tools.push(Preview::tool(
                ui,
                icon,
                label,
                enabled.then_some(Message::Slide(SlideEvent::Cmd(cmd))),
            ));
        }
        let film = crate::ui::reorderable(film, (0..total).map(Some).collect(), |a, b| {
            Message::Slide(SlideEvent::Reorder(a, b))
        });
        let strip = container(column![scrollable(film).height(Fill), tools].spacing(5))
            .width(153)
            .height(Fill)
            .padding(7)
            .style(move |_| ui.panel(T::Sidebar, Some(T::Border), 0., false));
        let mut right = column![self.stage(p, ui)];
        if self.notes {
            let notes: Element<_> = if self.editing_notes
                && let Some(entry) = &p.entry
            {
                entry.view(ui)
            } else {
                widget::mouse_area(
                    container(ui.label(
                        if self.meta().notes.is_empty() {
                            "单击添加备注"
                        } else {
                            &self.meta().notes
                        },
                        14.,
                        T::SecondaryText,
                    ))
                    .width(Fill)
                    .height(Fill),
                )
                .on_press(Message::Slide(SlideEvent::EditNotes))
                .into()
            };
            right = right.push(
                container(column![ui.label("演讲者备注", 12., T::ImportantText), notes].spacing(3))
                    .padding([4, 10])
                    .height(70)
                    .width(Fill)
                    .style(move |_| ui.panel(T::Paper, Some(T::Border), 0., false)),
            );
        }
        row![strip, right].into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slide_edits_keep_geometry_notes_order_and_original_package() -> io::Result<()> {
        let mut bytes = vec![];
        wenlan_ooxml::pptx::DeckBuilder::default().write(&mut bytes)?;
        let mut d = Slides::read(bytes.into())?;
        d.event(SlideEvent::Cmd(SlideCmd::Duplicate))?;
        assert_eq!(d.page, 1);
        d.event(SlideEvent::Cmd(SlideCmd::TextBox))?;
        let obj = d.selected.ok_or_else(|| invalid("未选中新文本框"))?;
        d.write("演示回归")?;
        let mut g = d
            .selected_shape()
            .and_then(|o| o.geometry)
            .ok_or_else(|| invalid("没有控制柄"))?;
        g.x += 65000;
        g.cx += 78000;
        d.event(SlideEvent::Geometry(obj, g))?;
        d.event(SlideEvent::EditNotes)?;
        d.write("本页备注")?;
        d.event(SlideEvent::Cmd(SlideCmd::Up))?;
        let reopened = Slides::read(d.bytes())?;
        assert_eq!(reopened.meta().notes, "本页备注");
        assert!(
            reopened
                .meta()
                .objects
                .iter()
                .any(|o| o.text() == "演示回归" && o.geometry == Some(g))
        );
        d.event(SlideEvent::Cmd(SlideCmd::Show(false)))?;
        assert!(d.show);
        d.event(SlideEvent::Cmd(SlideCmd::Step(1)))?;
        assert_eq!(d.page, 1);
        d.event(SlideEvent::Cmd(SlideCmd::Stop))?;
        assert!(!d.show);
        Ok(())
    }

    #[test]
    fn wps_shape_presets_semantic_paints_and_guides_work_with_undo() -> io::Result<()> {
        let mut bytes = vec![];
        wenlan_ooxml::pptx::DeckBuilder::default().write(&mut bytes)?;
        let mut d = Slides::read(bytes.into())?;

        // Guides toggle is transient and does not mutate OOXML package
        assert!(!d.show_guides);
        assert!(!d.event(SlideEvent::Cmd(SlideCmd::ToggleGuides))?);
        assert!(d.show_guides);

        // Theme palette feeds 70-color picker directly
        let before_slots = d.theme_palette_slots();
        assert_eq!(d.theme_palette().base, before_slots);

        // Insert WPS preset shape, morph geometry, apply semantic theme+tint fill/stroke & bg
        let chevron = wenlan_ooxml::pptx::WPS_SHAPE_PRESETS
            .iter()
            .find(|p| p.prst == "chevron")
            .expect("chevron preset registered");
        assert!(d.event(SlideEvent::Cmd(SlideCmd::InsertPreset(chevron)))?);
        let obj = d.selected.expect("inserted preset selected");
        assert!(d.event(SlideEvent::Cmd(SlideCmd::ShapeFill(
            SlidePaint::from_theme_slot(5, 400)
        )))?);
        assert!(d.event(SlideEvent::Cmd(SlideCmd::ShapeStroke(
            SlidePaint::from_theme_slot(5, -250)
        )))?);
        assert!(d.event(SlideEvent::Cmd(SlideCmd::ChangeShapePreset("star5")))?);
        assert!(d.event(SlideEvent::Cmd(SlideCmd::SlideBackground(
            SlidePaint::from_theme_slot(2, -100)
        )))?);

        // Switch deck palette and confirm palette slots update immediately
        let emerald = &wenlan_ooxml::pptx::ThemePalette::presets()[1];
        assert!(d.event(SlideEvent::Cmd(SlideCmd::Palette(emerald)))?);
        assert_ne!(d.theme_palette_slots(), before_slots);

        // Verify persisted OOXML opens cleanly and visual pipeline resolves morphed star5 shape
        let mut pres = Presentation::open(Cursor::new(d.bytes()), Default::default())?;
        let slide_id = pres.slides()[0].id;
        let visual = pres.resolved_visual_slide(slide_id)?;
        assert!(visual.graphics.iter().any(|g| {
            g.id == obj
                && matches!(
                    &g.kind,
                    wenlan_ooxml::pptx::SlideGraphicKind::Shape { preset, .. } if preset == "star5"
                )
        }));

        // Undo reverts theme switch cleanly
        assert!(d.undo(false));
        assert_eq!(d.theme_palette_slots(), before_slots);

        // Insert vector chart, align selected shape, and adjust z-order
        assert!(d.event(SlideEvent::Cmd(SlideCmd::InsertChart(SlideChartKind::Pie)))?);
        let chart_id = d.selected.expect("inserted chart selected");
        let mut pres2 = Presentation::open(Cursor::new(d.bytes()), Default::default())?;
        let slide_id2 = pres2.slides()[0].id;
        assert!(pres2.resolved_visual_slide(slide_id2)?.graphics.iter().any(|g| {
            g.id == chart_id
                && matches!(
                    &g.kind,
                    wenlan_ooxml::pptx::SlideGraphicKind::Chart(c) if c.kind == SlideChartKind::Pie
                )
        }));
        d.event(SlideEvent::Select(Some(obj)))?;
        assert!(d.event(SlideEvent::Cmd(SlideCmd::Align(SlideAlign::CenterH)))?);
        assert!(d.event(SlideEvent::Cmd(SlideCmd::ZOrder(true)))?);
        Ok(())
    }
}
fn handles(b: Rectangle) -> [Point; 8] {
    let (x, y, w, h) = (b.x, b.y, b.width, b.height);
    [
        Point::new(x, y),
        Point::new(x + w / 2., y),
        Point::new(x + w, y),
        Point::new(x + w, y + h / 2.),
        Point::new(x + w, y + h),
        Point::new(x + w / 2., y + h),
        Point::new(x, y + h),
        Point::new(x, y + h / 2.),
    ]
}
#[derive(Default)]
struct DragState {
    drag: Option<(ObjectId, Geometry, Option<usize>, Point, Point)>,
    last: Option<(ObjectId, Instant)>,
}
struct Stage<'a> {
    slides: &'a Slides,
    ui: &'a UiTheme,
}
fn moved(
    g: Geometry,
    handle: Option<usize>,
    from: Point,
    to: Point,
    size: Size,
    slide: (i64, i64),
) -> Geometry {
    let dx = ((to.x - from.x) / size.width * slide.0 as f32) as i64;
    let dy = ((to.y - from.y) / size.height * slide.1 as f32) as i64;
    let mut v = g;
    if let Some(n) = handle {
        if matches!(n, 0 | 6 | 7) {
            let d = dx.min(g.cx - 91440);
            v.x += d;
            v.cx -= d;
        }
        if matches!(n, 2 | 3 | 4) {
            v.cx = (v.cx + dx).max(91440);
        }
        if matches!(n, 0 | 1 | 2) {
            let d = dy.min(g.cy - 91440);
            v.y += d;
            v.cy -= d;
        }
        if matches!(n, 4 | 5 | 6) {
            v.cy = (v.cy + dy).max(91440);
        }
    } else {
        v.x += dx;
        v.y += dy;
    }
    v
}
impl Program<Message> for Stage<'_> {
    type State = DragState;
    fn update(
        &self,
        s: &mut DragState,
        e: &Event,
        b: Rectangle,
        c: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let pos = c.position_from(b.position());
        let deck = self.slides;
        let msg = match e {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                let p = c.position_in(b)?;
                let id = deck
                    .meta()
                    .objects
                    .iter()
                    .rev()
                    .find(|o| {
                        o.geometry
                            .is_some_and(|g| deck.rect(g, b.size()).contains(p))
                    })
                    .map(|o| o.id);
                return Some(
                    Action::publish(Message::Context(ContextTarget::Shape(id))).and_capture(),
                );
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = c.position_in(b)?;
                let handle = deck.selected_shape().and_then(|sh| {
                    let g = sh.geometry?;
                    let n = handles(deck.rect(g, b.size()))
                        .iter()
                        .position(|v| v.distance(p) < 8.)?;
                    Some((sh.id, g, Some(n)))
                });
                let hit = handle.or_else(|| {
                    deck.meta().objects.iter().rev().find_map(|o| {
                        let g = o.geometry?;
                        deck.rect(g, b.size())
                            .contains(p)
                            .then_some((o.id, g, None))
                    })
                });
                if let Some((id, g, h)) = hit {
                    let double = h.is_none()
                        && s.last
                            .is_some_and(|(k, t)| k == id && t.elapsed().as_millis() < 420);
                    s.last = Some((id, Instant::now()));
                    let table = deck.meta().tables.iter().find(|t| t.object_id == id);
                    let cell = table.filter(|_| h.is_none()).and_then(|t| {
                        let layout = super::slide_tables::TableLayout::new(t)?;
                        t.rows.iter().enumerate().find_map(|(r, row)| {
                            (0..row.len())
                                .find(|&c| {
                                    layout
                                        .cell(r, c)
                                        .is_some_and(|g| deck.rect(g, b.size()).contains(p))
                                })
                                .map(|c| (r, c))
                        })
                    });
                    if let Some((r, c)) = cell {
                        SlideEvent::EditCell(id, r, c)
                    } else if double {
                        SlideEvent::Edit(id)
                    } else {
                        s.drag = Some((id, g, h, p, p));
                        SlideEvent::Select(Some(id))
                    }
                } else {
                    SlideEvent::Select(None)
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                s.drag.as_mut()?.4 = pos?;
                return Some(Action::request_redraw());
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (id, g, h, a, z) = s.drag.take()?;
                let z = pos.unwrap_or(z);
                if a.distance(z) < 2. {
                    return None;
                }
                SlideEvent::Geometry(id, moved(g, h, a, z, b.size(), deck.data.size))
            }
            _ => return None,
        };
        Some(Action::publish(Message::Slide(msg)).and_capture())
    }
    fn draw(
        &self,
        state: &DragState,
        r: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<CanvasGeometry> {
        let mut f = Frame::new(r, b.size());
        let deck = self.slides;
        if deck.show_guides {
            let mut guide_color = self.ui.color(T::FilePpt);
            guide_color.a = 0.28;
            let guide = Stroke::default().with_color(guide_color).with_width(1.0);
            for frac in [1.0 / 3.0, 0.5, 2.0 / 3.0] {
                let gx = b.width * frac;
                let gy = b.height * frac;
                f.stroke(
                    &CanvasPath::line(Point::new(gx, 0.0), Point::new(gx, b.height)),
                    guide,
                );
                f.stroke(
                    &CanvasPath::line(Point::new(0.0, gy), Point::new(b.width, gy)),
                    guide,
                );
            }
        }
        let g = state
            .drag
            .map(|(_, g, h, a, z)| moved(g, h, a, z, b.size(), deck.data.size))
            .or_else(|| deck.selected_shape()?.geometry);
        if let Some(g) = g {
            let rect = deck.rect(g, b.size());
            let accent = self.ui.color(T::FilePpt);
            let stroke = Stroke::default().with_color(accent).with_width(1.5);
            f.stroke_rectangle(rect.position(), rect.size(), stroke);
            for p in handles(rect) {
                let dot = CanvasPath::circle(p, 4.);
                f.fill(&dot, self.ui.color(T::Paper));
                f.stroke(&dot, stroke);
            }
        }
        vec![f.into_geometry()]
    }
}
