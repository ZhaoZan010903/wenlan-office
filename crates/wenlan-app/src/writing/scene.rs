use super::*;
use crate::ui::motion::{self, Tween};
use wenlan_doc::{
    display::{line_items, place_items, rect_path},
    shaping::TextStyle,
};
use wenlan_model::{
    drawing::{
        ColorToken as T, DisplayList, DrawCommand, DrawItem, GlyphRun, Paint, PaintedPath,
        SourceAnchor, TextAnchor, Transform,
    },
    id::{BlockId, DocumentId},
};

pub(super) struct HitBox {
    pub lo: usize,
    pub hi: usize,
    pub rtl: bool,
    pub rect: Rect,
}
#[derive(Copy, Clone)]
enum Coordinates {
    Bytes,
    Units,
}
fn box_at(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width: width.max(0.01),
        height: height.max(0.01),
    }
}
fn fill(r: Rect, token: T) -> DrawItem {
    DrawItem {
        command: DrawCommand::Path(PaintedPath {
            path: rect_path(r),
            fill: Some(Paint::Theme(token)),
            stroke: None,
        }),
        anchor: None,
    }
}
fn display_id() -> DocumentId {
    DocumentId::from_u128(1).expect("nonzero document anchor")
}
fn block(i: usize) -> BlockId {
    BlockId::from_u128(i as u128 + 1).expect("nonzero block anchor")
}
fn ink(c: T) -> Paint {
    Paint::Theme(c)
}
struct Scene {
    list: DisplayList,
    boxes: Vec<HitBox>,
    gutter: Vec<(Range<f64>, usize, bool)>,
    assets: Assets,
    tools: Vec<(Rect, usize, WritingMsg)>,
    selection: Range<usize>,
    hits: Vec<Range<usize>>,
}
impl Scene {
    fn new(
        w: f64,
        h: f64,
        assets: Assets,
        selection: Range<usize>,
        hits: Vec<Range<usize>>,
    ) -> Self {
        let rect = box_at(0., 0., w, h);
        Self {
            list: DisplayList {
                page: rect,
                items: vec![fill(rect, T::Paper)],
            },
            boxes: vec![],
            gutter: vec![],
            assets,
            tools: vec![],
            selection,
            hits,
        }
    }
    fn decorations(&mut self, start: usize) {
        for b in &self.boxes[start..] {
            let r = &self.selection;
            if b.lo < r.end && b.hi > r.start {
                self.list.items.push(fill(b.rect, T::Selected));
            } else if self.hits.iter().any(|r| r.start < b.hi && r.end > b.lo) {
                self.list.items.push(fill(b.rect, T::Hover));
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn code_button(
        &mut self,
        sh: &mut Shaper,
        label: &str,
        x: f64,
        y: f64,
        i: usize,
        msg: WritingMsg,
        chosen: bool,
    ) -> io::Result<f64> {
        let n = self.list.items.len();
        let w = self.label(
            sh,
            label,
            x + 7.,
            y + 3.,
            11.,
            if matches!(msg, WritingMsg::CopyCode) && label.contains('✓') {
                T::SyntaxString
            } else if chosen {
                T::Primary
            } else {
                T::ImportantText
            },
        )? + if matches!(msg, WritingMsg::LanguagePicker) {
            25.
        } else {
            14.
        };
        let r = box_at(x, y, w, 21.);
        let p = PaintedPath {
            path: rect_path(r),
            fill: Some(ink(if chosen { T::Selected } else { T::Card })),
            stroke: Some(wenlan_model::drawing::Stroke {
                width: 1.,
                paint: ink(T::Border),
            }),
        };
        self.list.items.insert(
            n,
            DrawItem {
                command: DrawCommand::Path(p),
                anchor: None,
            },
        );
        if matches!(msg, WritingMsg::LanguagePicker) {
            use wenlan_model::drawing::{FillRule, Path as Outline, PathElement as E, Point};
            let x = x + w - 12.;
            let cy = y + 9.;
            self.list.items.push(DrawItem {
                anchor: None,
                command: DrawCommand::Path(PaintedPath {
                    path: Outline {
                        elements: vec![
                            E::Move(Point { x, y: cy }),
                            E::Line(Point { x: x + 7., y: cy }),
                            E::Line(Point {
                                x: x + 3.5,
                                y: cy + 4.,
                            }),
                            E::Close,
                        ],
                        rule: FillRule::NonZero,
                    },
                    fill: Some(ink(T::ImportantText)),
                    stroke: None,
                }),
            });
        }
        self.tools.push((r, i, msg));
        Ok(w)
    }
    fn label(
        &mut self,
        sh: &mut Shaper,
        text: &str,
        x: f64,
        y: f64,
        size: f64,
        color: T,
    ) -> io::Result<f64> {
        let para = sh.shape(
            text,
            &TextStyle {
                size_pt: size * 0.75,
                paint: ink(color),
                ..Default::default()
            },
            None,
        )?;
        let Some(line) = para.lines.first() else {
            return Ok(0.);
        };
        place_items(
            &mut self.list.items,
            &line_items(line, 0., 0., None),
            x,
            y,
            4. / 3.,
        );
        Ok(line.width)
    }
    fn collect(
        &mut self,
        items: &[DrawItem],
        sh: &Shaper,
        base: Transform,
        src: &str,
        native: usize,
        coords: Coordinates,
    ) {
        let mut transform = base;
        let mut stack = vec![];
        let mut last: Option<(usize, usize, usize)> = None;
        for item in items {
            match &item.command {
                DrawCommand::Save => stack.push(transform),
                DrawCommand::Restore => {
                    if let Some(t) = stack.pop() {
                        transform = t;
                    }
                }
                DrawCommand::Transform(local) => {
                    if let Ok(t) = transform.concat(*local) {
                        transform = t;
                    }
                }
                DrawCommand::Glyphs(g) => {
                    if let Some(face) = sh.fonts().get(g.font, g.face_index) {
                        self.assets.insert_font(g.font, face.data.clone());
                    }
                    let Some(SourceAnchor::Text(a)) = &item.anchor else {
                        continue;
                    };
                    let r = (a.start as usize).saturating_sub(native)
                        ..(a.end as usize).saturating_sub(native);
                    let region = src.get(r.clone());
                    let pos = if let Some(region) = region {
                        let hint = last
                            .filter(|&(s, e, _)| (s, e) == (r.start, r.end))
                            .map_or(0, |v| v.2);
                        let where_ = region
                            .get(hint..)
                            .and_then(|s| s.find(&g.text).map(|i| i + hint))
                            .or_else(|| region.find(&g.text));
                        if let Some(p) = where_ {
                            last = Some((r.start, r.end, p + g.text.len()));
                            Some(r.start + p)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    self.glyph_boxes(g, transform, src, native, coords, pos, r);
                }
                _ => {}
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn glyph_boxes(
        &mut self,
        run: &GlyphRun,
        t: Transform,
        src: &str,
        native: usize,
        coords: Coordinates,
        offset: Option<usize>,
        fallback: Range<usize>,
    ) {
        let rtl = run
            .glyphs
            .windows(2)
            .any(|p| p[0].cluster_start > p[1].cluster_start);
        let at = |p: usize| {
            native
                + match coords {
                    Coordinates::Bytes => p,
                    Coordinates::Units => src.get(..p).unwrap_or("").encode_utf16().count(),
                }
        };
        for g in &run.glyphs {
            let (a, b) = offset
                .map(|i| (i + g.cluster_start as usize, i + g.cluster_end as usize))
                .unwrap_or((fallback.start.min(src.len()), fallback.end.min(src.len())));
            let p = g.position;
            let x = t.a * p.x + t.c * p.y + t.e;
            let y = t.b * p.x + t.d * p.y + t.f;
            let size = run.size_pt * t.d.abs();
            let dx = g.advance.x * t.a;
            self.boxes.push(HitBox {
                lo: at(a),
                hi: at(b),
                rtl,
                rect: box_at(x.min(x + dx), y - size, dx.abs().max(1.), size * 1.36),
            });
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn raw(
        &mut self,
        sh: &mut Shaper,
        text: &str,
        start: usize,
        coords: Coordinates,
        line_num: usize,
        x: f64,
        y: f64,
        width: f64,
        wrap: bool,
        spans: &[(Range<usize>, TextStyle)],
        style: &TextStyle,
    ) -> io::Result<f64> {
        let para = sh.shape_rich(text, style, spans, wrap.then_some(width.max(10.)))?;
        let mut dy = 0.;
        for l in &para.lines {
            let a = SourceAnchor::Text(TextAnchor {
                document: display_id(),
                block: block(line_num),
                start: (start + l.range.start) as u64,
                end: (start + l.range.end.min(text.len())) as u64,
            });
            let items = line_items(l, 0., 0., Some(a));
            let t = Transform {
                a: 4. / 3.,
                d: 4. / 3.,
                e: x,
                f: y + dy,
                ..Transform::IDENTITY
            };
            let from = self.boxes.len();
            self.collect(&items, sh, t, text, start, coords);
            self.decorations(from);
            place_items(&mut self.list.items, &items, x, y + dy, 4. / 3.);
            dy += l.height.max(20.);
        }
        if text.is_empty() {
            self.boxes.push(HitBox {
                lo: start,
                hi: start,
                rtl: false,
                rect: box_at(x, y, 2., dy.max(19.)),
            });
        }
        Ok(dy.max(20.))
    }
    fn add_frame_fonts(&mut self, sh: &Shaper) {
        for item in &self.list.items {
            if let DrawCommand::Glyphs(g) = &item.command
                && let Some(f) = sh.fonts().get(g.font, g.face_index)
            {
                self.assets.insert_font(g.font, f.data.clone());
            }
        }
    }
}
impl Writing {
    pub fn hover_fence(&mut self, x: f32, y: f32) -> bool {
        let hovered = self
            .fence_regions
            .iter()
            .find(|(r, _)| {
                f64::from(x) >= r.x
                    && f64::from(x) <= r.x + r.width
                    && f64::from(y) >= r.y
                    && f64::from(y) <= r.y + r.height
            })
            .map(|(_, i)| *i);
        let block = self
            .block_regions
            .iter()
            .find(|(range, _)| range.contains(&f64::from(y)))
            .map(|(_, i)| *i);
        let changed = self.hovered_fence != hovered
            || (block != self.hover_block
                && matches!(&self.body,Body::Markdown{doc,..} if doc.view.focus));
        self.hover_block = block;
        self.hovered_fence = hovered;
        changed
    }
    pub fn frame(&mut self, width: f32, height: f32, theme: &Theme) -> anyhow::Result<Frame> {
        let key = (self.revision(), self.selected());
        if let Body::Markdown { doc, .. } = &self.body
            && self.style_selection.as_ref() != Some(&key)
        {
            self.inline_styles = doc.selection_styles();
            self.style_selection = Some(key);
        }
        let now = std::time::Instant::now();
        self.last_animation = now;
        let mut previous_focus = std::mem::take(&mut self.focus_opacity);
        self.sync_images()?;
        let w = f64::from(width.max(1.));
        let h = f64::from(height.max(1.));
        self.screen_width = w as f32;
        self.screen_height = h as f32;
        self.top = self.top.min(self.count_lines().saturating_sub(1));
        let mut sh = self.shaper.take().unwrap_or_default();
        let mut scene = Scene::new(
            w,
            h,
            self.assets.clone(),
            self.selected(),
            self.panel.hits.clone(),
        );
        let mut y = 22.;
        self.visual_rows.clear();
        self.block_regions.clear();
        let palette = self.theme.apply(theme);
        let flash = self.flash.and_then(|(line, time)| {
            let t = time.elapsed().as_secs_f64() / 0.88;
            (t < 1. && self.motion_enabled).then_some((line, (1. - t).powi(2) * 0.20))
        });
        let pulse = |r, alpha: f64| {
            let mut item = fill(r, T::Interaction);
            if let DrawCommand::Path(p) = &mut item.command {
                let mut color = palette.color(T::Interaction);
                color.a = (255. * alpha) as u8;
                p.fill = Some(Paint::Authored(color));
            }
            item
        };
        self.fence_regions.clear();
        let first = self.top;
        let mut last_line = first;
        let small = TextStyle {
            family: "'Cascadia Mono', Consolas, 'Microsoft YaHei', monospace".into(),
            size_pt: 10.5,
            ..Default::default()
        };
        let head = self.selection().1;
        if matches!(&self.body,Body::Markdown{doc,..} if doc.view.typewriter) {
            let line = self.line_at(head);
            if let Some(previous) = self.typewriter_line
                && line != previous
                && self.motion_enabled
            {
                let start = self
                    .boxes
                    .iter()
                    .find(|b| b.lo <= head && head <= b.hi)
                    .map_or_else(
                        || (self.caret.y + (line as f64 - previous as f64) * 21.).clamp(0., h),
                        |b| b.rect.y,
                    );
                self.typewriter_tween = Some((now, start));
            }
            self.typewriter_line = Some(line);
        } else {
            self.typewriter_line = None;
        }
        match &mut self.body {
            Body::Text { doc, .. } => {
                let bookmarks: std::collections::BTreeSet<_> = doc.bookmarks().collect();
                let (mut i, end) = (first, doc.line_count());
                let columns = if self.text_wrap {
                    ((w / 4.).ceil() as usize + 8) * ((h / 16.).ceil() as usize + 2)
                } else {
                    ((w / 5.).ceil() as usize + 16).min(4096)
                };
                scene
                    .list
                    .items
                    .push(fill(box_at(0., 0., 47., h), T::AppShell));
                while y < h && i < end {
                    let range = doc.line_range(i)?;
                    let offset = if self.text_wrap {
                        if first == i { self.wrap_start } else { 0 }
                    } else {
                        self.left
                    };
                    let mut a = (range.start + offset).min(range.end);
                    let mut b = (a + columns).min(range.end);
                    let mut units = doc.slice_utf16(a..b)?;
                    if a > range.start
                        && units.first().is_some_and(|v| (0xdc00..=0xdfff).contains(v))
                    {
                        a -= 1;
                        units = doc.slice_utf16(a..b)?;
                    }
                    if b < range.end && units.last().is_some_and(|v| (0xd800..=0xdbff).contains(v))
                    {
                        b += 1;
                        units = doc.slice_utf16(a..b)?;
                    }
                    let from = scene.boxes.len();
                    if let Some((line, alpha)) = flash
                        && line == i
                    {
                        scene
                            .list
                            .items
                            .push(pulse(box_at(48., y, w - 48., 21.), alpha));
                    }
                    let s = String::from_utf16_lossy(&units);
                    let dy = scene.raw(
                        &mut sh,
                        &s,
                        a,
                        Coordinates::Units,
                        i,
                        57.,
                        y,
                        w - 60.,
                        self.text_wrap,
                        &[],
                        &small,
                    )?;
                    if self.text_wrap {
                        let mut last = None;
                        for bx in &scene.boxes[from..] {
                            let baseline = (bx.rect.y / 3.).round() as i64;
                            if last != Some(baseline) {
                                self.visual_rows
                                    .push((i, bx.lo.saturating_sub(range.start)));
                                last = Some(baseline);
                            }
                        }
                    }
                    if self.show_endings
                        && b == range.end
                        && let Some(ending) = doc.line_ending(i)?
                    {
                        let (ex, ey) = scene
                            .boxes
                            .last()
                            .map_or((57., y), |bx| (bx.rect.x + bx.rect.width + 4., bx.rect.y));
                        scene.label(&mut sh, ending_name(ending), ex, ey, 10., T::SecondaryText)?;
                    }
                    if bookmarks.contains(&range.start) {
                        scene
                            .list
                            .items
                            .push(fill(box_at(3., y + 5., 3., 12.), T::Primary));
                    }
                    scene.label(
                        &mut sh,
                        &format!("{}", i + 1),
                        7.,
                        y + 2.,
                        11.,
                        T::SecondaryText,
                    )?;
                    scene.gutter.push((y..y + dy, i, false));
                    y += dy + 3.;
                    last_line = i;
                    i += 1;
                }
            }
            Body::Markdown { doc, .. } => {
                let x = markdown_inset(w - if self.wide { 180. } else { 0. });
                let content = (w - 2. * x).max(24.);
                let byte = doc
                    .line_range(first)
                    .map_or(doc.source().len(), |r| r.start);
                let mut i = doc.block_at(byte);
                while i < doc.blocks().len() && y < h {
                    let b = doc.blocks()[i].clone();
                    let fence = match &b.kind {
                        BlockKind::Fence { language, .. } => Some(language.clone()),
                        _ => None,
                    };
                    let figure = fence.as_deref().is_some_and(|lang| {
                        matches!(lang, "mermaid" | "flow" | "sequence" | "math")
                    });
                    let fold = doc.is_folded(i);
                    let fence_top = y;
                    let block_start = scene.list.items.len();
                    let fold_fraction = self.fold_tween.and_then(|(index, time, closing)| {
                        let t = now.saturating_duration_since(time).as_secs_f32()
                            / motion::DURATION.as_secs_f32();
                        (self.motion_enabled && index == i && t < 1.).then(|| {
                            let t = f64::from(motion::ease(t));
                            if closing { 1. - t } else { t }
                        })
                    });
                    if let Some((line, alpha)) = flash
                        && b.lines.contains(&line)
                    {
                        scene
                            .list
                            .items
                            .push(pulse(box_at(x - 5., y, content + 10., 26.), alpha));
                    }
                    let controls = fence.is_some() && !figure && doc.view.mode == Mode::Preview;
                    if doc.view.mode == Mode::Source
                        || (b.kind == BlockKind::Blank && !b.body.is_empty())
                        || (fence.is_some() && !figure && (!fold || fold_fraction.is_some()))
                        || (b.lines.len() > 100 && !figure)
                    {
                        let code = fence.is_some();
                        let code_color = if code { T::CodeSurface } else { T::Paper };
                        let marker = scene.list.items.len();
                        let begin = y;
                        let raw = doc.view.mode == Mode::Source;
                        let empty_code_line = code && !raw && b.body.is_empty();
                        let mut start = b.lines.start.max(first);
                        let mut end = b.lines.end;
                        if code && !raw {
                            start = start.max(doc.line_at(b.body.start));
                            end = match b
                                .body
                                .end
                                .checked_sub(1)
                                .filter(|last| *last >= b.body.start)
                            {
                                Some(last) => doc.line_at(last).saturating_add(1),
                                None if start == doc.line_at(b.body.start) => start + 1,
                                None => start,
                            };
                        }
                        let max_rows = ((h - y).max(0.) / 18.).ceil() as usize + 2;
                        let spans = if code {
                            doc.highlight_lines(i, start..end.min(start.saturating_add(max_rows)))?
                        } else {
                            vec![]
                        };
                        for line in start..end {
                            if y >= h {
                                break;
                            }
                            let Some(source_line) = doc.line_range(line) else {
                                break;
                            };
                            let mut r = if empty_code_line {
                                b.body.clone()
                            } else {
                                source_line.clone()
                            };
                            let horizontal_skip = if !doc.view.soft_wrap && self.left > 0 {
                                doc.source()[r.clone()]
                                    .char_indices()
                                    .nth(self.left)
                                    .map_or(r.len(), |z| z.0)
                            } else {
                                0
                            };
                            r.start += horizontal_skip;
                            // Bound the visible layout of a single unwrapped source line.
                            if !doc.view.soft_wrap {
                                let cap = doc.source()[r.clone()]
                                    .char_indices()
                                    .nth((content / 4.).ceil() as usize + 32)
                                    .map(|p| p.0);
                                if let Some(len) = cap {
                                    r.end = r.start + len;
                                }
                            }
                            let mut style = if raw && !code {
                                TextStyle::default()
                            } else {
                                small.clone()
                            };
                            if raw && let BlockKind::Heading(level) = b.kind {
                                style.size_pt = match level {
                                    1 => 22.,
                                    2 => 18.,
                                    3 => 15.,
                                    _ => 13.,
                                };
                                style.bold = true;
                            }
                            let mut styles = spans
                                .iter()
                                .filter_map(|v| {
                                    let a = v.range.start.max(r.start);
                                    let b = v.range.end.min(r.end);
                                    (a < b).then(|| {
                                        (
                                            a - r.start..b - r.start,
                                            TextStyle {
                                                paint: ink(v.color),
                                                bold: matches!(
                                                    v.color,
                                                    T::SyntaxKeyword
                                                        | T::SyntaxFunction
                                                        | T::SyntaxType
                                                        | T::SyntaxNumber
                                                ),
                                                italic: v.color == T::SyntaxComment,
                                                ..small.clone()
                                            },
                                        )
                                    })
                                })
                                .collect::<Vec<_>>();
                            if raw {
                                let source = &doc.source()[r.clone()];
                                let mut start = None;
                                let heading = matches!(b.kind, BlockKind::Heading(_));
                                let is_fence_line =
                                    code && (line == b.lines.start || r.start >= b.body.end);
                                for (offset, ch) in source
                                    .char_indices()
                                    .chain(std::iter::once((source.len(), '\0')))
                                {
                                    let marker = (!code
                                        && (matches!(ch, '*' | '_' | '`') || heading && ch == '#'))
                                        || (is_fence_line && matches!(ch, '`' | '~'));
                                    if marker {
                                        start.get_or_insert(offset);
                                    } else if let Some(a) = start.take() {
                                        styles.push((
                                            a..offset,
                                            TextStyle {
                                                paint: ink(T::SecondaryText),
                                                ..style.clone()
                                            },
                                        ));
                                    }
                                }
                            }
                            let ly = y;
                            let dy = scene.raw(
                                &mut sh,
                                &doc.source()[r.clone()],
                                r.start,
                                Coordinates::Bytes,
                                line,
                                x + if code { 36. } else { 0. },
                                y,
                                content - if code { 45. } else { 0. },
                                doc.view.soft_wrap,
                                &styles,
                                &style,
                            )?;

                            let number = if empty_code_line {
                                Some(1)
                            } else if raw && code {
                                Some(line + 1)
                            } else if code
                                && source_line.start >= b.body.start
                                && source_line.start < b.body.end
                            {
                                Some(line.saturating_sub(doc.line_at(b.body.start)) + 1)
                            } else {
                                None
                            };
                            if let Some(number) = number {
                                scene.label(
                                    &mut sh,
                                    &format!("{number}"),
                                    x + 5.,
                                    y + 2.,
                                    10.,
                                    T::SecondaryText,
                                )?;
                            }
                            y += dy + 1.;
                            scene.gutter.push((ly..y, line, false));
                            last_line = line;
                        }
                        if code {
                            scene.list.items.insert(
                                marker,
                                fill(
                                    box_at(
                                        x - 4.,
                                        begin - 3.,
                                        content + 8.,
                                        (y - begin + 8.).max(15.),
                                    ),
                                    code_color,
                                ),
                            );
                            scene.list.items.insert(
                                marker + 1,
                                fill(
                                    box_at(x - 4., begin - 3., 34., (y - begin + 8.).max(15.)),
                                    T::CodeGutter,
                                ),
                            );
                            y += if controls { 5. } else { 12. };
                        }
                    } else {
                        let quote = b.kind == BlockKind::Quote;
                        let inset = if quote { 16. } else { 0. };
                        let rendered = doc.layout_block(
                            i,
                            display_id(),
                            block(i),
                            &mut sh,
                            ((content - inset) * 0.75).max(12.),
                            false,
                        )?;
                        let hh = (rendered.list.page.height / 0.75)
                            .max(if b.kind == BlockKind::Blank { 19. } else { 3. });
                        let ty = y;
                        let t = Transform {
                            a: 4. / 3.,
                            d: 4. / 3.,
                            e: x + inset,
                            f: ty,
                            ..Transform::IDENTITY
                        };
                        if quote {
                            scene
                                .list
                                .items
                                .push(fill(box_at(x, ty, content, hh), T::AppShell));
                            scene
                                .list
                                .items
                                .push(fill(box_at(x, ty, 3., hh), T::Primary));
                        }
                        // Source anchors are absolute bytes. Restrict matching to this block.
                        let raw = &doc.source()[b.range.clone()];
                        let from = scene.boxes.len();
                        scene.collect(
                            &rendered.list.items,
                            &sh,
                            t,
                            raw,
                            b.range.start,
                            Coordinates::Bytes,
                        );
                        scene.decorations(from);
                        let items = rendered.list.items;
                        place_items(&mut scene.list.items, &items, x + inset, ty, 4. / 3.);
                        if scene.boxes.len() == from {
                            scene.boxes.push(HitBox {
                                lo: b.range.start,
                                hi: b.range.start,
                                rtl: false,
                                rect: box_at(x + inset, ty, content - inset, hh),
                            });
                        }
                        y += hh
                            + if matches!(b.kind, BlockKind::Heading(_)) {
                                7.
                            } else {
                                2.
                            };
                        if b.kind == BlockKind::List
                            && raw.trim_start().get(..6).is_some_and(|s| {
                                s.contains("[ ]") || s.to_ascii_lowercase().contains("[x]")
                            })
                        {
                            scene.gutter.push((ty..y, b.lines.start, true));
                        }
                        for (_, error) in rendered.diagnostics {
                            scene.label(&mut sh, &error, x, y, 11., T::Danger)?;
                            y += 18.;
                        }
                        last_line = b.lines.end.saturating_sub(1);
                    }
                    if let Some(fraction) = fold_fraction {
                        let kept = (y - fence_top) * fraction;
                        let clip = box_at(x - 5., fence_top - 3., content + 10., kept + 3.);
                        scene.list.items.splice(
                            block_start..block_start,
                            [
                                DrawItem {
                                    anchor: None,
                                    command: DrawCommand::Save,
                                },
                                DrawItem {
                                    anchor: None,
                                    command: DrawCommand::Clip(rect_path(clip)),
                                },
                            ],
                        );
                        scene.list.items.push(DrawItem {
                            anchor: None,
                            command: DrawCommand::Restore,
                        });
                        y = fence_top + kept;
                        scene.boxes.retain(|b| b.rect.y < y);
                    }
                    if controls {
                        let lang = fence.as_deref().filter(|s| !s.is_empty()).unwrap_or("text");
                        let label = markdown::languages::display_name(lang);
                        let footer = y;
                        scene.list.items.push(fill(
                            box_at(x - 4., footer - 3., content + 8., 27.),
                            T::CodeSurface,
                        ));
                        let mut right = x + content;
                        for (label, msg, chosen) in [
                            (
                                if fold { "展开" } else { "折叠" },
                                WritingMsg::ToggleFold,
                                false,
                            ),
                            ("软换行", WritingMsg::ToggleWrap, doc.view.soft_wrap),
                            (label.as_str(), WritingMsg::LanguagePicker, false),
                        ] {
                            let width = sh
                                .shape(
                                    label,
                                    &TextStyle {
                                        size_pt: 8.25,
                                        ..Default::default()
                                    },
                                    None,
                                )?
                                .lines
                                .first()
                                .map_or(0., |line| line.width);
                            let pad = if matches!(msg, WritingMsg::LanguagePicker) {
                                25.
                            } else {
                                14.
                            };
                            right -= width + pad;
                            scene.code_button(
                                &mut sh,
                                label,
                                right.max(x),
                                footer,
                                i,
                                msg,
                                chosen,
                            )?;
                            right -= 4.;
                        }
                        let top = fence_top - 3.;
                        let bottom = footer + 24.;
                        self.fence_regions
                            .push((box_at(x - 4., top, content + 8., bottom - top), i));
                        // The following code surface starts three pixels above its text origin.
                        y = bottom + 8. + 3.;
                        let copied = self.copied_fence.is_some_and(|(index, time)| {
                            index == i && time.elapsed().as_millis() < 1350
                        });
                        if (copied || self.hovered_fence == Some(i)) && footer - fence_top > 24. {
                            scene.code_button(
                                &mut sh,
                                if copied { "✓ 已复制" } else { "复制" },
                                x + content - if copied { 75. } else { 45. },
                                fence_top,
                                i,
                                WritingMsg::CopyCode,
                                false,
                            )?;
                        }
                    }
                    let target = if doc.focus_mask(i) {
                        1.0
                    } else if self.hover_block == Some(i) {
                        0.80
                    } else {
                        0.25
                    };
                    let mut tween = previous_focus
                        .remove(&i)
                        .unwrap_or_else(|| Tween::fixed(target, now));
                    if tween.target(target, now, self.motion_enabled) {
                        self.focus_transition = Some(now);
                    }
                    let opacity = tween.at(now);
                    self.focus_opacity.insert(i, tween);
                    if opacity < 1. {
                        // Composite the paper color over the entire block, including images and diagram paths.
                        let mut veil = fill(
                            box_at(x - 5., fence_top - 3., content + 10., y - fence_top + 3.),
                            T::Paper,
                        );
                        if let DrawCommand::Path(p) = &mut veil.command {
                            let mut paper = palette.color(T::Paper);
                            paper.a = ((1. - opacity) * 255.).round() as u8;
                            p.fill = Some(Paint::Authored(paper));
                        }
                        scene.list.items.push(veil);
                    }
                    self.block_regions.push((fence_top..y, i));
                    i += 1;
                }
            }
        }
        let head = if self.preedit.is_some() {
            self.selected().start
        } else {
            head
        };
        let nearest = scene
            .boxes
            .iter()
            .find(|b| b.lo == head)
            .or_else(|| scene.boxes.iter().rev().find(|b| b.hi == head));
        let draw_caret = nearest.is_some() || self.len() == 0;
        self.caret = if let Some(b) = nearest {
            box_at(
                if b.lo != b.hi && (head == b.hi) != b.rtl {
                    b.rect.x + b.rect.width
                } else {
                    b.rect.x
                },
                b.rect.y,
                1.5,
                b.rect.height,
            )
        } else {
            box_at(40., 22., 1.5, 19.)
        };
        if draw_caret && matches!(&self.body, Body::Markdown {doc,..} if doc.view.typewriter) {
            // Keep TSF candidate geometry, pointer targets and the painted line on the same baseline.
            let desired = (h - self.caret.height) / 2.;
            let target = self.typewriter_tween.map_or(desired, |(time, start)| {
                let t = now.saturating_duration_since(time).as_secs_f32()
                    / motion::DURATION.as_secs_f32();
                if self.motion_enabled {
                    start + (desired - start) * f64::from(motion::ease(t))
                } else {
                    desired
                }
            });
            let delta = target - self.caret.y;
            scene.list.items.splice(
                1..1,
                [
                    DrawItem {
                        anchor: None,
                        command: DrawCommand::Save,
                    },
                    DrawItem {
                        anchor: None,
                        command: DrawCommand::Transform(Transform {
                            f: delta,
                            ..Transform::IDENTITY
                        }),
                    },
                ],
            );
            scene.list.items.push(DrawItem {
                anchor: None,
                command: DrawCommand::Restore,
            });
            for b in &mut scene.boxes {
                b.rect.y += delta;
            }
            for (ys, _, _) in &mut scene.gutter {
                ys.start += delta;
                ys.end += delta;
            }
            for (rect, ..) in &mut scene.tools {
                rect.y += delta;
            }
            for (rect, _) in &mut self.fence_regions {
                rect.y += delta;
            }
            for (range, _) in &mut self.block_regions {
                range.start += delta;
                range.end += delta;
            }
            self.caret.y += delta;
        }
        self.draft_boxes.clear();
        if let Some((pre, cursor)) = &self.preedit
            && draw_caret
        {
            let c = self.caret;
            let original = self.selected();
            // Shape the transient string and the visible remainder of its line
            // together. The durable piece table/source and undo history stay untouched.
            let row = self.line(self.line_at(original.end))?;
            let last = scene
                .boxes
                .iter()
                .filter(|b| b.lo >= original.end && b.hi <= row.end)
                .map(|b| b.hi)
                .max()
                .unwrap_or(original.end);
            let mut shown = pre.clone();
            shown.push_str(&self.slice(original.end..last)?);
            let tail_columns = self.slice(original.end..last)?.encode_utf16().count();
            scene.boxes.retain(|b| {
                let covered = b.lo < original.end && b.hi > original.start
                    || b.lo >= original.end && b.hi <= last;
                if covered {
                    scene.list.items.push(fill(b.rect, T::Paper));
                }
                !covered
            });
            let from = scene.boxes.len();
            scene.selection = 0..0;
            scene.hits.clear();
            scene.raw(
                &mut sh,
                &shown,
                0,
                Coordinates::Units,
                0,
                c.x,
                c.y,
                (w - c.x - 8.).max(20.),
                true,
                &[],
                &TextStyle {
                    size_pt: (c.height / 1.36 * 0.75).clamp(8., 32.),
                    ..Default::default()
                },
            )?;
            self.draft_boxes = scene.boxes.split_off(from);
            let n = pre.encode_utf16().count();
            let cursor = pre
                .get(..cursor.map_or(pre.len(), |(_, b)| b.min(pre.len())))
                .unwrap_or(pre)
                .encode_utf16()
                .count();
            for b in &self.draft_boxes {
                if b.lo < n {
                    scene.list.items.push(fill(
                        box_at(b.rect.x, b.rect.y + b.rect.height, b.rect.width, 1.),
                        T::Focus,
                    ));
                }
                if b.lo == cursor {
                    self.caret = box_at(b.rect.x, b.rect.y, 1.5, b.rect.height);
                } else if b.hi == cursor && (cursor == n + tail_columns || cursor == n) {
                    self.caret = box_at(b.rect.x + b.rect.width, b.rect.y, 1.5, b.rect.height);
                }
            }
        }
        self.caret_visible = draw_caret;
        if draw_caret && !self.caret_blink {
            scene.list.items.push(fill(self.caret, T::Focus));
        }
        if self.is_markdown() {
            // Keep the paper and its surround fixed while the typewriter scrolls the text.
            let inset = markdown_inset(w - if self.wide { 180. } else { 0. });
            let margin = (inset - 28.).max(0.);
            if margin > 0. {
                scene.list.items.splice(
                    1..1,
                    [
                        fill(box_at(0., 0., margin, h), T::Canvas),
                        fill(box_at(margin, 0., 1., h), T::Border),
                        fill(box_at(w - margin - 1., 0., 1., h), T::Border),
                        fill(box_at(w - margin, 0., margin, h), T::Canvas),
                    ],
                );
            }
        }
        scene.add_frame_fonts(&sh);
        self.shaper = Some(sh);
        self.boxes = scene.boxes;
        self.gutter = scene.gutter;
        self.tools = scene.tools;
        self.visible_rows = last_line.saturating_sub(first) + 1;
        self.spare_rows = ((h - y).max(0.) / 22.).floor() as usize;
        Ok(Frame::new(
            Arc::new(scene.list),
            Arc::new(scene.assets),
            palette,
        )?)
    }
}
