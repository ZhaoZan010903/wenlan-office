use super::*;
use crate::{
    Ids, LaneOrientation, Scene, invalid,
    render::{self, Painter, TextService, Viewport},
    router::{RouteOptions, RoutingIndex},
    shapes,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    io,
};
use wenlan_model::{
    board::{Node, Shape},
    drawing::{ColorToken, DisplayList, Paint, Point, Rect},
    id::NodeId,
};
mod timeline;

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}
fn ink() -> Paint {
    Paint::Theme(ColorToken::ImportantText)
}
fn paper() -> Paint {
    Paint::Theme(ColorToken::Paper)
}
fn shape(k: FlowShape) -> Shape {
    match k {
        FlowShape::Rectangle => Shape::Process,
        FlowShape::Round | FlowShape::Stadium => Shape::Terminator,
        FlowShape::Decision => Shape::Decision,
        FlowShape::Database => Shape::Database,
        FlowShape::Note => Shape::Note,
        FlowShape::Text => Shape::Text,
        FlowShape::Subroutine => Shape::BpmnTask,
        FlowShape::Circle => Shape::BpmnEvent,
        FlowShape::DoubleCircle => Shape::BpmnIntermediateEvent,
        FlowShape::EndEvent => Shape::BpmnEndEvent,
        FlowShape::Gateway => Shape::BpmnGateway,
        FlowShape::DataObject => Shape::BpmnDataObject,
        FlowShape::SlantLeft
        | FlowShape::SlantRight
        | FlowShape::Trapezoid
        | FlowShape::InvertedTrapezoid
        | FlowShape::Flag => Shape::Process,
    }
}
fn encode_label(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\n' | '\r' => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            '"' | '[' | ']' | '{' | '}' | '(' | ')' | '<' | '>' | '|' | '#' | '&' | ';' | '\\'
            | '`' | '%' | '@' => {
                let _ = write!(out, "#{};", c as u32);
            }
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
fn notation(n: &Node) -> String {
    let label = format!("\"{}\"", encode_label(&n.label));
    match n.shape {
        Shape::Process => format!("[{label}]"),
        Shape::Decision => format!("{{{label}}}"),
        Shape::Terminator => format!("([{label}])"),
        Shape::Database => format!("[({label})]"),
        Shape::BpmnTask => format!("[[{label}]]"),
        Shape::BpmnEvent => format!("(({label}))"),
        Shape::BpmnIntermediateEvent => format!("((({label})))"),
        Shape::BpmnGateway => format!("{{{{{label}}}}}"),
        Shape::Note | Shape::Text | Shape::BpmnEndEvent | Shape::BpmnDataObject => {
            let name = match n.shape {
                Shape::Note => "card",
                Shape::Text => "text",
                Shape::BpmnEndEvent => "fr-circ",
                _ => "doc",
            };
            format!("@{{shape: {name}, label: {label}}}")
        }
        Shape::Lane => format!("[{label}]"),
    }
}

/// Emit vanilla Mermaid with generated identifiers, including nested lane membership.
/// Freehand ink and canvas grouping/locks are exchanged by the versioned JSON format.
pub fn to_mermaid(scene: &Scene) -> io::Result<String> {
    scene.validate()?;
    if scene.board.nodes.len() + scene.board.edges.len() > MAX_ITEMS {
        return Err(invalid("Mermaid object limit"));
    }
    let names: BTreeMap<_, _> = scene
        .board
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, format!("n{}", i + 1)))
        .collect();
    let mut children = BTreeMap::<Option<NodeId>, Vec<&Node>>::new();
    for n in &scene.board.nodes {
        children.entry(n.lane).or_default().push(n);
    }
    let mut code = String::from("flowchart LR\n");
    fn scope(
        parent: Option<NodeId>,
        depth: usize,
        map: &BTreeMap<Option<NodeId>, Vec<&Node>>,
        names: &BTreeMap<NodeId, String>,
        scene: &Scene,
        code: &mut String,
    ) -> io::Result<()> {
        if depth > MAX_DEPTH {
            return Err(invalid("Mermaid subgraph nesting limit"));
        }
        let indent = "  ".repeat(depth);
        for &n in map.get(&parent).into_iter().flatten() {
            let name = &names[&n.id];
            if n.shape == Shape::Lane {
                writeln!(code, "{indent}subgraph {name}{}", notation(n)).expect("String writer");
                let direction =
                    if scene.lane_orientation.get(&n.id) == Some(&LaneOrientation::Vertical) {
                        "TB"
                    } else {
                        "LR"
                    };
                writeln!(code, "{indent}  direction {direction}").expect("String writer");
                scope(Some(n.id), depth + 1, map, names, scene, code)?;
                writeln!(code, "{indent}end").expect("String writer");
            } else {
                writeln!(code, "{indent}{name}{}", notation(n)).expect("String writer");
            }
            if code.len() > MAX_BYTES {
                return Err(invalid("Mermaid source exceeds 1 MiB"));
            }
        }
        Ok(())
    }
    scope(None, 1, &children, &names, scene, &mut code)?;
    for edge in &scene.board.edges {
        let label = if edge.label.is_empty() {
            String::new()
        } else {
            format!("|\"{}\"|", encode_label(&edge.label))
        };
        writeln!(
            code,
            "  {} -->{} {}",
            names[&edge.from.node], label, names[&edge.to.node]
        )
        .expect("String writer");
        if code.len() > MAX_BYTES {
            return Err(invalid("Mermaid source exceeds 1 MiB"));
        }
    }
    Ok(code)
}

// Rank direct members of each container. Cross-lane links rank the two branches
// at their lowest common ancestor. A deterministic cycle break handles feedback.
struct Arrangement<'a> {
    flow: &'a Flowchart,
    text: &'a dyn TextService,
    children: BTreeMap<Option<String>, Vec<String>>,
    links: BTreeMap<Option<String>, Vec<(String, String)>>,
    bounds: BTreeMap<String, Rect>,
}
impl Flowchart {
    /// Editable approximation using native board shapes. Keep the parsed diagram for
    /// dotted/bidirectional links and specialized contours when displaying a fence.
    pub fn layout(&self, ids: &mut Ids, text: &dyn TextService) -> io::Result<Scene> {
        self.layout_with_keys(ids, text).map(|(scene, _)| scene)
    }
    fn layout_with_keys(
        &self,
        ids: &mut Ids,
        text: &dyn TextService,
    ) -> io::Result<(Scene, BTreeMap<String, NodeId>)> {
        if self.nodes.len() + self.lanes.len() + self.edges.len() > MAX_ITEMS {
            return Err(invalid("flowchart limit"));
        }
        let mut ancestors = BTreeMap::new();
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for (key, lane) in self
            .nodes
            .iter()
            .map(|(k, v)| (k, &v.lane))
            .chain(self.lanes.iter().map(|(k, v)| (k, &v.parent)))
        {
            if ancestors.contains_key(key) {
                return Err(invalid("duplicate flow identifier"));
            }
            children.entry(lane.clone()).or_default().push(key.clone());
            let mut path = vec![key.clone()];
            let mut parent = lane.as_ref();
            while let Some(id) = parent {
                if path.len() > MAX_DEPTH || path.contains(id) {
                    return Err(invalid("cyclic or deep subgraph"));
                }
                path.push(id.clone());
                parent = self
                    .lanes
                    .get(id)
                    .ok_or_else(|| invalid("unknown subgraph parent"))?
                    .parent
                    .as_ref();
            }
            path.reverse();
            ancestors.insert(key.clone(), path);
        }
        let mut layout = Arrangement {
            flow: self,
            text,
            children,
            links: BTreeMap::new(),
            bounds: BTreeMap::new(),
        };
        for e in &self.edges {
            let a = ancestors
                .get(&e.from)
                .ok_or_else(|| invalid("unknown edge source"))?;
            let b = ancestors
                .get(&e.to)
                .ok_or_else(|| invalid("unknown edge target"))?;
            let common = a.iter().zip(b).take_while(|(a, b)| a == b).count();
            if let (Some(a1), Some(b1)) = (a.get(common), b.get(common)) {
                layout
                    .links
                    .entry(common.checked_sub(1).map(|p| a[p].clone()))
                    .or_default()
                    .push((a1.clone(), b1.clone()));
            }
        }
        layout.arrange(None, self.direction)?;
        let mut order: Vec<_> = ancestors.keys().collect();
        order.sort_by_key(|k| ancestors[*k].len());
        let mut loc = BTreeMap::new();
        let mut scene = Scene::default();
        for k in order {
            let (shape, label, parent) = if let Some(l) = self.lanes.get(k) {
                (Shape::Lane, &l.label, &l.parent)
            } else {
                let n = &self.nodes[k];
                (shape(n.shape), &n.label, &n.lane)
            };
            let mut bounds = layout.bounds[k];
            if let Some(parent) = parent {
                let pos = layout.bounds[parent];
                bounds.x += pos.x;
                bounds.y += pos.y;
            }
            layout.bounds.insert(k.clone(), bounds);
            let mut n = shapes::node(ids, shape, label, bounds)?;
            n.lane = parent.as_ref().map(|s| loc[s]);
            if let Some(l) = self.lanes.get(k) {
                let orientation = if l.direction.unwrap_or(self.direction).horizontal() {
                    LaneOrientation::Horizontal
                } else {
                    LaneOrientation::Vertical
                };
                scene.lane_orientation.insert(n.id, orientation);
            }
            loc.insert(k.clone(), n.id);
            scene.board.nodes.push(n);
        }
        for e in &self.edges {
            scene
                .board
                .edges
                .push(shapes::edge(ids, loc[&e.from], loc[&e.to], &e.label)?);
        }
        scene.validate()?;
        Ok((scene, loc))
    }
}
impl Arrangement<'_> {
    fn arrange(&mut self, scope: Option<String>, direction: Direction) -> io::Result<Rect> {
        let keys = self.children.get(&scope).cloned().unwrap_or_default();
        let mut sizes = BTreeMap::new();
        for key in &keys {
            let size = if let Some(l) = self.flow.lanes.get(key) {
                let children = self.arrange(Some(key.clone()), l.direction.unwrap_or(direction))?;
                let title = self.text.layout(&l.label, 14., Some(340.))?;
                r(
                    0.,
                    0.,
                    children.width.max(title.width + 70.).max(100.),
                    children.height.max(80.),
                )
            } else {
                let n = &self.flow.nodes[key];
                let label = self.text.layout(&n.label, 14., Some(260.))?;
                let w = (label.width + 42.).max(80.);
                let h = (label.height + 30.).max(50.);
                match n.shape {
                    FlowShape::Circle | FlowShape::DoubleCircle | FlowShape::EndEvent => {
                        r(0., 0., w.max(h), w.max(h))
                    }
                    FlowShape::Decision | FlowShape::Gateway => r(0., 0., w * 1.45, h * 1.3),
                    _ => r(0., 0., w, h),
                }
            };
            sizes.insert(key.clone(), size);
        }
        let mut pending: BTreeSet<_> = keys.iter().cloned().collect();
        let mut incoming = BTreeMap::<String, usize>::new();
        let mut outgoing = BTreeMap::<String, Vec<String>>::new();
        let mut ranks = BTreeMap::<String, usize>::new();
        for (a, b) in self.links.get(&scope).into_iter().flatten() {
            *incoming.entry(b.clone()).or_default() += 1;
            outgoing.entry(a.clone()).or_default().push(b.clone());
        }
        let mut ready: BTreeSet<_> = pending
            .iter()
            .filter(|k| !incoming.contains_key(*k))
            .cloned()
            .collect();
        while let Some(k) = ready.pop_first().or_else(|| pending.first().cloned()) {
            pending.remove(&k);
            let rank = ranks.get(&k).copied().unwrap_or(0);
            for next in outgoing
                .get(&k)
                .into_iter()
                .flatten()
                .filter(|n| pending.contains(*n))
            {
                ranks
                    .entry(next.clone())
                    .and_modify(|v| *v = (*v).max(rank + 1))
                    .or_insert(rank + 1);
                if let Some(count) = incoming.get_mut(next) {
                    *count -= 1;
                    if *count == 0 {
                        ready.insert(next.clone());
                    }
                }
            }
        }
        let mut levels = BTreeMap::<usize, Vec<String>>::new();
        for key in keys {
            levels
                .entry(ranks.get(&key).copied().unwrap_or(0))
                .or_default()
                .push(key);
        }
        let mut main = 0f64;
        let mut cross = 0f64;
        let mut items: Vec<_> = levels.into_values().collect();
        if direction.reversed() {
            items.reverse();
        }
        for level in items {
            let mut width = 0f64;
            let mut offset = 0f64;
            for k in level {
                let mut b = sizes[&k];
                let (x, y, primary, secondary) = if direction.horizontal() {
                    (main, offset, b.width, b.height)
                } else {
                    (offset, main, b.height, b.width)
                };
                b.x = x + 40.;
                b.y = y + 42.;
                width = width.max(primary);
                offset += secondary + 36.;
                self.bounds.insert(k, b);
            }
            cross = cross.max((offset - 36.).max(0.));
            main += width + 72.;
        }
        let span = (main - 72.).max(0.);
        let (w, h) = if direction.horizontal() {
            (span, cross)
        } else {
            (cross, span)
        };
        Ok(r(0., 0., w + 80., h + 82.))
    }
}

fn line(painter: &mut Painter, points: &[Point], width: f64, dashed: bool) {
    if !dashed {
        painter.polyline(points, ink(), width);
        return;
    }
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len <= 0. {
            continue;
        }
        // Long virtual lines retain a bounded number of vector dash segments.
        let step = (len / 256.).max(9.);
        let mut at = 0.;
        while at < len {
            let t = at / len;
            let z = ((at + step * 0.55) / len).min(1.);
            painter.polyline(
                &[
                    p(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y)),
                    p(a.x + z * (b.x - a.x), a.y + z * (b.y - a.y)),
                ],
                ink(),
                width,
            );
            at += step;
        }
    }
}
fn head(painter: &mut Painter, prev: Point, tip: Point, kind: ArrowHead, width: f64) {
    let dx = tip.x - prev.x;
    let dy = tip.y - prev.y;
    let len = dx.hypot(dy);
    if len == 0. || kind == ArrowHead::None {
        return;
    }
    let (x, y) = (dx / len, dy / len);
    let a = p(tip.x - 8. * x - 4. * y, tip.y - 8. * y + 4. * x);
    let b = p(tip.x - 8. * x + 4. * y, tip.y - 8. * y - 4. * x);
    match kind {
        ArrowHead::Filled => painter.arrow(&[p(tip.x - x * 9., tip.y - y * 9.), tip], ink(), width),
        ArrowHead::Open => painter.polyline(&[a, tip, b], ink(), width),
        ArrowHead::Cross => {
            painter.polyline(
                &[p(tip.x - 4., tip.y - 4.), p(tip.x + 4., tip.y + 4.)],
                ink(),
                width,
            );
            painter.polyline(
                &[p(tip.x + 4., tip.y - 4.), p(tip.x - 4., tip.y + 4.)],
                ink(),
                width,
            );
        }
        ArrowHead::None => {}
    }
}
fn contour(shape: FlowShape, b: Rect) -> Option<Vec<Point>> {
    let l = b.x;
    let r = b.x + b.width;
    let t = b.y;
    let z = b.y + b.height;
    let s = (b.width * 0.15).min(b.height * 0.35);
    let points = match shape {
        FlowShape::SlantRight => vec![p(l + s, t), p(r, t), p(r - s, z), p(l, z)],
        FlowShape::SlantLeft => vec![p(l, t), p(r - s, t), p(r, z), p(l + s, z)],
        FlowShape::Trapezoid => vec![p(l + s, t), p(r - s, t), p(r, z), p(l, z)],
        FlowShape::InvertedTrapezoid => vec![p(l, t), p(r, t), p(r - s, z), p(l + s, z)],
        FlowShape::Flag => vec![p(l, t), p(r, t), p(r, z), p(l, z), p(l + s, (t + z) / 2.)],
        _ => return None,
    };
    Some(points)
}
// Intersect the ray through the router's rectangular port with the actual fence contour.
fn boundary(kind: FlowShape, b: Rect, port: Point) -> Point {
    let Some(polygon) = contour(kind, b) else {
        return port;
    };
    let c = p(b.x + b.width / 2., b.y + b.height / 2.);
    let (dx, dy) = (port.x - c.x, port.y - c.y);
    for (&a, &z) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
        let (sx, sy) = (z.x - a.x, z.y - a.y);
        let det = dx * sy - dy * sx;
        if det.abs() < 1e-10 {
            continue;
        }
        let (ax, ay) = (a.x - c.x, a.y - c.y);
        let t = (ax * sy - ay * sx) / det;
        let u = (ax * dy - ay * dx) / det;
        if t > 0. && t <= 1.0000001 && (-1e-8..=1.0000001).contains(&u) {
            return p(c.x + t * dx, c.y + t * dy);
        }
    }
    port
}
impl Diagram {
    /// Project the parsed fence to the same portable drawing commands used by canvas export.
    pub fn display_list(&self, text: &dyn TextService) -> io::Result<DisplayList> {
        match self {
            Self::Sequence(s) => s.display_list(text),
            Self::Flowchart(g) => {
                let (scene, keys) = g.layout_with_keys(&mut Ids::new(1)?, text)?;
                let kinds: BTreeMap<_, _> =
                    g.nodes.iter().map(|(k, n)| (keys[k], n.shape)).collect();
                let geometry: BTreeMap<_, _> =
                    scene.board.nodes.iter().map(|n| (n.id, n.bounds)).collect();
                let routes = RoutingIndex::build(&scene.board, RouteOptions::default())?;
                let mut paint = Painter::new();
                for n in scene.board.nodes.iter().filter(|n| n.shape == Shape::Lane) {
                    render::draw_node(&mut paint, &scene, n, text)?;
                }
                for (model, edge) in scene.board.edges.iter().zip(&g.edges) {
                    let route = routes
                        .route(model.id)
                        .ok_or_else(|| invalid("missing flow path"))?;
                    let mut points = route.points.clone();
                    if let Some(first) = points.first_mut() {
                        if let Some(k) = kinds.get(&model.from.node) {
                            *first = boundary(*k, geometry[&model.from.node], *first);
                        }
                    }
                    if let Some(last) = points.last_mut() {
                        if let Some(k) = kinds.get(&model.to.node) {
                            *last = boundary(*k, geometry[&model.to.node], *last);
                        }
                    }
                    let pts = &points;
                    let w = if edge.style == LinkStyle::Thick {
                        3.5
                    } else {
                        1.6
                    };
                    line(&mut paint, pts, w, edge.style == LinkStyle::Dotted);
                    if pts.len() >= 2 {
                        if edge.arrow_start {
                            head(&mut paint, pts[1], pts[0], ArrowHead::Filled, w);
                        }
                        if edge.arrow_end {
                            head(
                                &mut paint,
                                pts[pts.len() - 2],
                                pts[pts.len() - 1],
                                ArrowHead::Filled,
                                w,
                            );
                        }
                    }
                    if !edge.label.is_empty() {
                        let c = route.label_at(0.5);
                        let l = text.layout(&edge.label, 13., Some(200.))?;
                        let b = r(
                            c.x - l.width / 2. - 3.,
                            c.y - l.height / 2. - 2.,
                            l.width + 6.,
                            l.height + 4.,
                        );
                        paint.rect(b, Some(paper()), None, 0.);
                        paint.text_center(b, &edge.label, 13., ink(), text)?;
                    }
                }

                for n in scene.board.nodes.iter().filter(|n| n.shape != Shape::Lane) {
                    let b = n.bounds;
                    if let Some(points) = contour(kinds[&n.id], b) {
                        paint.polygon(&points, paper(), ink(), 1.6);
                        paint.text_center(
                            r(b.x + 12., b.y, b.width - 24., b.height),
                            &n.label,
                            14.,
                            ink(),
                            text,
                        )?;
                    } else {
                        render::draw_node(&mut paint, &scene, n, text)?;
                    }
                }
                paint.finish(Viewport::Content { margin: 12. }, paper())
            }
        }
    }
}
