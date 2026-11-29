use super::*;
use std::collections::VecDeque;
use wenlan_doc::pagination::*;
use wenlan_model::{
    drawing::{DrawItem, PlacedImage, Rect},
    id::BlockId,
};
use wenlan_ooxml::{
    docx::{self, Element},
    opc::Package,
};

fn number(node: &Element, attr: &str) -> Option<i64> {
    node.attr(attr)?.parse().ok()
}

struct Import<'a, R> {
    pkg: &'a mut Package<R>,
    source: &'a docx::Document,
    doc: &'a mut Document,
    blocks: Vec<Block>,
    sections: Vec<Section>,
    next: u128,
    block_index: usize,
    owners: BTreeMap<BlockId, usize>,
    lists: docx::ListTracker,
    pictures: BTreeMap<BlockId, VecDeque<AssetId>>,
}
impl<R: Read + Seek> Import<'_, R> {
    fn id(&mut self) -> BlockId {
        self.next += 1;
        let id = BlockId::from_u128(self.next).expect("positive block identity");
        self.owners.insert(id, self.block_index);
        id
    }
    fn paragraph(&mut self, owner: &Element) -> io::Result<()> {
        let pr = owner.child("w", "pPr");
        if pr
            .and_then(|p| p.child("w", "pageBreakBefore"))
            .is_some_and(enabled)
            && !self.blocks.is_empty()
        {
            self.blocks.push(Block::PageBreak);
        }
        let mut p = Paragraph::new(self.id(), "");
        if let Some(run) = owner.descendants("w", "r").first() {
            let style = self.source.resolved_style(owner, run)?;
            if let Some(sz) = style.size {
                p.size_half_points = sz.0.clamp(1, 1600) as u16;
            }
            if let Some(family) = style.east_asia.or(style.ascii) {
                p.family = family;
            }
        }
        if let Some(pr) = pr {
            if let Some(sp) = pr.child("w", "spacing") {
                p.before = twip(number(sp, "w:before").unwrap_or(0).clamp(0, 31680));
                p.after = twip(number(sp, "w:after").unwrap_or(0).clamp(0, 31680));
            }
            p.keep_next = pr.child("w", "keepNext").is_some_and(enabled);
            p.keep_lines = pr.child("w", "keepLines").is_some_and(enabled);
        }
        let runs = self.source.resolved_runs(owner)?;
        if let Some(first) = runs.first() {
            let s = &first.style;
            p.alignment = alignment(s.alignment.as_deref());
            p.indent_left = s.indent_left.map_or(0, |x| twip(x.0));
            p.first_line_indent = s.first_line_indent.map_or(0, |x| twip(x.0));
            if let Some(num) = s.list_num_id {
                p.list_marker =
                    self.source
                        .resolve_list_marker(num, s.list_ilvl.unwrap_or(0), &mut self.lists);
            }
        }
        let mut content = Vec::new();
        inline(owner, &mut content);
        let plain_runs = content
            .iter()
            .all(|n| n.is("w", "t") || n.is("w", "drawing"));
        let mut text = String::new();
        let mut emitted = false;
        for e in content {
            if e.is("w", "t") {
                text.push_str(&e.text());
            } else if e.is("w", "tab") {
                text.push('\t');
            } else if e.is("w", "br") && matches!(e.attr("w:type"), Some("page" | "column")) {
                if !text.is_empty() || !p.floats.is_empty() {
                    p.spans = vec![Span::Text(std::mem::take(&mut text))];
                    self.blocks.push(Block::Paragraph(p.clone()));
                    p.floats.clear();
                    p.id = self.id();
                }
                self.blocks.push(if e.attr("w:type") == Some("column") {
                    Block::ColumnBreak
                } else {
                    Block::PageBreak
                });
                emitted = true;
            } else if e.is("w", "drawing") {
                self.drawing(e, &mut p)?;
            } else if e.is("m", "oMath") {
                if !text.is_empty() {
                    p.spans = vec![Span::Text(std::mem::take(&mut text))];
                    self.blocks.push(Block::Paragraph(p.clone()));
                    p.floats.clear();
                    p.id = self.id();
                }
                let id = self.id();
                self.blocks.push(Block::Math {
                    id,
                    omath: e.xml(),
                    size_half_points: p.size_half_points,
                });
                emitted = true;
            } else {
                text.push('\n');
            }
        }
        if !text.is_empty() || !p.floats.is_empty() || !emitted {
            p.spans = if plain_runs && !runs.is_empty() {
                runs.into_iter()
                    .map(|r| Span::Styled {
                        text: r.text,
                        style: run_style(r.style),
                    })
                    .collect()
            } else {
                vec![Span::Text(text)]
            };
            self.blocks.push(Block::Paragraph(p));
        }
        if let Some(s) = pr.and_then(|p| p.child("w", "sectPr")) {
            self.section(Some(s))?;
        }
        Ok(())
    }
    fn drawing(&mut self, e: &Element, p: &mut Paragraph) -> io::Result<()> {
        let Some(owner) = e
            .elements()
            .find(|el| el.is("wp", "inline") || el.is("wp", "anchor"))
        else {
            return Ok(());
        };
        let image = owner
            .descendants("a", "blip")
            .first()
            .and_then(|b| b.attr("r:embed"))
            .and_then(|rid| self.source.relation(rid))
            .filter(|r| !r.external);
        let extent = owner.child("wp", "extent");
        let (width, height) = (
            extent.and_then(|v| number(v, "cx")).unwrap_or(pt(144)),
            extent.and_then(|v| number(v, "cy")).unwrap_or(pt(96)),
        );
        let off = |dir| {
            owner
                .child("wp", dir)
                .and_then(|v| v.child("wp", "posOffset"))
                .and_then(|v| v.text().parse::<i64>().ok())
                .unwrap_or(0)
                .clamp(-1_000_000_000, 1_000_000_000)
        };
        let mut caption = owner
            .descendants("w", "txbxContent")
            .iter()
            .map(|e| visible_text(e))
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(rel) = image {
            let mut bytes = Vec::new();
            self.pkg
                .part(&rel.target)?
                .take((16 << 20) + 1)
                .read_to_end(&mut bytes)?;
            let img = if bytes.len() <= 16 << 20 {
                self.doc.add_image(bytes).ok()
            } else {
                None
            };
            if let Some(id) = img {
                self.pictures.entry(p.id).or_default().push_back(id);
            } else {
                self.doc.warn("部分图片格式或尺寸暂不支持");
                caption = owner
                    .child("wp", "docPr")
                    .and_then(|v| v.attr("descr"))
                    .unwrap_or("图片")
                    .to_owned();
            }
        } else if caption.is_empty() {
            self.doc.warn("部分绘图对象暂未显示");
            return Ok(());
        }
        p.floats.push(FloatingBox {
            offset: BoxEmu {
                x: off("positionH"),
                y: off("positionV"),
                width: width.clamp(1, 1_000_000_000),
                height: height.clamp(1, 1_000_000_000),
            },
            horizontal: match owner
                .child("wp", "positionH")
                .and_then(|v| v.attr("relativeFrom"))
            {
                Some("page") => HorizontalOrigin::Page,
                Some("margin") => HorizontalOrigin::Margin,
                _ => HorizontalOrigin::Column,
            },
            vertical: match owner
                .child("wp", "positionV")
                .and_then(|v| v.attr("relativeFrom"))
            {
                Some("page") => VerticalOrigin::Page,
                Some("margin") => VerticalOrigin::Margin,
                _ => VerticalOrigin::Paragraph,
            },
            wrap: if owner.is("wp", "inline") {
                Wrap::TopBottom { clearance: 0 }
            } else {
                Wrap::Overlay
            },
            text: caption,
        });
        Ok(())
    }
    fn section(&mut self, from: Option<&Element>) -> io::Result<()> {
        let mut page = PageSpec::default();
        let mut start = SectionBreak::NextPage;
        if let Some(el) = from {
            let s = docx::Section::read(el)?;
            if let Some(v) = s.width {
                page.width = twip(v.0.clamp(1, 31680));
            }
            if let Some(v) = s.height {
                page.height = twip(v.0.clamp(1, 31680));
            }
            for (i, v) in s.margins.into_iter().enumerate() {
                if let Some(v) = v {
                    page.margins[i] = twip(v.0.clamp(0, 31680));
                }
            }
            start = match s.break_type.as_deref() {
                Some("continuous") => SectionBreak::Continuous,
                Some("oddPage") => SectionBreak::OddPage,
                Some("evenPage") => SectionBreak::EvenPage,
                _ => SectionBreak::NextPage,
            };
            if let Some(count) = s.column_count {
                page.columns = Columns::Equal {
                    count: count.clamp(1, 256) as u16,
                    gap: twip(s.column_gap.map_or(720, |v| v.0).clamp(0, 31680)),
                };
            }
            page.title_page = s.first_page;
            for ((kind, variant), rid) in s.bands {
                if let Some(part) = self
                    .source
                    .relation(&rid)
                    .and_then(|r| self.source.parts.get(&r.target))
                {
                    let band = if kind == "header" {
                        &mut page.header
                    } else {
                        &mut page.footer
                    };
                    let story = Some(vec![Span::Text(visible_text(part))]);
                    match variant.as_str() {
                        "first" => band.first = story,
                        "even" => {
                            band.even = story;
                            page.even_bands = true
                        }
                        _ => band.default = story,
                    }
                }
            }
        }
        self.sections.push(Section {
            start,
            page,
            blocks: std::mem::take(&mut self.blocks),
        });
        Ok(())
    }
    fn visit(&mut self, e: &Element) -> io::Result<()> {
        if e.is("w", "p") {
            return self.paragraph(e);
        }
        if e.is("w", "sectPr") {
            return self.section(Some(e));
        }
        if e.is("w", "tbl") {
            let table = self.source.parse_table(e)?;
            let rows = table
                .rows
                .into_iter()
                .map(|row| {
                    row.cells
                        .into_iter()
                        .map(|c| RichCell {
                            // A blank cell needs a shaped line for caret placement, just like a blank paragraph.
                            text: if c.text.is_empty() {
                                "\u{a0}".to_owned()
                            } else {
                                c.text
                            },
                            col_span: c.col_span.max(1),
                            row_span: c.row_span.max(1),
                            covered: c.v_merge == docx::VerticalMerge::Continue,
                            fill: c.fill.as_deref().and_then(rgb),
                            border: c.borders.top.as_deref().and_then(rgb).map(|p| (p, twip(8))),
                            bold: c.bold,
                            alignment: alignment(c.alignment.as_deref()),
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            if !rows.is_empty() {
                let id = self.id();
                self.blocks.push(Block::RichTable(RichTable {
                    id,
                    column_widths: table.grid_cols.into_iter().map(|w| twip(w.0)).collect(),
                    rows,
                    header_rows: table.header_rows,
                }));
            }
        } else if !e.is("w", "del") {
            for child in e.elements() {
                self.visit(child)?;
            }
        }
        Ok(())
    }
}
fn alignment(s: Option<&str>) -> ParagraphAlignment {
    match s {
        Some("center") => ParagraphAlignment::Center,
        Some("right" | "end") => ParagraphAlignment::Right,
        Some("both" | "distribute") => ParagraphAlignment::Justify,
        _ => ParagraphAlignment::Left,
    }
}
pub(super) fn run_style(s: docx::ResolvedStyle) -> RunStyle {
    RunStyle {
        family: s.east_asia.or(s.ascii),
        size_half_points: s.size.map(|v| v.0.clamp(1, 1600) as u16),
        bold: s.bold,
        italic: s.italic,
        underline: s.underline,
        strike: s.strike,
        color: s.color.as_deref().and_then(word_color),
        highlight: s.highlight.as_deref().and_then(word_color),
    }
}
pub(super) fn word_color(s: &str) -> Option<Rgba> {
    let value = match s {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "black" => "000000",
        "white" => "FFFFFF",
        other => other,
    };
    match rgb(value)? {
        Paint::Authored(c) => Some(c),
        _ => None,
    }
}
fn enabled(e: &Element) -> bool {
    !matches!(e.attr("w:val"), Some("0" | "false" | "off"))
}
fn inline<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    if ["t", "tab", "br", "cr", "drawing"]
        .iter()
        .any(|s| e.is("w", s))
        || e.is("m", "oMath")
    {
        out.push(e);
    } else if !e.is("w", "del") && !e.is("w", "pPr") && !e.is("w", "rPr") {
        for c in e.elements() {
            inline(c, out);
        }
    }
}
// Preserve the paginator's actual column widths (including merged and aligned cells).
// Vertical table edges have two path elements and their coordinates are in points.
fn table_borders(display: &DisplayList) -> BTreeMap<(i64, i64), Vec<i64>> {
    use wenlan_model::drawing::PathElement;
    let mut rows = BTreeMap::<_, Vec<i64>>::new();
    let emu = |p: f64| (p * 12700.).round() as i64;
    for item in &display.items {
        if let DrawCommand::Path(path) = &item.command
            && let [PathElement::Move(a), PathElement::Line(b)] = path.path.elements.as_slice()
            && a.x == b.x
            && b.y > a.y
        {
            rows.entry((emu(a.y), emu(b.y))).or_default().push(emu(a.x));
        }
    }
    for edges in rows.values_mut() {
        edges.sort_unstable();
        edges.dedup();
    }
    rows
}
fn visible_text(e: &Element) -> String {
    let mut paragraphs = Vec::new();
    for p in e.descendants("w", "p") {
        let mut parts = Vec::new();
        inline(p, &mut parts);
        paragraphs.push(
            parts
                .iter()
                .map(|n| {
                    if n.is("w", "tab") {
                        "\t".into()
                    } else if n.is("w", "br") {
                        "\n".into()
                    } else {
                        n.text()
                    }
                })
                .collect::<String>(),
        );
    }
    paragraphs.join("\n")
}
pub(super) fn read(reader: impl Read + Seek) -> io::Result<Document> {
    let mut pkg = Package::open(reader, Default::default())?;
    let source = docx::Document::read(&mut pkg)?;
    let mut doc = Document::default();
    let mut importer = Import {
        pkg: &mut pkg,
        source: &source,
        doc: &mut doc,
        blocks: vec![],
        sections: vec![],
        pictures: BTreeMap::new(),
        next: 0,
        block_index: 0,
        owners: BTreeMap::new(),
        lists: Default::default(),
    };
    for (index, el) in source.try_body()?.elements().enumerate() {
        importer.block_index = index;
        importer.visit(el)?;
    }
    if importer.sections.is_empty() || !importer.blocks.is_empty() {
        importer.section(None)?;
    }
    let model = Arc::new(WordDocument {
        id: document_id(),
        revision: 0,
        sections: importer.sections,
        notes: Default::default(),
        view: View::Final,
    });
    let mut images = importer.pictures;
    let owners = importer.owners;
    let mut cells = BTreeMap::<usize, usize>::new();
    let mut paginator = Paginator::default();
    for page in paginator.paginate(model.clone())?.pages {
        let mut display = page.display.clone();
        let mut hits: Vec<super::word_edit::Hit> = Vec::new();
        let mut header_cells = BTreeMap::<usize, usize>::new();
        let borders = table_borders(&display);
        for place in &page.placements {
            if let Some(block) = place.block.and_then(|id| owners.get(&id)).copied()
                && matches!(
                    place.role,
                    Role::Body | Role::TableCell | Role::RepeatedHeader
                )
            {
                if place.role != Role::RepeatedHeader {
                    header_cells.remove(&block);
                }
                let cell = if place.role == Role::Body {
                    None
                } else {
                    let counts = if place.role == Role::RepeatedHeader {
                        &mut header_cells
                    } else {
                        &mut cells
                    };
                    let n = counts.entry(block).or_default();
                    if place.source.start == 0 {
                        *n += 1;
                    }
                    Some(n.saturating_sub(1))
                };
                let b = place.bounds;
                let pt = |n: i64| n as f32 / 12700.;
                let width = if cell.is_none() {
                    model
                        .sections
                        .get(page.section)
                        .filter(|s| matches!(s.page.columns, Columns::Equal { count: 1, .. }))
                        .map_or(b.width, |s| {
                            (s.page.width - s.page.margins[1] - b.x).max(b.width)
                        })
                } else {
                    b.width
                };
                let mut hit = super::word_edit::Hit {
                    target: super::word_edit::Target { block, cell },
                    rect: iced::Rectangle {
                        x: pt(b.x),
                        y: pt(b.y),
                        width: pt(width).max(24.),
                        height: pt(b.height).max(12.),
                    },
                };
                if cell.is_some()
                    && let Some((&(top, bottom), edges)) =
                        borders.range(..=(b.y, i64::MAX)).next_back()
                    && b.y < bottom
                {
                    let index = edges.partition_point(|&x| x <= b.x);
                    if let (Some(left), Some(right)) = (
                        index.checked_sub(1).and_then(|i| edges.get(i)),
                        edges.get(index),
                    ) {
                        hit.rect = iced::Rectangle {
                            x: pt(*left),
                            y: pt(top),
                            width: pt(right - left),
                            height: pt(bottom - top),
                        };
                    }
                }
                if let Some(last) = hits.last_mut().filter(|h| h.target == hit.target) {
                    last.rect = last.rect.union(&hit.rect);
                } else {
                    hits.push(hit);
                }
            }
            if place.role == Role::Float
                && place.text.is_empty()
                && let Some(asset) = place
                    .block
                    .and_then(|b| images.get_mut(&b))
                    .and_then(VecDeque::pop_front)
            {
                let b = place.bounds;
                let pts = |emu: i64| emu as f64 / 12700.;
                display.items.push(DrawItem {
                    anchor: None,
                    command: DrawCommand::Image(PlacedImage {
                        asset,
                        destination: Rect {
                            x: pts(b.x),
                            y: pts(b.y),
                            width: pts(b.width),
                            height: pts(b.height),
                        },
                    }),
                });
            }
        }
        doc.word_hits.push(hits);
        doc.push(format!("第 {} 页", page.number), display);
    }
    doc.fonts = paginator.fonts().clone();
    Ok(doc)
}
