//! Derived, revision-local orthogonal edge paths. Only authored waypoints
//! belong to the board. No generated bend is written into undo history.
mod search;
use crate::spatial::{self, ObjectKey, Primitive, SpatialIndex};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use wenlan_model::{
    Validate,
    board::{Board, Edge, Endpoint, Node, Shape},
    drawing::{Point, Rect},
    id::{EdgeId, NodeId, StrokeId},
};

#[derive(Clone, Copy, Debug)]
pub struct RouteOptions {
    pub clearance: f64,
    pub bend_cost: f64,
    pub crossing_cost: f64,
}
impl Default for RouteOptions {
    fn default() -> Self {
        Self {
            clearance: 10.,
            bend_cost: 18.,
            crossing_cost: 56.,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteMode {
    Preview,
    Final,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteStatus {
    Clear,
    /// No free route was found under this mode's search budget. The
    /// orthogonal fallback remains editable and keeps all authored waypoints.
    NeedsAdjustment,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub points: Vec<Point>,
    pub status: RouteStatus,
}
impl Route {
    /// Fractional arc length keeps labels attached when segments appear or disappear.
    pub fn label_at(&self, fraction: f64) -> Point {
        let length = self
            .points
            .windows(2)
            .map(|p| distance(p[0], p[1]))
            .sum::<f64>();
        let fraction = if fraction.is_finite() {
            fraction.clamp(0., 1.)
        } else {
            0.5
        };
        let mut part = fraction * length;
        for pair in self.points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let len = distance(a, b);
            if len > 0. && part <= len {
                return Point {
                    x: a.x + (b.x - a.x) * part / len,
                    y: a.y + (b.y - a.y) * part / len,
                };
            }
            part -= len;
        }
        self.points
            .last()
            .copied()
            .unwrap_or(Point { x: 0., y: 0. })
    }
}
#[derive(Debug, Default)]
pub struct UpdateReport {
    pub rerouted: Vec<EdgeId>,
    pub degraded: usize,
}
pub struct RoutingIndex {
    spatial: SpatialIndex,
    nodes: BTreeMap<NodeId, usize>,
    edges: BTreeMap<EdgeId, usize>,
    endpoints: BTreeMap<EdgeId, (NodeId, NodeId)>,
    strokes: BTreeMap<StrokeId, usize>,
    adjacent: BTreeMap<NodeId, BTreeSet<EdgeId>>,
    routes: BTreeMap<EdgeId, Route>,
    pending_final: BTreeSet<EdgeId>,
    gesture: Option<RouteUndo>,
    options: RouteOptions,
}
struct RouteUndo {
    routes: BTreeMap<EdgeId, Route>,
    pending: BTreeSet<EdgeId>,
}
fn invalid(s: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s.to_string())
}
impl RoutingIndex {
    pub fn build(board: &Board, options: RouteOptions) -> io::Result<Self> {
        board.validate().map_err(invalid)?;
        if board.nodes.iter().any(|n| !crate::rect_ok(n.bounds))
            || board
                .edges
                .iter()
                .flat_map(|e| &e.waypoints)
                .any(|&p| !crate::point_ok(p))
            || board.strokes.iter().any(|s| {
                !crate::coordinate(s.width) || s.points.iter().any(|&p| !crate::point_ok(p))
            })
        {
            return Err(invalid("geometry outside supported board coordinates"));
        }
        if ![options.clearance, options.bend_cost, options.crossing_cost]
            .into_iter()
            .all(|c| c.is_finite() && (0.0..=1e8).contains(&c))
        {
            return Err(invalid("invalid orthogonal route costs"));
        }
        let mut adjacent = BTreeMap::<_, BTreeSet<_>>::new();
        for e in &board.edges {
            adjacent.entry(e.from.node).or_default().insert(e.id);
            adjacent.entry(e.to.node).or_default().insert(e.id);
        }
        let mut index = Self {
            spatial: SpatialIndex::base(board),
            nodes: board
                .nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (n.id, i))
                .collect(),
            edges: board
                .edges
                .iter()
                .enumerate()
                .map(|(i, e)| (e.id, i))
                .collect(),
            endpoints: board
                .edges
                .iter()
                .map(|e| (e.id, (e.from.node, e.to.node)))
                .collect(),
            strokes: board
                .strokes
                .iter()
                .enumerate()
                .map(|(i, s)| (s.id, i))
                .collect(),
            adjacent,
            routes: BTreeMap::new(),
            pending_final: BTreeSet::new(),
            gesture: None,
            options,
        };
        // Stable generation order, including when the serialization order differs.
        let ids: Vec<_> = index.edges.keys().copied().collect();
        for id in ids {
            index.reroute(board, id, RouteMode::Final)?;
        }
        Ok(index)
    }
    pub fn spatial(&self) -> &SpatialIndex {
        &self.spatial
    }
    pub fn into_spatial(self) -> SpatialIndex {
        self.spatial
    }
    pub fn route(&self, id: EdgeId) -> Option<&Route> {
        self.routes.get(&id)
    }
    pub fn options(&self) -> RouteOptions {
        self.options
    }
    pub(crate) fn begin_gesture(&mut self) -> io::Result<()> {
        if self.gesture.is_some() {
            return Err(invalid("route gesture already active"));
        }
        self.gesture = Some(RouteUndo {
            routes: BTreeMap::new(),
            pending: self.pending_final.clone(),
        });
        Ok(())
    }
    pub(crate) fn accept_gesture(&mut self) {
        self.gesture = None;
    }
    pub(crate) fn rewind_gesture(&mut self, board: &Board, nodes: &[usize], strokes: &[usize]) {
        let Some(old) = self.gesture.take() else {
            return;
        };
        for &i in nodes {
            self.spatial.update_node(&board.nodes[i]);
        }
        for &i in strokes {
            self.spatial.update_stroke(&board.strokes[i]);
        }
        for (id, route) in old.routes {
            self.spatial.set_edge(id, &route.points);
            self.routes.insert(id, route);
        }
        self.pending_final = old.pending;
    }
    /// Refresh edited waypoints, endpoint bindings and stroke segments after
    /// a non-structural authoring transaction.
    pub fn update_authored(
        &mut self,
        board: &Board,
        edge_ids: &[EdgeId],
        stroke_ids: &[StrokeId],
        mode: RouteMode,
    ) -> io::Result<UpdateReport> {
        let edges: BTreeSet<_> = edge_ids.iter().copied().collect();
        for id in &edges {
            let e = self
                .edges
                .get(id)
                .and_then(|i| board.edges.get(*i))
                .filter(|e| e.id == *id)
                .ok_or_else(|| invalid("edge index out of date"))?;
            for ep in [&e.from, &e.to] {
                let n = self.require_node(board, ep.node)?;
                if ep
                    .port
                    .is_some_and(|p| !n.ports.iter().any(|port| port.id == p))
                {
                    return Err(invalid("unknown edited edge port"));
                }
            }
            if e.waypoints.iter().any(|&p| !crate::point_ok(p)) {
                return Err(invalid("invalid edited waypoint"));
            }
        }
        let mut strokes = Vec::new();
        for id in stroke_ids {
            let stroke = self
                .strokes
                .get(id)
                .and_then(|i| board.strokes.get(*i))
                .filter(|s| s.id == *id)
                .ok_or_else(|| invalid("stroke index out of date"))?;
            if !crate::coordinate(stroke.width)
                || stroke.width <= 0.
                || stroke.points.is_empty()
                || stroke.points.iter().any(|&p| !crate::point_ok(p))
            {
                return Err(invalid("invalid edited stroke"));
            }
            strokes.push(stroke);
        }
        for s in strokes {
            self.spatial.update_stroke(s);
        }
        let mut report = UpdateReport::default();
        for id in edges {
            let e = &board.edges[self.edges[&id]];
            let binding = (e.from.node, e.to.node);
            let old = self.endpoints[&id];
            if old != binding {
                for node in [old.0, old.1] {
                    if let Some(adj) = self.adjacent.get_mut(&node) {
                        adj.remove(&id);
                    }
                }
                for node in [binding.0, binding.1] {
                    self.adjacent.entry(node).or_default().insert(id);
                }
                self.endpoints.insert(id, binding);
            }
            if self.reroute(board, id, mode)? == RouteStatus::NeedsAdjustment {
                report.degraded += 1;
            }
            if mode == RouteMode::Preview {
                self.pending_final.insert(id);
            }
            report.rerouted.push(id);
        }
        Ok(report)
    }
    /// Apply a geometry-only transaction. Give all moved members of a group or
    /// lane. Rebuild the derived index after insertion/deletion or reordering.
    pub fn update_moved(
        &mut self,
        board: &Board,
        moved: &[NodeId],
        mode: RouteMode,
    ) -> io::Result<UpdateReport> {
        if board.nodes.len() != self.nodes.len() || board.edges.len() != self.edges.len() {
            return Err(invalid("rebuild route index after structural edits"));
        }
        let mut preview = BTreeSet::new();
        let mut final_only = BTreeSet::new();
        for id in moved {
            let n = self.require_node(board, *id)?;
            n.bounds.validate().map_err(invalid)?;
            if !crate::rect_ok(n.bounds) {
                return Err(invalid("invalid moved node bounds"));
            }
            if let Some(ids) = self.adjacent.get(id) {
                preview.extend(ids.iter().copied());
            }
            if n.shape != Shape::Lane {
                // The old route could have taken a detour around the old box.
                // Reconsider its nearby segments after release, including all
                // positions traversed since the drag started.
                let old = self
                    .spatial
                    .node_rect(*id)
                    .ok_or_else(|| invalid("node not indexed"))?;
                self.near_edges(old, &mut final_only);
                self.near_edges(n.bounds, &mut preview);
            }
        }
        for id in moved {
            self.spatial.update_node(&board.nodes[self.nodes[id]]);
        }
        self.pending_final.extend(final_only);
        if mode == RouteMode::Preview {
            self.pending_final.extend(&preview);
        } else {
            preview.append(&mut self.pending_final);
        }
        let mut report = UpdateReport::default();
        for id in preview {
            if self.reroute(board, id, mode)? == RouteStatus::NeedsAdjustment {
                report.degraded += 1;
            }
            report.rerouted.push(id);
        }
        Ok(report)
    }
    fn near_edges(&self, r: Rect, ids: &mut BTreeSet<EdgeId>) {
        for e in self
            .spatial
            .entries(spatial::expand(r, self.options.clearance))
        {
            if let ObjectKey::Edge(id) = e.key {
                ids.insert(id);
            }
        }
    }
    pub fn node<'a>(&self, board: &'a Board, id: NodeId) -> Option<&'a Node> {
        self.nodes
            .get(&id)
            .and_then(|&i| board.nodes.get(i))
            .filter(|n| n.id == id)
    }
    fn require_node<'a>(&self, board: &'a Board, id: NodeId) -> io::Result<&'a Node> {
        self.node(board, id)
            .ok_or_else(|| invalid("missing or reordered route node"))
    }
    fn reroute(&mut self, board: &Board, id: EdgeId, mode: RouteMode) -> io::Result<RouteStatus> {
        let e = board
            .edges
            .get(self.edges[&id])
            .filter(|e| e.id == id)
            .ok_or_else(|| invalid("missing or reordered route edge"))?;
        let (a, b) = (
            self.require_node(board, e.from.node)?,
            self.require_node(board, e.to.node)?,
        );
        let route = make_route(&self.spatial, e, a, b, self.options, mode)?;
        let status = route.status;
        if let Some(log) = &mut self.gesture
            && let Some(old) = self.routes.get(&id)
        {
            log.routes.entry(id).or_insert_with(|| old.clone());
        }
        self.spatial.set_edge(id, &route.points);
        self.routes.insert(id, route);
        Ok(status)
    }
}
#[derive(Clone, Copy)]
struct Terminal {
    point: Point,
    stub: Point,
}
fn center(r: Rect) -> Point {
    Point {
        x: r.x + r.width / 2.,
        y: r.y + r.height / 2.,
    }
}
fn terminal(n: &Node, ep: &Endpoint, towards: Point, clearance: f64) -> io::Result<Terminal> {
    let r = n.bounds;
    let c = center(r);
    let (anchor, nx, ny) = if let Some(id) = ep.port {
        let port = n
            .ports
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("missing route port"))?;
        let p = port.anchor;
        let (dx, dy) = (p.x - 0.5, p.y - 0.5);
        // Interior custom anchors use the nearest box side. In a tie,
        // prefer the direction toward the opposite endpoint.
        let (nx, ny) = if dx == 0. && dy == 0. {
            direction(towards.x - c.x, towards.y - c.y)
        } else {
            direction(dx, dy)
        };
        (p, nx, ny)
    } else {
        let (nx, ny) = direction((towards.x - c.x) / r.width, (towards.y - c.y) / r.height);
        (
            Point {
                x: (nx + 1.) / 2.,
                y: (ny + 1.) / 2.,
            },
            nx,
            ny,
        )
    };
    let point = Point {
        x: r.x + r.width * anchor.x,
        y: r.y + r.height * anchor.y,
    };
    let stub = Point {
        x: if nx < 0. {
            r.x - clearance
        } else if nx > 0. {
            r.x + r.width + clearance
        } else {
            point.x
        },
        y: if ny < 0. {
            r.y - clearance
        } else if ny > 0. {
            r.y + r.height + clearance
        } else {
            point.y
        },
    };
    if ![point.x, point.y, stub.x, stub.y]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err(invalid("route coordinate overflow"));
    }
    Ok(Terminal { point, stub })
}
fn direction(dx: f64, dy: f64) -> (f64, f64) {
    if dx.abs() >= dy.abs() {
        (if dx < 0. { -1. } else { 1. }, 0.)
    } else {
        (0., if dy < 0. { -1. } else { 1. })
    }
}
fn distance(a: Point, b: Point) -> f64 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}
fn push(points: &mut Vec<Point>, p: Point) {
    if points.last() != Some(&p) {
        points.push(p);
    }
}
fn make_route(
    spatial: &SpatialIndex,
    e: &Edge,
    from: &Node,
    to: &Node,
    opt: RouteOptions,
    mode: RouteMode,
) -> io::Result<Route> {
    let same = from.id == to.id;
    let (a_target, b_target) = if same {
        let c = center(from.bounds);
        (
            Point {
                x: c.x + from.bounds.width,
                y: c.y,
            },
            Point {
                x: c.x,
                y: c.y - from.bounds.height,
            },
        )
    } else {
        (center(to.bounds), center(from.bounds))
    };
    let a = terminal(from, &e.from, a_target, opt.clearance)?;
    let b = terminal(to, &e.to, b_target, opt.clearance)?;
    let mut points = vec![a.point];
    push(&mut points, a.stub);
    let mut status = RouteStatus::Clear;
    for (terminal, own) in [(a, from.id), (b, to.id)] {
        let box_ = spatial::expand(spatial::rect(terminal.point, terminal.stub), opt.clearance);
        if spatial.entries(box_).any(|en|matches!((en.key,en.primitive),(ObjectKey::Node(id),Primitive::Node(shape)) if id!=own && shape!=Shape::Lane)
                && search::blocked(terminal.point,terminal.stub,spatial::expand(en.bounds,opt.clearance))){
            status=RouteStatus::NeedsAdjustment;
        }
    }
    let mut start = a.stub;
    for (i, end) in e.waypoints.iter().copied().chain([b.stub]).enumerate() {
        let previous = points
            .windows(2)
            .last()
            .and_then(|p| search::axis(p[0], p[1]));
        let next = if i == e.waypoints.len() {
            search::axis(b.stub, b.point)
        } else {
            None
        };
        let path = search::route_leg(
            spatial,
            e.id,
            start,
            end,
            opt,
            mode,
            search::Ends { previous, next },
        );
        if let Some(path) = path {
            for p in path {
                push(&mut points, p);
            }
        } else {
            status = RouteStatus::NeedsAdjustment;
            push(
                &mut points,
                Point {
                    x: end.x,
                    y: start.y,
                },
            );
            push(&mut points, end);
        }
        start = end;
    }
    push(&mut points, b.point);
    if points.len() == 1 {
        status = RouteStatus::NeedsAdjustment;
    }
    Ok(Route { points, status })
}
