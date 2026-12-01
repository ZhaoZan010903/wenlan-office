use super::*;
use std::io::Write;
use wenlan_doc::{
    display::{
        self,
        ppt::{
            AlignedParagraph, ChartKind, ChartSeriesData, CustomPathOp, DashKind, HAlign, VAnchor,
        },
    },
    shaping::Shaper,
};
use wenlan_model::{
    document::TextRun,
    drawing::{DrawItem, PaintedPath, PlacedImage, Rect, SlideAnchor, SourceAnchor, Stroke},
    id::{AssetId, FileId},
};
use wenlan_ooxml::pptx::{
    self, CustomPathCmd, DashStyle, PaintFill, Presentation, SlideChartKind, SlideGraphicKind,
    TextAnchorV,
};

struct PictureBytes(Vec<u8>);
impl Write for PictureBytes {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(data.len()) > 16 << 20 {
            return Err(invalid("图片超过预览读取上限"));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn rgba_of(c: [u8; 4]) -> Rgba {
    Rgba {
        r: c[0],
        g: c[1],
        b: c[2],
        a: c[3],
    }
}

fn dash_of(d: DashStyle) -> DashKind {
    match d {
        DashStyle::Solid => DashKind::Solid,
        DashStyle::Dash => DashKind::Dash,
        DashStyle::Dot => DashKind::Dot,
        DashStyle::DashDot => DashKind::DashDot,
    }
}

fn h_align_of(raw: Option<&str>) -> HAlign {
    match raw {
        Some("ctr") => HAlign::Center,
        Some("r") => HAlign::Right,
        _ => HAlign::Left,
    }
}

fn v_anchor_of(a: TextAnchorV) -> VAnchor {
    match a {
        TextAnchorV::Top => VAnchor::Top,
        TextAnchorV::Middle => VAnchor::Middle,
        TextAnchorV::Bottom => VAnchor::Bottom,
    }
}

fn text_run(run: pptx::Run, fallback: Paint) -> TextRun {
    let s = run.style;
    TextRun {
        text: run.text,
        bold: s.bold.unwrap_or(false),
        italic: s.italic.unwrap_or(false),
        underline: s.underline.is_some_and(|v| v != "none"),
        font: s
            .east_asian
            .or(s.latin)
            .filter(|v| !v.trim().is_empty() && !v.starts_with('+')),
        size_millipoints: s
            .size_hundredths
            .filter(|sz| *sz > 0)
            .map(|sz| (sz as u32).saturating_mul(10)),
        foreground: s.color.as_deref().and_then(rgb).or(Some(fallback)),
        link: None,
    }
}

fn representative_bg(fill: &PaintFill) -> Option<Rgba> {
    match fill {
        PaintFill::Solid(c) if c[3] >= 180 => Some(Rgba::rgb(c[0], c[1], c[2])),
        PaintFill::LinearGradient { stops, .. } if !stops.is_empty() => {
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
            for (_, c) in stops {
                sr += u32::from(c[0]);
                sg += u32::from(c[1]);
                sb += u32::from(c[2]);
            }
            let n = stops.len() as u32;
            Some(Rgba::rgb((sr / n) as u8, (sg / n) as u8, (sb / n) as u8))
        }
        _ => None,
    }
}

fn load_cached_image<Rd: Read + Seek>(
    source: &mut Presentation<Rd>,
    doc: &mut Document,
    cache: &mut BTreeMap<(String, String), Option<AssetId>>,
    owner_part: &str,
    relationship: &str,
) -> Option<AssetId> {
    let key = (owner_part.to_owned(), relationship.to_owned());
    if let Some(&cached) = cache.get(&key) {
        return cached;
    }
    let mut bytes = PictureBytes(Vec::new());
    let loaded = source
        .copy_picture(owner_part, relationship, &mut bytes)
        .ok()
        .and_then(|_| doc.add_image(bytes.0).ok());
    if loaded.is_none() {
        doc.warn("部分图片格式或外部链接暂不支持");
    }
    cache.insert(key, loaded);
    loaded
}

fn push_item(list: &mut DisplayList, command: DrawCommand, anchor: Option<SourceAnchor>) {
    list.items.push(DrawItem { command, anchor });
}

pub(super) fn read(bytes: &[u8]) -> io::Result<Document> {
    let mut source = Presentation::open(Cursor::new(bytes), Default::default())?;
    let mut sh = Shaper::new();
    let mut doc = Document::default();
    let (cx, cy) = source.page_size();
    let pt = |n: i64| n as f64 / 12700.;
    let page = Rect {
        x: 0.0,
        y: 0.0,
        width: pt(cx),
        height: pt(cy),
    };
    let file = FileId::from_u128(1).map_err(invalid)?;
    let doc_id = document_id();
    let mut image_cache: BTreeMap<(String, String), Option<AssetId>> = BTreeMap::new();

    for (i, info) in source.slides().to_vec().into_iter().enumerate() {
        let slide_id = info.id.in_file(file);
        let visual = source.resolved_visual_slide(info.id)?;
        let tables = source.slide_tables(info.id)?;
        let palette = source.theme_colors(info.id)?;
        let color_hex = |v: &str| rgb(palette.get(v).map_or(v, String::as_str));

        let mut list = DisplayList {
            page,
            items: Vec::new(),
        };

        // 1. Slide background (Solid, LinearGradient, or Picture)
        match &visual.background {
            PaintFill::Solid(c) => {
                push_item(
                    &mut list,
                    DrawCommand::Path(PaintedPath {
                        path: display::rect_path(page),
                        fill: Some(Paint::Authored(rgba_of(*c))),
                        stroke: None,
                    }),
                    None,
                );
            }
            PaintFill::LinearGradient { angle_deg, stops } => {
                let mapped: Vec<(f64, Rgba)> =
                    stops.iter().map(|&(p, c)| (p, rgba_of(c))).collect();
                display::ppt::fill_linear_gradient(
                    &mut list,
                    display::rect_path(page),
                    page,
                    *angle_deg,
                    &mapped,
                    None,
                );
            }
            PaintFill::Picture {
                relationship,
                owner_part,
            } => {
                if let Some(asset) = load_cached_image(
                    &mut source,
                    &mut doc,
                    &mut image_cache,
                    owner_part,
                    relationship,
                ) {
                    push_item(
                        &mut list,
                        DrawCommand::Image(PlacedImage {
                            asset,
                            destination: page,
                        }),
                        None,
                    );
                } else {
                    push_item(
                        &mut list,
                        DrawCommand::Path(PaintedPath {
                            path: display::rect_path(page),
                            fill: Some(Paint::Authored(Rgba::rgb(255, 255, 255))),
                            stroke: None,
                        }),
                        None,
                    );
                }
            }
            PaintFill::None => {
                push_item(
                    &mut list,
                    DrawCommand::Path(PaintedPath {
                        path: display::rect_path(page),
                        fill: Some(Paint::Authored(Rgba::rgb(255, 255, 255))),
                        stroke: None,
                    }),
                    None,
                );
            }
        }

        let slide_bg_rgba = representative_bg(&visual.background);

        // 2. Z-ordered DrawingML graphics (master -> layout -> slide, flattened groups)
        for graphic in visual.graphics {
            let g = graphic.geometry;
            let bounds = Rect {
                x: pt(g.x),
                y: pt(g.y),
                width: pt(g.cx).max(0.0),
                height: pt(g.cy).max(0.0),
            };
            let rot_deg = f64::from(g.rotation) / 60_000.0;
            let anchor = Some(SourceAnchor::Slide(SlideAnchor {
                document: doc_id,
                slide: slide_id,
                object: graphic.id.on_slide(slide_id),
            }));

            match graphic.kind {
                SlideGraphicKind::Picture { relationship } => {
                    if bounds.width <= 0.0 || bounds.height <= 0.0 {
                        continue;
                    }
                    let Some(asset) = load_cached_image(
                        &mut source,
                        &mut doc,
                        &mut image_cache,
                        &graphic.owner_part,
                        &relationship,
                    ) else {
                        continue;
                    };
                    push_item(&mut list, DrawCommand::Save, None);
                    if let Some(xf) = display::ppt::center_transform(
                        bounds,
                        rot_deg,
                        graphic.flip_h,
                        graphic.flip_v,
                    ) {
                        push_item(&mut list, DrawCommand::Transform(xf), None);
                    }
                    push_item(
                        &mut list,
                        DrawCommand::Image(PlacedImage {
                            asset,
                            destination: bounds,
                        }),
                        anchor.clone(),
                    );
                    if let Some(st) = graphic.stroke {
                        display::ppt::stroke_path_styled(
                            &mut list,
                            display::rect_path(bounds),
                            rgba_of(st.color),
                            st.width_pt,
                            dash_of(st.dash),
                            anchor,
                        );
                    }
                    push_item(&mut list, DrawCommand::Restore, None);
                }
                SlideGraphicKind::Connector { preset } => {
                    let Some(st) = graphic.stroke else {
                        continue;
                    };
                    push_item(&mut list, DrawCommand::Save, None);
                    if let Some(xf) = display::ppt::center_transform(
                        bounds,
                        rot_deg,
                        graphic.flip_h,
                        graphic.flip_v,
                    ) {
                        push_item(&mut list, DrawCommand::Transform(xf), None);
                    }
                    display::ppt::draw_connector(
                        &mut list,
                        &preset,
                        bounds,
                        rgba_of(st.color),
                        st.width_pt,
                        dash_of(st.dash),
                        st.head_arrow,
                        st.tail_arrow,
                        anchor,
                    );
                    push_item(&mut list, DrawCommand::Restore, None);
                }
                SlideGraphicKind::Chart(chart) => {
                    if bounds.width <= 16.0 || bounds.height <= 16.0 {
                        continue;
                    }
                    let chart_ink = match slide_bg_rgba
                        .map(|bg| super::slide_tables::readable_ink(Paint::Authored(bg)))
                    {
                        Some(Paint::Authored(c)) => c,
                        _ => Rgba::rgb(15, 23, 42),
                    };
                    let fallback_palette = [
                        Rgba::rgb(30, 64, 175),
                        Rgba::rgb(30, 97, 70),
                        Rgba::rgb(181, 74, 46),
                        Rgba::rgb(89, 62, 138),
                        Rgba::rgb(217, 119, 6),
                        Rgba::rgb(13, 148, 136),
                    ];
                    let kind = match chart.kind {
                        SlideChartKind::Column => ChartKind::Column,
                        SlideChartKind::Bar => ChartKind::Bar,
                        SlideChartKind::Line => ChartKind::Line,
                        SlideChartKind::Pie => ChartKind::Pie,
                        SlideChartKind::Area => ChartKind::Area,
                    };
                    let series_data: Vec<ChartSeriesData<'_>> = chart
                        .series
                        .iter()
                        .enumerate()
                        .map(|(idx, s)| ChartSeriesData {
                            name: &s.name,
                            color: s
                                .color
                                .map(rgba_of)
                                .unwrap_or(fallback_palette[idx % fallback_palette.len()]),
                            categories: &s.categories,
                            values: &s.values,
                        })
                        .collect();
                    push_item(&mut list, DrawCommand::Save, None);
                    if let Some(xf) = display::ppt::center_transform(bounds, rot_deg, false, false)
                    {
                        push_item(&mut list, DrawCommand::Transform(xf), None);
                    }
                    display::ppt::draw_chart(
                        &mut list,
                        &mut sh,
                        bounds,
                        &chart.title,
                        kind,
                        &series_data,
                        chart_ink,
                        anchor,
                    )?;
                    push_item(&mut list, DrawCommand::Restore, None);
                }
                SlideGraphicKind::Shape {
                    preset,
                    adjust,
                    custom,
                } => {
                    if bounds.width <= 0.0 || bounds.height <= 0.0 {
                        continue;
                    }
                    let shape_path = if let Some(cg) = custom {
                        let ops: Vec<CustomPathOp> = cg
                            .commands
                            .iter()
                            .map(|&cmd| match cmd {
                                CustomPathCmd::MoveTo(x, y) => CustomPathOp::MoveTo(x, y),
                                CustomPathCmd::LineTo(x, y) => CustomPathOp::LineTo(x, y),
                                CustomPathCmd::QuadTo(cx, cy, x, y) => {
                                    CustomPathOp::QuadTo(cx, cy, x, y)
                                }
                                CustomPathCmd::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                                    CustomPathOp::CubicTo(c1x, c1y, c2x, c2y, x, y)
                                }
                                CustomPathCmd::Close => CustomPathOp::Close,
                            })
                            .collect();
                        display::ppt::custom_geometry_path(bounds, cg.width, cg.height, &ops)
                            .unwrap_or_else(|| display::rect_path(bounds))
                    } else if !preset.is_empty() {
                        display::ppt::preset_shape_path(&preset, bounds, adjust)
                    } else {
                        display::rect_path(bounds)
                    };

                    // Paint fill + stroke with shape flip & rotation
                    let has_paint =
                        !matches!(graphic.fill, PaintFill::None) || graphic.stroke.is_some();
                    if has_paint {
                        push_item(&mut list, DrawCommand::Save, None);
                        if let Some(xf) = display::ppt::center_transform(
                            bounds,
                            rot_deg,
                            graphic.flip_h,
                            graphic.flip_v,
                        ) {
                            push_item(&mut list, DrawCommand::Transform(xf), None);
                        }
                        match &graphic.fill {
                            PaintFill::Solid(c) => {
                                let fill_paint = Paint::Authored(rgba_of(*c));
                                match graphic.stroke {
                                    Some(st) if st.dash == DashStyle::Solid => {
                                        push_item(
                                            &mut list,
                                            DrawCommand::Path(PaintedPath {
                                                path: shape_path,
                                                fill: Some(fill_paint),
                                                stroke: Some(Stroke {
                                                    width: st.width_pt.clamp(0.25, 24.0),
                                                    paint: Paint::Authored(rgba_of(st.color)),
                                                }),
                                            }),
                                            anchor.clone(),
                                        );
                                    }
                                    Some(st) => {
                                        push_item(
                                            &mut list,
                                            DrawCommand::Path(PaintedPath {
                                                path: shape_path.clone(),
                                                fill: Some(fill_paint),
                                                stroke: None,
                                            }),
                                            anchor.clone(),
                                        );
                                        display::ppt::stroke_path_styled(
                                            &mut list,
                                            shape_path,
                                            rgba_of(st.color),
                                            st.width_pt,
                                            dash_of(st.dash),
                                            anchor.clone(),
                                        );
                                    }
                                    None => {
                                        push_item(
                                            &mut list,
                                            DrawCommand::Path(PaintedPath {
                                                path: shape_path,
                                                fill: Some(fill_paint),
                                                stroke: None,
                                            }),
                                            anchor.clone(),
                                        );
                                    }
                                }
                            }
                            PaintFill::LinearGradient { angle_deg, stops } => {
                                let mapped: Vec<(f64, Rgba)> =
                                    stops.iter().map(|&(p, c)| (p, rgba_of(c))).collect();
                                display::ppt::fill_linear_gradient(
                                    &mut list,
                                    shape_path.clone(),
                                    bounds,
                                    *angle_deg,
                                    &mapped,
                                    anchor.clone(),
                                );
                                if let Some(st) = graphic.stroke {
                                    display::ppt::stroke_path_styled(
                                        &mut list,
                                        shape_path,
                                        rgba_of(st.color),
                                        st.width_pt,
                                        dash_of(st.dash),
                                        anchor.clone(),
                                    );
                                }
                            }
                            PaintFill::Picture {
                                relationship,
                                owner_part,
                            } => {
                                if let Some(asset) = load_cached_image(
                                    &mut source,
                                    &mut doc,
                                    &mut image_cache,
                                    owner_part,
                                    relationship,
                                ) {
                                    push_item(&mut list, DrawCommand::Save, None);
                                    push_item(
                                        &mut list,
                                        DrawCommand::Clip(shape_path.clone()),
                                        None,
                                    );
                                    push_item(
                                        &mut list,
                                        DrawCommand::Image(PlacedImage {
                                            asset,
                                            destination: bounds,
                                        }),
                                        anchor.clone(),
                                    );
                                    push_item(&mut list, DrawCommand::Restore, None);
                                }
                                if let Some(st) = graphic.stroke {
                                    display::ppt::stroke_path_styled(
                                        &mut list,
                                        shape_path,
                                        rgba_of(st.color),
                                        st.width_pt,
                                        dash_of(st.dash),
                                        anchor.clone(),
                                    );
                                }
                            }
                            PaintFill::None => {
                                if let Some(st) = graphic.stroke {
                                    display::ppt::stroke_path_styled(
                                        &mut list,
                                        shape_path,
                                        rgba_of(st.color),
                                        st.width_pt,
                                        dash_of(st.dash),
                                        anchor.clone(),
                                    );
                                }
                            }
                        }
                        push_item(&mut list, DrawCommand::Restore, None);
                    }

                    // Paint text upright (rotation applies, shape flip does NOT mirror text glyphs)
                    let has_text = graphic
                        .paragraphs
                        .iter()
                        .any(|p| p.runs.iter().any(|r| !r.text.is_empty()));
                    if has_text {
                        let fallback_ink = graphic
                            .default_text_color
                            .map(|c| Paint::Authored(rgba_of(c)))
                            .or_else(|| {
                                representative_bg(&graphic.fill)
                                    .or(slide_bg_rgba)
                                    .map(|bg| {
                                        super::slide_tables::readable_ink(Paint::Authored(bg))
                                    })
                            })
                            .unwrap_or(Paint::Theme(T::Text));

                        let mut converted_runs: Vec<(Vec<TextRun>, HAlign, f64)> =
                            Vec::with_capacity(graphic.paragraphs.len());
                        for (p_idx, mut para) in graphic.paragraphs.into_iter().enumerate() {
                            if let Some(marker) = graphic.bullets.get(&p_idx)
                                && let Some(first) = para.runs.first_mut()
                            {
                                first.text = format!("{marker} {}", first.text);
                            }
                            let align = h_align_of(para.align.as_deref());
                            let def_size = para
                                .default_style
                                .size_hundredths
                                .filter(|&s| s > 0)
                                .map(|s| f64::from(s) / 100.0)
                                .unwrap_or(18.0);
                            let runs: Vec<TextRun> = para
                                .runs
                                .into_iter()
                                .map(|r| text_run(r, fallback_ink))
                                .collect();
                            converted_runs.push((runs, align, def_size));
                        }
                        let aligned: Vec<AlignedParagraph<'_>> = converted_runs
                            .iter()
                            .map(|(runs, align, def_size)| AlignedParagraph {
                                runs,
                                align: *align,
                                default_size_pt: *def_size,
                            })
                            .collect();
                        let ins = graphic.text_insets;
                        let inset_l = ins.left_pt.min(bounds.width * 0.25);
                        let inset_r = ins.right_pt.min(bounds.width * 0.25);
                        let inset_t = ins.top_pt.min(bounds.height * 0.25);
                        let inset_b = ins.bottom_pt.min(bounds.height * 0.25);
                        let text_rect = Rect {
                            x: bounds.x + inset_l,
                            y: bounds.y + inset_t,
                            width: (bounds.width - inset_l - inset_r).max(4.0),
                            height: (bounds.height - inset_t - inset_b).max(4.0),
                        };

                        push_item(&mut list, DrawCommand::Save, None);
                        if let Some(xf) =
                            display::ppt::center_transform(bounds, rot_deg, false, false)
                        {
                            push_item(&mut list, DrawCommand::Transform(xf), None);
                        }
                        display::ppt::draw_text_box(
                            &mut list,
                            &mut sh,
                            &aligned,
                            text_rect,
                            v_anchor_of(graphic.text_anchor),
                            anchor,
                        )?;
                        push_item(&mut list, DrawCommand::Restore, None);
                    }
                }
            }
        }

        // 3. Structured PowerPoint tables (`a:tbl`) with theme/color-transform resolution & alignment
        for table in tables {
            let Some(layout) = super::slide_tables::TableLayout::new(&table) else {
                continue;
            };
            for (r, row) in table.rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    if let Some(g) = layout.cell(r, c) {
                        let b = Rect {
                            x: pt(g.x),
                            y: pt(g.y),
                            width: pt(g.cx),
                            height: pt(g.cy),
                        };
                        let cell_fill = cell.fill.as_deref().and_then(color_hex);
                        push_item(
                            &mut list,
                            DrawCommand::Path(PaintedPath {
                                path: display::rect_path(b),
                                fill: cell_fill,
                                stroke: Some(Stroke {
                                    width: 0.75,
                                    paint: Paint::Theme(T::StrongBorder),
                                }),
                            }),
                            None,
                        );
                        let fallback = cell_fill
                            .or_else(|| slide_bg_rgba.map(Paint::Authored))
                            .map_or(Paint::Theme(T::Text), super::slide_tables::readable_ink);
                        let runs: Vec<TextRun> = cell
                            .runs
                            .iter()
                            .cloned()
                            .map(|run| text_run(run, fallback))
                            .collect();
                        let cell_rect = Rect {
                            x: b.x + 4.0,
                            y: b.y + 3.0,
                            width: (b.width - 8.0).max(2.0),
                            height: (b.height - 6.0).max(2.0),
                        };
                        display::ppt::draw_text_box(
                            &mut list,
                            &mut sh,
                            &[AlignedParagraph {
                                runs: &runs,
                                align: h_align_of(cell.align.as_deref()),
                                default_size_pt: 13.0,
                            }],
                            cell_rect,
                            VAnchor::Middle,
                            None,
                        )?;
                    }
                }
            }
        }

        doc.push(format!("幻灯片 {}", i + 1), list);
    }

    if doc.pages.is_empty() {
        doc.push(
            "空白演示".into(),
            DisplayList {
                page,
                items: vec![],
            },
        );
    }
    doc.fonts = sh.fonts().clone();
    Ok(doc)
}
