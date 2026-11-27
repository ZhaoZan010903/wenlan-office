//! Diagram geometry for native consumers and standalone SVG/PNG exports.
//! All output backends replay the same, font-independent display list.
mod output;
mod text;

pub use output::{write_png, write_svg};
pub use text::{DefaultText, TextLayout, TextLine, TextService};

use crate::spatial::ObjectKey;
use crate::{LaneOrientation, Scene, invalid, router::RoutingIndex};
use kurbo::{BezPath, PathEl, Shape as Geometry};
use std::io;
use wenlan_model::{
    Validate,
    board::{Node, Shape},
    drawing::{
        ColorToken as T, DisplayList, DrawCommand, DrawItem, FillRule, Paint, PaintedPath, Path,
        PathElement, Point, Rect, Stroke, Transform,
    },
};

#[derive(Debug, Clone, Copy)]
pub enum Viewport {
    Content { margin: f64 },
    Fixed(Rect),
}
impl Default for Viewport {
    fn default() -> Self {
        Self::Content { margin: 24. }
    }
}

pub(crate) fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn theme(t: T) -> Paint {
    Paint::Theme(t)
}
fn xy(p: Point) -> (f64, f64) {
    (p.x, p.y)
}
fn kp(p: kurbo::Point) -> Point {
    point(p.x, p.y)
}
fn kr(r: Rect) -> kurbo::Rect {
    kurbo::Rect::new(r.x, r.y, r.x + r.width, r.y + r.height)
}
fn domain_rect(r: kurbo::Rect) -> Rect {
    Rect {
        x: r.x0,
        y: r.y0,
        width: r.width(),
        height: r.height(),
    }
}
fn geometry(p: &Path) -> BezPath {
    let mut out = BezPath::new();
    for part in &p.elements {
        match *part {
            PathElement::Move(v) => out.move_to(xy(v)),
            PathElement::Line(v) => out.line_to(xy(v)),
            PathElement::Quad { control, to } => out.quad_to(xy(control), xy(to)),
            PathElement::Cubic {
                control1,
                control2,
                to,
            } => out.curve_to(xy(control1), xy(control2), xy(to)),
            PathElement::Close => out.close_path(),
        }
    }
    out
}
fn path(g: impl IntoIterator<Item = PathEl>) -> Path {
    Path {
        elements: g
            .into_iter()
            .map(|el| match el {
                PathEl::MoveTo(p) => PathElement::Move(kp(p)),
                PathEl::LineTo(p) => PathElement::Line(kp(p)),
                PathEl::QuadTo(c, p) => PathElement::Quad {
                    control: kp(c),
                    to: kp(p),
                },
                PathEl::CurveTo(a, b, p) => PathElement::Cubic {
                    control1: kp(a),
                    control2: kp(b),
                    to: kp(p),
                },
                PathEl::ClosePath => PathElement::Close,
            })
            .collect(),
        rule: FillRule::NonZero,
    }
}
fn lines(points: &[Point], close: bool) -> Path {
    let mut elements: Vec<_> = points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            if i == 0 {
                PathElement::Move(p)
            } else {
                PathElement::Line(p)
            }
        })
        .collect();
    if close {
        elements.push(PathElement::Close);
    }
    Path {
        elements,
        rule: FillRule::NonZero,
    }
}
fn rect_path(r: Rect) -> Path {
    path(kr(r).path_elements(0.1))
}
fn rounded(r: Rect, radius: f64) -> Path {
    path(kr(r).to_rounded_rect(radius).path_elements(0.1))
}
fn ellipse(r: Rect) -> Path {
    path(kurbo::Ellipse::from_rect(kr(r)).path_elements(0.1))
}
fn inset(r: Rect, x: f64, y: f64) -> Rect {
    Rect {
        x: r.x + x,
        y: r.y + y,
        width: (r.width - 2. * x).max(0.),
        height: (r.height - 2. * y).max(0.),
    }
}

#[derive(Default)]
pub struct Painter {
    items: Vec<DrawItem>,
    bounds: Option<kurbo::Rect>,
    path_elements: usize,
    over_budget: bool,
}
impl Painter {
    pub fn new() -> Self {
        Self::default()
    }
    fn item(&mut self, command: DrawCommand) {
        self.items.push(DrawItem {
            command,
            anchor: None,
        });
    }
    fn include(&mut self, r: kurbo::Rect) {
        self.bounds = Some(self.bounds.map_or(r, |existing| existing.union(r)));
    }
    fn draw(
        &mut self,
        p: Path,
        fill: Option<Paint>,
        stroke: Option<Paint>,
        width: f64,
        measure: bool,
    ) {
        self.path_elements = self.path_elements.saturating_add(p.elements.len());
        if self.path_elements > 4_000_000 || self.items.len() >= 500_000 {
            self.over_budget = true;
            return;
        }
        if measure {
            let pad = if stroke.is_some() { width / 2. } else { 0. };
            self.include(geometry(&p).bounding_box().inflate(pad, pad));
        }
        self.item(DrawCommand::Path(PaintedPath {
            path: p,
            fill,
            stroke: stroke.map(|paint| Stroke { width, paint }),
        }));
    }
    pub fn rect(&mut self, rect: Rect, fill: Option<Paint>, stroke: Option<Paint>, width: f64) {
        self.draw(rect_path(rect), fill, stroke, width, true)
    }
    pub fn polygon(&mut self, points: &[Point], fill: Paint, stroke: Paint, width: f64) {
        if points.len() >= 3 {
            self.draw(lines(points, true), Some(fill), Some(stroke), width, true);
        }
    }
    pub fn polyline(&mut self, points: &[Point], stroke: Paint, width: f64) {
        if let [p] = points {
            let r = Rect {
                x: p.x - width / 2.,
                y: p.y - width / 2.,
                width,
                height: width,
            };
            self.draw(ellipse(r), Some(stroke), None, 0., true)
        } else if !points.is_empty() {
            self.draw(lines(points, false), None, Some(stroke), width, true);
        }
    }
    pub fn arrow(&mut self, points: &[Point], paint: Paint, width: f64) {
        self.polyline(points, paint, width);
        let Some(&tip) = points.last() else { return };
        let Some(&prev) = points
            .iter()
            .rev()
            .find(|&&p| (tip.x - p.x).hypot(tip.y - p.y) > 1e-6)
        else {
            return;
        };
        let dx = tip.x - prev.x;
        let dy = tip.y - prev.y;
        let d = dx.hypot(dy);
        let len = (4. * width + 2.).min(d);
        let (ux, uy) = (dx / d * len, dy / d * len);
        let left = point(tip.x - ux - uy * 0.45, tip.y - uy + ux * 0.45);
        let right = point(tip.x - ux + uy * 0.45, tip.y - uy - ux * 0.45);
        self.draw(
            lines(&[tip, left, right], true),
            Some(paint),
            None,
            0.,
            true,
        );
    }
    pub fn text_center(
        &mut self,
        rect: Rect,
        text: &str,
        size: f64,
        paint: Paint,
        service: &dyn TextService,
    ) -> io::Result<()> {
        rect.validate().map_err(invalid)?;
        if text.is_empty() || rect.width == 0. || rect.height == 0. {
            return Ok(());
        }
        if self.over_budget {
            return Err(invalid("canvas geometry budget exceeded"));
        }
        let layout = text::fit(service, text, size, rect)?;
        let y = rect.y + (rect.height - layout.height) / 2.;
        self.include(kr(rect));
        self.item(DrawCommand::Save);
        self.item(DrawCommand::Clip(rect_path(rect)));
        for (i, l) in layout.lines.into_iter().enumerate() {
            if l.outline.elements.is_empty() {
                continue;
            }
            self.item(DrawCommand::Save);
            self.item(DrawCommand::Transform(Transform {
                e: rect.x + (rect.width - l.width) / 2.,
                f: y + i as f64 * layout.line_height,
                ..Transform::IDENTITY
            }));
            self.draw(l.outline, Some(paint), None, 0., false);
            self.item(DrawCommand::Restore);
        }
        self.item(DrawCommand::Restore);
        Ok(())
    }
    pub fn finish(mut self, viewport: Viewport, background: Paint) -> io::Result<DisplayList> {
        if self.over_budget {
            return Err(invalid("canvas display-list budget exceeded"));
        }
        let page = match viewport {
            Viewport::Fixed(r) => r,
            Viewport::Content { margin } => {
                if !margin.is_finite() || margin < 0. {
                    return Err(invalid("invalid content margin"));
                }
                domain_rect(
                    self.bounds
                        .unwrap_or(kurbo::Rect::new(0., 0., 1., 1.))
                        .inflate(margin, margin)
                        .expand(),
                )
            }
        };
        let paper = DrawItem {
            anchor: None,
            command: DrawCommand::Path(PaintedPath {
                path: rect_path(page),
                fill: Some(background),
                stroke: None,
            }),
        };
        self.items.insert(0, paper);
        let list = DisplayList {
            page,
            items: self.items,
        };
        list.validate().map_err(invalid)?;
        Ok(list)
    }
}

fn label_box(node: &Node, orientation: LaneOrientation) -> Rect {
    let r = node.bounds;
    match node.shape {
        Shape::Decision | Shape::BpmnGateway => inset(r, r.width * 0.225, r.height * 0.225),
        Shape::BpmnEvent | Shape::BpmnIntermediateEvent | Shape::BpmnEndEvent => {
            inset(r, r.width * 0.18, r.height * 0.18)
        }
        Shape::Lane => match orientation {
            LaneOrientation::Horizontal => Rect {
                height: r.height.min(28.),
                ..r
            },
            LaneOrientation::Vertical => Rect {
                width: r.width.min(76.),
                ..r
            },
        },
        _ => inset(r, r.width * 0.07, r.height * 0.05),
    }
}
/// Visible label lines: useful to editing and accessibility clients.
pub fn shape_lines(
    node: &Node,
    orientation: LaneOrientation,
    text: &dyn TextService,
) -> io::Result<Vec<String>> {
    let rect = label_box(node, orientation);
    if rect.width <= 0. || rect.height <= 0. {
        return Ok(vec![]);
    }
    Ok(text::fit(text, &node.label, 14., rect)?
        .lines
        .into_iter()
        .map(|l| l.text)
        .collect())
}

/// Primary authored outline shared with exact picking and box selection.
pub(crate) fn silhouette(shape: Shape, r: Rect) -> BezPath {
    let (x, y, w, h) = (r.x, r.y, r.width, r.height);
    let (cx, cy, right, bottom) = (x + w / 2., y + h / 2., x + w, y + h);
    match shape {
        Shape::Process | Shape::BpmnTask | Shape::Terminator => {
            let radius = match shape {
                Shape::Process => 3.,
                Shape::BpmnTask => 10.,
                _ => w.min(h) / 2.,
            };
            kr(r).to_rounded_rect(radius).to_path(0.1)
        }
        Shape::Decision | Shape::BpmnGateway => geometry(&lines(
            &[
                point(cx, y),
                point(right, cy),
                point(cx, bottom),
                point(x, cy),
            ],
            true,
        )),
        Shape::Note | Shape::BpmnDataObject => {
            let fold = (w.min(h) * 0.18).min(16.);
            geometry(&lines(
                &[
                    point(x, y),
                    point(right - fold, y),
                    point(right, y + fold),
                    point(right, bottom),
                    point(x, bottom),
                ],
                true,
            ))
        }
        Shape::BpmnEvent | Shape::BpmnIntermediateEvent | Shape::BpmnEndEvent => {
            kurbo::Ellipse::from_rect(kr(r)).to_path(0.1)
        }
        Shape::Database => {
            let cap = h.min(w) * 0.14;
            let mut g = BezPath::new();
            g.move_to((x, y + cap));
            g.curve_to((x, y - cap / 3.), (right, y - cap / 3.), (right, y + cap));
            g.line_to((right, bottom - cap));
            g.curve_to(
                (right, bottom + cap / 3.),
                (x, bottom + cap / 3.),
                (x, bottom - cap),
            );
            g.close_path();
            g
        }
        Shape::Lane | Shape::Text => kr(r).to_path(0.1),
    }
}

fn node_geometry(p: &mut Painter, node: &Node, lane: LaneOrientation) {
    let r = node.bounds;
    let (x, y, w, h) = (r.x, r.y, r.width, r.height);
    let right = x + w;
    let fill = node.fill.unwrap_or_else(|| {
        theme(match node.shape {
            Shape::Note => T::Selected,
            Shape::Lane => T::AppShell,
            _ => T::Card,
        })
    });
    let edge = theme(T::Whiteboard);
    if node.shape == Shape::Text {
        if node.fill.is_some() {
            p.rect(r, Some(fill), None, 0.);
        } else {
            p.include(kr(r));
        }
        return;
    }
    let (stroke, width) = match node.shape {
        Shape::BpmnEndEvent => (edge, 3.6),
        Shape::Lane => (theme(T::StrongBorder), 1.4),
        _ => (edge, 1.6),
    };
    p.draw(
        path(silhouette(node.shape, r)),
        Some(fill),
        Some(stroke),
        width,
        true,
    );
    match node.shape {
        Shape::Note | Shape::BpmnDataObject => {
            let fold = (w.min(h) * 0.18).min(16.);
            p.polyline(
                &[
                    point(right - fold, y),
                    point(right - fold, y + fold),
                    point(right, y + fold),
                ],
                edge,
                1.2,
            );
        }
        Shape::BpmnIntermediateEvent => {
            let pad = (w.min(h) * 0.15).min(4.);
            p.draw(ellipse(inset(r, pad, pad)), None, Some(edge), 1.1, true);
        }
        Shape::Database => {
            let cap = h.min(w) * 0.14;
            let mut lid = BezPath::new();
            lid.move_to((x, y + cap));
            lid.curve_to((x, y + cap * 2.3), (right, y + cap * 2.3), (right, y + cap));
            p.draw(path(lid), None, Some(edge), 1.2, true);
        }
        Shape::Lane => p.rect(
            label_box(node, lane),
            Some(theme(T::Selected)),
            Some(theme(T::StrongBorder)),
            1.,
        ),
        _ => {}
    }
}

/// Paint one editable graph node, including its label and swimlane header.
pub fn draw_node(
    p: &mut Painter,
    scene: &Scene,
    node: &Node,
    text: &dyn TextService,
) -> io::Result<()> {
    let lane = scene
        .lane_orientation
        .get(&node.id)
        .copied()
        .unwrap_or_default();
    node_geometry(p, node, lane);
    p.text_center(
        label_box(node, lane),
        &node.label,
        14.,
        theme(T::Text),
        text,
    )
}

/// Project the scene using exactly the paths and label fractions used by hit testing.
pub fn project(
    scene: &Scene,
    routes: &RoutingIndex,
    text: &dyn TextService,
    viewport: Viewport,
) -> io::Result<DisplayList> {
    scene.validate().map_err(invalid)?;
    // The index stores authored geometry. Include the maximum overhang of an
    // edge caption, arrowhead and stroke before eliminating offscreen objects.
    let visible = if let Viewport::Fixed(r) = viewport {
        r.validate().map_err(invalid)?;
        let query = domain_rect(kr(r).inflate(140., 34.));
        Some(
            routes
                .spatial()
                .viewport(query)
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>(),
        )
    } else {
        None
    };
    let show = |key| visible.as_ref().is_none_or(|set| set.contains(&key));
    let mut p = Painter::new();
    for node in scene
        .board
        .nodes
        .iter()
        .filter(|n| n.shape == Shape::Lane && show(ObjectKey::Node(n.id)))
    {
        draw_node(&mut p, scene, node, text)?;
    }
    for edge in &scene.board.edges {
        if !show(ObjectKey::Edge(edge.id)) {
            continue;
        }
        let route = routes
            .route(edge.id)
            .ok_or_else(|| invalid("missing canvas route"))?;
        p.arrow(&route.points, theme(T::ImportantText), 1.8);
    }
    for node in scene
        .board
        .nodes
        .iter()
        .filter(|n| n.shape != Shape::Lane && show(ObjectKey::Node(n.id)))
    {
        draw_node(&mut p, scene, node, text)?;
    }
    for edge in scene
        .board
        .edges
        .iter()
        .filter(|e| !e.label.is_empty() && show(ObjectKey::Edge(e.id)))
    {
        let route = routes
            .route(edge.id)
            .ok_or_else(|| invalid("missing canvas label route"))?;
        let at = route.label_at(scene.label_positions.get(&edge.id).copied().unwrap_or(0.5));
        let layout = text.layout(&edge.label, 12., Some(270.))?;
        let w = layout.width.clamp(1., 270.) + 8.;
        let h = layout.height.clamp(15., 60.) + 4.;
        let r = Rect {
            x: at.x - w / 2.,
            y: at.y - h / 2.,
            width: w,
            height: h,
        };
        p.draw(rounded(r, 3.), Some(theme(T::Paper)), None, 0., true);
        p.text_center(
            inset(r, 3., 1.),
            &edge.label,
            12.,
            theme(T::ImportantText),
            text,
        )?;
    }
    for stroke in scene
        .board
        .strokes
        .iter()
        .filter(|s| show(ObjectKey::Stroke(s.id)))
    {
        p.polyline(&stroke.points, stroke.ink, stroke.width);
    }
    p.finish(viewport, theme(T::Paper))
}

impl crate::tools::Canvas {
    /// Center all routed and painted content, including arrowheads, off-node
    /// captions and ink. Uses the same text service and default export margin.
    pub fn fit_view(
        &self,
        width: f64,
        height: f64,
        text: &dyn TextService,
    ) -> io::Result<crate::View> {
        if width <= 0. || height <= 0. || !crate::point_ok(point(width, height)) {
            return Err(invalid("invalid fit viewport"));
        }
        let page = project(self.scene(), self.routes(), text, Viewport::default())?.page;
        let mut zoom = (width / page.width).min(height / page.height).min(1.2);
        let (cx, cy) = (page.x + page.width / 2., page.y + page.height / 2.);
        loop {
            let (x, y) = (width / 2. - cx * zoom, height / 2. - cy * zoom);
            if zoom <= 0. {
                return Err(invalid("viewport below representable scale"));
            }
            if crate::point_ok(point(x, y)) {
                return Ok(crate::View { x, y, zoom });
            }
            // Scenes near the coordinate limit must still produce a storable view.
            zoom *= 0.5;
        }
    }
}
