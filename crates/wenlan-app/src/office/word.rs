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
        let fallback = Element::word("r");
        let first = owner
            .descendants("w", "r")
            .first()
            .copied()
            .unwrap_or(&fallback);
        let style = self.source.resolved_style(owner, first)?;
        p.alignment = alignment(style.alignment.as_deref());
        p.indent_left = style.indent_left.map_or(0, |x| twip(x.0));
        p.indent_right = style.indent_right.map_or(0, |x| twip(x.0));
        p.first_line_indent = style.first_line_indent.map_or(0, |x| twip(x.0));
        p.tab_stops = style
            .tabs
            .iter()
            .map(|&v| twip(v.clamp(0, 31680)))
            .collect();
        p.tab_alignment = style
            .tab_alignment
            .iter()
            .map(|(v, kind)| {
                (
                    twip((*v).clamp(0, 31680)),
                    match kind.as_str() {
                        "center" => TabAlignment::Center,
                        "decimal" => TabAlignment::Decimal,
                        _ => TabAlignment::Right,
                    },
                )
            })
            .collect();
        p.shading = style.shading.as_deref().and_then(rgb);
        p.edges = style.edges.map(|edge| {
            edge.map(|(color, sz)| {
                (
                    rgb(&color).unwrap_or(Paint::Theme(T::ImportantText)),
                    pt(1) * sz.clamp(1, 96) / 8,
                )
            })
        });
        if let Some(line) = style.line {
            p.leading = match style.line_rule.as_deref() {
                Some("exact") => Leading::Exact(twip(line.max(1))),
                Some("atLeast") => Leading::AtLeast(twip(line.max(1))),
                _ => Leading::Multiple((line.clamp(1, 15728) * 1000 / 240).clamp(1, 65535) as u16),
            };
        }
        if let Some(num) = style.list_num_id {
            p.list_marker =
                self.source
                    .resolve_list_marker(num, style.list_ilvl.unwrap_or(0), &mut self.lists);
        }
        let mut tokens = vec![];
        let mut fields = Vec::new();
        inline_tokens(
            self.source,
            owner,
            owner,
            &RunStyle::default(),
            None,
            &mut fields,
            &mut tokens,
        )?;
        p.spans.clear();
        let mut emitted = false;
        for token in tokens {
            match token {
                Inline::Span(span) => p.spans.push(span),
                Inline::Drawing(e) => self.drawing(e, &mut p)?,
                other => {
                    if !p.spans.is_empty() || !p.floats.is_empty() {
                        self.blocks.push(Block::Paragraph(p.clone()));
                        p.spans.clear();
                        p.floats.clear();
                        p.id = self.id();
                    }
                    match other {
                        Inline::Break(column) => self.blocks.push(if column {
                            Block::ColumnBreak
                        } else {
                            Block::PageBreak
                        }),
                        Inline::Math(e) => {
                            let id = self.id();
                            self.blocks.push(Block::Math {
                                id,
                                omath: e.xml(),
                                size_half_points: p.size_half_points,
                            });
                        }
                        _ => unreachable!(),
                    }
                    emitted = true;
                }
            }
        }
        if !p.spans.is_empty() || !p.floats.is_empty() || !emitted {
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
            if let Some(data) = self.source.added_binary(&rel.target) {
                bytes.extend_from_slice(
                    data.get(..data.len().min((16 << 20) + 1))
                        .unwrap_or_default(),
                );
            } else {
                self.pkg
                    .part(&rel.target)?
                    .take((16 << 20) + 1)
                    .read_to_end(&mut bytes)?;
            }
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
            if let Some(margins) = el.child("w", "pgMar") {
                for (key, distance) in [
                    ("w:header", &mut page.header_distance),
                    ("w:footer", &mut page.footer_distance),
                ] {
                    if let Some(distance_twips) =
                        margins.attr(key).and_then(|v| v.parse::<i64>().ok())
                    {
                        *distance = twip(distance_twips.clamp(0, 31680));
                    }
                }
            }
            page.even_bands = self
                .source
                .parts
                .values()
                .find(|el| el.is("w", "settings"))
                .and_then(|el| el.child("w", "evenAndOddHeaders"))
                .is_some_and(|el| !matches!(el.attr("w:val"), Some("false" | "0" | "off")));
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
                    let story = Some(band_story(self.source, part)?);
                    match variant.as_str() {
                        "first" => band.first = story,
                        "even" => band.even = story,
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
        if e.is("mc", "AlternateContent") {
            if let Some(c) = e.alternate_branch() {
                self.visit(c)?;
            }
            return Ok(());
        }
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
                            border: None,
                            edges: {
                                let colors = [
                                    &c.borders.top,
                                    &c.borders.right,
                                    &c.borders.bottom,
                                    &c.borders.left,
                                ];
                                std::array::from_fn(|i| {
                                    colors[i]
                                        .as_deref()
                                        .and_then(rgb)
                                        .map(|color| (color, pt(c.borders.widths[i]) / 8))
                                })
                            },
                            vertical: match c.vertical.as_deref() {
                                Some("center") => CellVertical::Center,
                                Some("bottom") => CellVertical::Bottom,
                                _ => CellVertical::Top,
                            },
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
enum Inline<'a> {
    Span(Span),
    Drawing(&'a Element),
    Math(&'a Element),
    Break(bool),
}
#[derive(Default)]
struct FieldFrame {
    code: String,
    result: bool,
    mapped: bool,
}
fn mapped_field(code: &str) -> Option<Field> {
    let mut words = code.split_whitespace();
    match words.next()?.to_ascii_uppercase().as_str() {
        "PAGE" => Some(Field::Page),
        "NUMPAGES" => Some(Field::NumPages),
        "REF" => Some(Field::Ref(words.next()?.to_owned())),
        "PAGEREF" => Some(Field::PageRef(words.next()?.to_owned())),
        _ => None,
    }
}
fn inline_tokens<'a>(
    doc: &docx::Document,
    p: &Element,
    e: &'a Element,
    style: &RunStyle,
    revision: Option<bool>,
    fields: &mut Vec<FieldFrame>,
    out: &mut Vec<Inline<'a>>,
) -> io::Result<()> {
    if e.is("mc", "AlternateContent") {
        if let Some(c) = e.alternate_branch() {
            inline_tokens(doc, p, c, style, revision, fields, out)?;
        }
        return Ok(());
    }
    if e.is("w", "pPr") || e.is("w", "rPr") {
        return Ok(());
    }
    if e.is("w", "fldChar") {
        match e.attr("w:fldCharType") {
            Some("begin") => fields.push(FieldFrame::default()),
            Some("separate") => {
                if let Some(f) = fields.last_mut() {
                    f.result = true;
                    if let Some(field) = mapped_field(&f.code) {
                        f.mapped = true;
                        out.push(Inline::Span(Span::Field(field)));
                    }
                }
            }
            Some("end") => {
                fields.pop();
            }
            _ => {}
        }
        return Ok(());
    }
    if e.is("w", "instrText") {
        if let Some(f) = fields.last_mut() {
            f.code.push_str(&e.text());
        }
        return Ok(());
    }
    if e.is("w", "fldSimple")
        && let Some(field) = e.attr("w:instr").and_then(mapped_field)
    {
        out.push(Inline::Span(Span::Field(field)));
        return Ok(());
    }
    if e.is("w", "drawing") {
        out.push(Inline::Drawing(e));
        return Ok(());
    }
    if e.is("m", "oMath") {
        out.push(Inline::Math(e));
        return Ok(());
    }
    if e.is("w", "br") && matches!(e.attr("w:type"), Some("page" | "column")) {
        out.push(Inline::Break(e.attr("w:type") == Some("column")));
        return Ok(());
    }
    let text = if e.is("w", "t") || e.is("w", "delText") {
        Some(e.text())
    } else if e.is("w", "tab") {
        Some("\t".into())
    } else if e.is("w", "br") || e.is("w", "cr") {
        Some("\n".into())
    } else {
        None
    };
    if let Some(text) = text {
        if fields.iter().all(|f| f.result && !f.mapped) {
            out.push(Inline::Span(match revision {
                Some(deleted) => Span::Revised {
                    text,
                    style: style.clone(),
                    deleted,
                },
                None => Span::Styled {
                    text,
                    style: style.clone(),
                },
            }));
        }
        return Ok(());
    }
    let revision = if e.is("w", "ins") {
        Some(false)
    } else if e.is("w", "del") {
        Some(true)
    } else {
        revision
    };
    let resolved;
    let style = if e.is("w", "r") {
        resolved = run_style(doc.resolved_style(p, e)?);
        &resolved
    } else {
        style
    };
    for child in e.elements() {
        inline_tokens(doc, p, child, style, revision, fields, out)?;
    }
    Ok(())
}
fn band_story(doc: &docx::Document, root: &Element) -> io::Result<Story> {
    let mut story = vec![];
    for (i, p) in root.descendants("w", "p").into_iter().enumerate() {
        if i > 0 {
            story.push(Span::Text("\n".into()));
        }
        let mut tokens = vec![];
        inline_tokens(
            doc,
            p,
            p,
            &RunStyle::default(),
            None,
            &mut vec![],
            &mut tokens,
        )?;
        for item in tokens {
            if let Inline::Span(span) = item {
                story.push(span);
            }
        }
    }
    Ok(story)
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
    let mut source = docx::Document::read(&mut pkg)?;
    source.load_theme_fonts(&mut pkg)?;
    let mut session = Session::default();
    session.full(&source, &mut pkg, 0, View::Final)
}
#[derive(Default)]
pub(super) struct Session {
    paginator: Paginator,
    pkg: Option<Package<Cursor<Arc<[u8]>>>>,
    assets: Document,
    owners: BTreeMap<BlockId, usize>,
    slots: BTreeMap<usize, (usize, usize, BlockId)>,
    pictures: BTreeMap<BlockId, VecDeque<AssetId>>,
    generation: u64,
    last_change: Option<(u64, usize)>,
    pub(super) stats: LayoutStats,
}
impl Session {
    pub(super) fn render(
        &mut self,
        source: &docx::Document,
        bytes: Arc<[u8]>,
        generation: u64,
        changed: Option<(u64, usize)>,
        markup: bool,
    ) -> io::Result<Document> {
        let view = if markup { View::Markup } else { View::Final };
        if generation < self.generation {
            // A late print/preview task may still need its own older snapshot.
            let mut original = Package::open(Cursor::new(bytes), Default::default())?;
            return Self::default().full(source, &mut original, generation, view);
        }
        let mut pkg = match self.pkg.take() {
            Some(pkg) => pkg,
            None => Package::open(Cursor::new(bytes), Default::default())?,
        };
        let result = self.render_with(source, &mut pkg, generation, changed, view);
        self.pkg = Some(pkg);
        result
    }
    fn render_with<R: Read + Seek>(
        &mut self,
        source: &docx::Document,
        pkg: &mut Package<R>,
        generation: u64,
        changed: Option<(u64, usize)>,
        view: View,
    ) -> io::Result<Document> {
        if generation == self.generation
            && self.paginator.current().is_some_and(|m| m.view == view)
            && let Some(layout) = self.paginator.cached_layout()
        {
            return self.pages(layout);
        }
        if self.paginator.current().is_some_and(|m| m.view == view)
            && let Some((base, owner)) = changed
            && (base == self.generation || self.last_change == changed)
            && let Some(&(section, index, id)) = self.slots.get(&owner)
            && let Some(p) = source.body().elements().nth(owner).filter(|n| {
                n.is("w", "p")
                    && n.descendants("w", "numPr").is_empty()
                    && n.descendants("w", "sectPr").is_empty()
            })
        {
            let prev = self
                .paginator
                .current()
                .and_then(|m| m.sections.get(section))
                .and_then(|s| s.blocks.get(index));
            let old_marker = if let Some(Block::Paragraph(p)) = prev {
                p.list_marker.clone()
            } else {
                None
            };
            let mut imp = Import {
                pkg,
                source,
                doc: &mut self.assets,
                blocks: vec![],
                sections: vec![],
                next: id.get() - 1,
                block_index: owner,
                owners: Default::default(),
                lists: Default::default(),
                pictures: Default::default(),
            };
            imp.paragraph(p)?;
            if imp.sections.is_empty()
                && imp.blocks.len() == 1
                && let Some(Block::Paragraph(mut block)) = imp.blocks.pop()
            {
                block.list_marker = old_marker;
                self.pictures.remove(&id);
                self.pictures.extend(imp.pictures);
                let layout = self.paginator.update_block(
                    section,
                    index,
                    Block::Paragraph(block),
                    generation,
                )?;
                self.generation = generation;
                self.last_change = changed;
                return self.pages(layout);
            }
        }
        self.full(source, pkg, generation, view)
    }
    fn full<R: Read + Seek>(
        &mut self,
        source: &docx::Document,
        pkg: &mut Package<R>,
        generation: u64,
        view: View,
    ) -> io::Result<Document> {
        self.assets = Document::default();
        let mut importer = Import {
            pkg,
            source,
            doc: &mut self.assets,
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
            revision: generation,
            sections: importer.sections,
            notes: Default::default(),
            view,
        });
        self.owners = importer.owners;
        self.pictures = importer.pictures;
        self.slots.clear();
        let mut multi = std::collections::BTreeSet::new();
        for (si, section) in model.sections.iter().enumerate() {
            for (bi, b) in section.blocks.iter().enumerate() {
                if let Block::Paragraph(p) = b
                    && let Some(&owner) = self.owners.get(&p.id)
                {
                    if self.slots.insert(owner, (si, bi, p.id)).is_some() {
                        multi.insert(owner);
                    }
                }
            }
        }
        for owner in multi {
            self.slots.remove(&owner);
        }
        let layout = self.paginator.paginate(model)?;
        self.generation = generation;
        self.last_change = None;
        self.pages(layout)
    }
    fn pages(&mut self, layout: Paginated) -> io::Result<Document> {
        self.stats = layout.stats;
        let model = self
            .paginator
            .current()
            .ok_or_else(|| invalid("缺少分页模型"))?;
        let mut doc = Document {
            assets: self.assets.assets.clone(),
            images: self.assets.images.clone(),
            decoded_bytes: self.assets.decoded_bytes,
            warnings: self.assets.warnings.clone(),
            ..Default::default()
        };
        let owners = &self.owners;
        let mut images = self.pictures.clone();
        let mut cells = BTreeMap::<usize, usize>::new();
        for page in layout.pages {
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
        doc.fonts = self.paginator.fonts().clone();
        Ok(doc)
    }
}

#[cfg(test)]
mod wave4 {
    use super::*;
    #[test]
    fn rich_tokens_fields_revision_switch_and_alternate_content() -> io::Result<()> {
        let mut source = docx::Document::new();
        let p = Element::from_xml(
            r#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><w:pPr><w:spacing w:line="440" w:lineRule="atLeast"/><w:ind w:right="120" w:hanging="100"/><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs><w:shd w:fill="F1F2F3"/><w:pBdr><w:bottom w:val="single" w:color="204060" w:sz="8"/></w:pBdr></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>正文</w:t><w:tab/></w:r><w:hyperlink><w:r><w:rPr><w:i/></w:rPr><w:t>链接</w:t><w:br/></w:r></w:hyperlink><w:ins w:id="1"><w:r><w:rPr><w:b/></w:rPr><w:t>增</w:t></w:r></w:ins><w:del w:id="2"><w:r><w:delText>删</w:delText></w:r></w:del><mc:AlternateContent><mc:Choice Requires="unknown"><w:r><w:t>未支持</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>后备</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>"#,
        )?;
        *source.body_mut().child_mut("w", "p").unwrap() = p;
        source.set_header_text("报告")?;
        let h = source
            .parts
            .values_mut()
            .find(|p| p.is("w", "hdr"))
            .unwrap()
            .child_mut("w", "p")
            .unwrap();
        h.push(
            Element::word("fldSimple")
                .with_attr("w:instr", " NUMPAGES ")
                .with(docx::run("999")),
        );
        let mut data = vec![];
        source.write_new(&mut data)?;
        let bytes: Arc<[u8]> = data.into();
        let mut session = Session::default();
        session.render(&source, bytes.clone(), 0, None, false)?;
        let model = session.paginator.current().unwrap();
        let Block::Paragraph(p) = &model.sections[0].blocks[0] else {
            panic!("expected paragraph")
        };
        assert_eq!(p.leading, Leading::AtLeast(twip(440)));
        assert_eq!(p.indent_right, twip(120));
        assert!(p.shading.is_some());
        assert!(p.edges[2].is_some());
        assert_eq!(p.tab_stops, [twip(720)]);
        assert!(
            p.spans
                .iter()
                .any(|v| matches!(v,Span::Styled{text,style} if text=="链接"&&style.italic))
        );
        assert!(
            p.spans
                .iter()
                .any(|v| matches!(v,Span::Styled{text,style} if text=="\t"&&style.bold))
        );
        assert!(p.spans.iter().any(
            |v| matches!(v,Span::Revised{text,style,deleted:false} if text=="增"&&style.bold)
        ));
        assert!(
            p.spans
                .iter()
                .any(|v| matches!(v,Span::Styled{text,..} if text=="后备"))
        );
        let placed = |s: &Session| {
            s.paginator.cached_layout().unwrap().pages[0]
                .placements
                .iter()
                .map(|l| l.text.clone())
                .collect::<String>()
        };
        let text = placed(&session);
        assert!(!text.contains("删"));
        assert!(!text.contains("999"));
        assert!(text.contains("报告1"));
        session.render(&source, bytes, 1, None, true)?;
        assert!(placed(&session).contains("删"));
        Ok(())
    }
}
