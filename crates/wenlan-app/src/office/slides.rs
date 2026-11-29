use super::*;
use std::io::Write;
use wenlan_doc::{display, shaping::Shaper};
use wenlan_model::{
    deck::{AutoShape, Deck, ObjectKind, Slide, SlideObject, TextRole},
    document::TextRun,
    drawing::Rect,
    id::FileId,
};
use wenlan_ooxml::pptx::{self, Presentation};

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
fn shape_kind(name: &str) -> AutoShape {
    match name {
        "ellipse" => AutoShape::Ellipse,
        "diamond" => AutoShape::Diamond,
        "triangle" | "rtTriangle" => AutoShape::Triangle,
        "rightArrow" | "leftArrow" | "upArrow" | "downArrow" => AutoShape::Arrow,
        "roundRect" => AutoShape::RoundRectangle,
        _ => AutoShape::Rectangle,
    }
}
fn text_run(run: pptx::Run) -> TextRun {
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
            .filter(|s| *s > 0)
            .map(|s| (s as u32).saturating_mul(10)),
        foreground: s.color.as_deref().and_then(rgb),
        link: None,
    }
}
pub(super) fn read(reader: impl Read + Seek) -> io::Result<Document> {
    let mut source = Presentation::open(reader, Default::default())?;
    let mut sh = Shaper::new();
    let mut doc = Document::default();
    let (cx, cy) = source.page_size();
    let pt = |n: i64| n as f64 / 12700.;
    let file = FileId::from_u128(1).map_err(invalid)?;
    for (i, info) in source.slides().to_vec().into_iter().enumerate() {
        let id = info.id.in_file(file);
        let palette = source.theme_colors(info.id)?;
        let bullets = source.paragraph_bullets(info.id)?;
        let tables = source.slide_tables(info.id)?;
        let color = |v: &str| rgb(palette.get(v).map_or(v, String::as_str));
        let (native, owners) = source.resolved_layer_with_owners(info.id)?;
        let mut objects = Vec::new();
        for (mut shape, owner) in native.objects.into_iter().zip(owners) {
            if tables.iter().any(|t| t.object_id == shape.id) {
                continue;
            }
            for (i, p) in shape.paragraphs.iter_mut().enumerate() {
                if let Some(marker) = bullets.get(&(shape.id, i))
                    && let Some(r) = p.runs.first_mut()
                {
                    r.text = format!("{marker} {}", r.text);
                }
                for r in &mut p.runs {
                    if let Some(v) = r.style.color.as_ref().and_then(|s| palette.get(s)) {
                        r.style.color = Some(v.clone());
                    }
                }
            }
            let Some(g) = shape.geometry.filter(|g| g.cx > 0 && g.cy > 0) else {
                if !shape.text().trim().is_empty()
                    || !matches!(shape.kind, pptx::ObjectKind::Shape(_))
                {
                    doc.warn("部分对象缺少可显示的几何信息");
                }
                continue;
            };
            let kind = match &shape.kind {
                pptx::ObjectKind::Picture { relationship } => {
                    let mut bytes = PictureBytes(Vec::new());
                    let embedded = source
                        .copy_picture(&owner, relationship, &mut bytes)
                        .ok()
                        .and_then(|_| doc.add_image(bytes.0).ok());
                    match embedded {
                        Some(asset) => ObjectKind::Picture(asset),
                        None => {
                            doc.warn("部分图片格式或外部链接暂不支持");
                            continue;
                        }
                    }
                }
                pptx::ObjectKind::Shape(name)
                    if (shape.fill.is_some()
                        || shape.stroke.is_some()
                        || shape.paragraphs.is_empty())
                        && !name.is_empty() =>
                {
                    ObjectKind::Shape(shape_kind(name))
                }
                pptx::ObjectKind::Other(_) if shape.paragraphs.is_empty() => {
                    doc.warn("部分图表或嵌入对象暂未显示");
                    continue;
                }
                pptx::ObjectKind::Other(_) => {
                    doc.warn("部分组合对象或图表仅显示文字");
                    ObjectKind::Text(TextRole::TextBox)
                }
                _ => ObjectKind::Text(TextRole::TextBox),
            };
            objects.push(SlideObject {
                id: shape.id.on_slide(id),
                kind,
                bounds: Rect {
                    x: pt(g.x),
                    y: pt(g.y),
                    width: pt(g.cx),
                    height: pt(g.cy),
                },
                rotation_degrees: f64::from(g.rotation) / 60000.,
                fill: shape.fill.as_deref().and_then(color),
                paragraphs: shape
                    .paragraphs
                    .into_iter()
                    .map(|p| p.runs.into_iter().map(text_run).collect())
                    .collect(),
            });
        }
        let slide = Slide {
            id,
            master: None,
            background: native.background.as_deref().and_then(color),
            objects,
            notes: String::new(),
            transition: Default::default(),
            effects: vec![],
        };
        let model = Deck {
            width_pt: pt(cx),
            height_pt: pt(cy),
            masters: vec![],
            slides: vec![slide],
        };
        let mut list = display::slide(&mut sh, document_id(), &model, 0)?;
        for table in tables {
            use wenlan_model::drawing::{DrawItem, PaintedPath, Stroke};
            let Some(g) = table.geometry else { continue };
            let count = table.rows.len().max(1);
            let n = table
                .col_widths
                .len()
                .max(table.rows.iter().map(Vec::len).max().unwrap_or(1))
                .max(1);
            let sum = table.col_widths.iter().copied().sum::<i64>();
            let widths = (0..n)
                .map(|i| {
                    if sum > 0 {
                        pt(g.cx) * (*table.col_widths.get(i).unwrap_or(&0) as f64) / sum as f64
                    } else {
                        pt(g.cx) / n as f64
                    }
                })
                .collect::<Vec<_>>();
            for (r, row) in table.rows.iter().enumerate() {
                let mut x = pt(g.x);
                for (c, cell) in row.iter().enumerate() {
                    let width = widths.get(c).copied().unwrap_or_default();
                    if !cell.h_merge && !cell.v_merge {
                        let b = Rect {
                            x,
                            y: pt(g.y) + pt(g.cy) * r as f64 / count as f64,
                            width: widths.iter().skip(c).take(cell.col_span.max(1)).sum(),
                            height: pt(g.cy) * cell.row_span.max(1) as f64 / count as f64,
                        };
                        list.items.push(DrawItem {
                            anchor: None,
                            command: DrawCommand::Path(PaintedPath {
                                path: display::rect_path(b),
                                fill: cell.fill.as_deref().and_then(color),
                                stroke: Some(Stroke {
                                    width: 0.75,
                                    paint: Paint::Theme(T::StrongBorder),
                                }),
                            }),
                        });
                        display::shaped_text(
                            &mut list,
                            &mut sh,
                            &cell.text,
                            &wenlan_doc::shaping::TextStyle {
                                size_pt: 13.,
                                bold: cell.bold,
                                ..Default::default()
                            },
                            Rect {
                                x: b.x + 3.,
                                y: b.y + 2.,
                                width: (b.width - 6.).max(1.),
                                height: b.height,
                            },
                            None,
                        )?;
                    }
                    x += width;
                }
            }
        }
        doc.push(format!("幻灯片 {}", i + 1), list);
    }
    if doc.pages.is_empty() {
        doc.push(
            "空白演示".into(),
            DisplayList {
                page: Rect {
                    x: 0.,
                    y: 0.,
                    width: pt(cx),
                    height: pt(cy),
                },
                items: vec![],
            },
        );
    }
    doc.fonts = sh.fonts().clone();
    Ok(doc)
}
