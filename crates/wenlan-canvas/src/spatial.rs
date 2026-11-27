//! R-tree broad phase with shape and segment narrow phases in board coordinates.
use rstar::{AABB, RTree, RTreeObject};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use wenlan_model::{
    board::{Board, Node, Shape, Stroke},
    drawing::{Point, Rect},
    id::{EdgeId, NodeId, StrokeId},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjectKey {
    Node(NodeId),
    Edge(EdgeId),
    Stroke(StrokeId),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Primitive {
    Node(Shape),
    Segment { a: Point, b: Point, radius: f64 },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Entry {
    pub key: ObjectKey,
    pub bounds: Rect,
    pub primitive: Primitive,
}
impl RTreeObject for Entry {
    type Envelope = AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        envelope(self.bounds)
    }
}
pub(crate) fn envelope(r: Rect) -> AABB<[f64; 2]> {
    AABB::from_corners([r.x, r.y], [r.x + r.width, r.y + r.height])
}
pub(crate) fn rect(a: Point, b: Point) -> Rect {
    Rect {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        width: (a.x - b.x).abs(),
        height: (a.y - b.y).abs(),
    }
}
pub(crate) fn expand(r: Rect, by: f64) -> Rect {
    Rect {
        x: r.x - by,
        y: r.y - by,
        width: r.width + by * 2.,
        height: r.height + by * 2.,
    }
}
pub(crate) fn valid(r: Rect) -> bool {
    [r.x, r.y, r.x + r.width, r.y + r.height]
        .iter()
        .all(|x| x.is_finite())
        && r.width >= 0.
        && r.height >= 0.
}
pub(crate) fn contains(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.y >= r.y && p.x <= r.x + r.width && p.y <= r.y + r.height
}
pub(crate) fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let n = dx * dx + dy * dy;
    let t = if n == 0. {
        0.
    } else {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / n).clamp(0., 1.)
    };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}
fn corners(r: Rect) -> [Point; 4] {
    [
        Point { x: r.x, y: r.y },
        Point {
            x: r.x + r.width,
            y: r.y,
        },
        Point {
            x: r.x + r.width,
            y: r.y + r.height,
        },
        Point {
            x: r.x,
            y: r.y + r.height,
        },
    ]
}
// Liang–Barsky clipping also handles point and one-dimensional marquees.
fn intersects_segment(r: Rect, a: Point, b: Point) -> bool {
    let mut t_min = 0.0_f64;
    let mut t_max = 1.0_f64;
    for (start, delta, lo, hi) in [
        (a.x, b.x - a.x, r.x, r.x + r.width),
        (a.y, b.y - a.y, r.y, r.y + r.height),
    ] {
        if delta == 0. {
            if start < lo || start > hi {
                return false;
            }
        } else {
            let (s, e) = ((lo - start) / delta, (hi - start) / delta);
            t_min = t_min.max(s.min(e));
            t_max = t_max.min(s.max(e));
            if t_min > t_max {
                return false;
            }
        }
    }
    true
}
fn point_rect_distance(p: Point, r: Rect) -> f64 {
    (p.x - p.x.clamp(r.x, r.x + r.width)).hypot(p.y - p.y.clamp(r.y, r.y + r.height))
}
fn intersects_thick_segment(r: Rect, a: Point, b: Point, radius: f64) -> bool {
    intersects_segment(r, a, b)
        || point_rect_distance(a, r) <= radius
        || point_rect_distance(b, r) <= radius
        || corners(r)
            .iter()
            .any(|&p| segment_distance(p, a, b) <= radius)
}
fn node_hit(s: Shape, r: Rect, p: Point, tolerance: f64) -> bool {
    use kurbo::{ParamCurveNearest, Shape as _};
    if matches!(s, Shape::Text | Shape::Lane) {
        return point_rect_distance(p, r) <= tolerance;
    }
    let path = crate::render::silhouette(s, r);
    let sample = kurbo::Point::new(p.x, p.y);
    path.contains(sample)
        || path
            .segments()
            .any(|line| line.nearest(sample, 1e-6).distance_sq <= tolerance.max(1e-9).powi(2))
}
#[derive(Clone, Default)]
pub struct SpatialIndex {
    tree: RTree<Entry>,
    objects: BTreeMap<ObjectKey, Vec<Entry>>,
}
impl SpatialIndex {
    /// Build the same derived routes used for painting before indexing edges.
    pub fn build(board: &Board) -> io::Result<Self> {
        Ok(crate::router::RoutingIndex::build(board, Default::default())?.into_spatial())
    }
    pub(crate) fn base(board: &Board) -> Self {
        let mut objects = BTreeMap::new();
        for n in &board.nodes {
            objects.insert(ObjectKey::Node(n.id), vec![node_entry(n)]);
        }
        for s in &board.strokes {
            let key = ObjectKey::Stroke(s.id);
            let segments = segments(key, &s.points, s.width / 2.);
            objects.insert(key, segments);
        }
        let tree = RTree::bulk_load(objects.values().flatten().copied().collect());
        Self { tree, objects }
    }
    pub(crate) fn update_node(&mut self, node: &Node) {
        self.replace(ObjectKey::Node(node.id), vec![node_entry(node)]);
    }
    pub(crate) fn update_stroke(&mut self, stroke: &Stroke) {
        let key = ObjectKey::Stroke(stroke.id);
        self.replace(key, segments(key, &stroke.points, stroke.width / 2.));
    }
    pub(crate) fn set_edge(&mut self, id: EdgeId, points: &[Point]) {
        let key = ObjectKey::Edge(id);
        // A straight wire is one crossing obstacle even where a port stub or
        // authored waypoint subdivides it. Keep those vertices in Route for
        // authoring, but merge them in the geometric index.
        let mut runs: Vec<Point> = Vec::new();
        for &p in points {
            if let [.., a, b] = runs.as_slice() {
                if ((a.x == b.x && b.x == p.x) || (a.y == b.y && b.y == p.y))
                    && contains(rect(*a, p), *b)
                {
                    runs.pop();
                }
            }
            runs.push(p);
        }
        self.replace(key, segments(key, &runs, 0.));
    }
    fn replace(&mut self, key: ObjectKey, new: Vec<Entry>) {
        if let Some(old) = self.objects.remove(&key) {
            for e in old {
                self.tree.remove(&e);
            }
        }
        for e in &new {
            self.tree.insert(*e);
        }
        self.objects.insert(key, new);
    }
    pub(crate) fn entries(&self, r: Rect) -> impl Iterator<Item = &Entry> {
        self.tree.locate_in_envelope_intersecting(&envelope(r))
    }
    pub(crate) fn node_rect(&self, id: NodeId) -> Option<Rect> {
        self.objects
            .get(&ObjectKey::Node(id))?
            .first()
            .map(|e| e.bounds)
    }
    /// Ports may occupy clipped corners outside the painted silhouette.
    pub(crate) fn node_boxes(&self, r: Rect) -> impl Iterator<Item = NodeId> + '_ {
        self.entries(r).filter_map(|e| match e.key {
            ObjectKey::Node(id) => Some(id),
            _ => None,
        })
    }
    /// All hit identities, ordered by kind and stable ID, independent of tree packing.
    pub fn hit(&self, p: Point, tolerance: f64) -> Vec<ObjectKey> {
        if !p.x.is_finite() || !p.y.is_finite() || !tolerance.is_finite() || tolerance < 0. {
            return vec![];
        }
        let bounds = expand(rect(p, p), tolerance);
        if !valid(bounds) {
            return vec![];
        }
        self.entries(bounds)
            .filter(|e| match e.primitive {
                Primitive::Node(s) => node_hit(s, e.bounds, p, tolerance),
                Primitive::Segment { a, b, radius } => {
                    segment_distance(p, a, b) <= radius + tolerance
                }
            })
            .map(|e| e.key)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    /// Crossing selection. Each object is returned once, including long strokes
    /// with both endpoints outside the visible region.
    pub fn viewport(&self, r: Rect) -> Vec<ObjectKey> {
        if !valid(r) {
            return vec![];
        }
        self.entries(r)
            .filter(|e| match e.primitive {
                Primitive::Node(s) => {
                    let b = e.bounds;
                    let nearest = Point {
                        x: (b.x + b.width / 2.).clamp(r.x, r.x + r.width),
                        y: (b.y + b.height / 2.).clamp(r.y, r.y + r.height),
                    };
                    node_hit(s, b, nearest, 0.)
                }
                Primitive::Segment { a, b, radius } => intersects_thick_segment(r, a, b, radius),
            })
            .map(|e| e.key)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    /// Window selection requires the entire path (including pen width) to fit.
    pub fn select(&self, r: Rect, fully_contained: bool) -> Vec<ObjectKey> {
        let mut keys = self.viewport(r);
        if fully_contained {
            keys.retain(|id| {
                self.objects.get(id).is_some_and(|entries| {
                    entries.iter().all(|e| {
                        let b = e.bounds;
                        contains(r, Point { x: b.x, y: b.y })
                            && contains(
                                r,
                                Point {
                                    x: b.x + b.width,
                                    y: b.y + b.height,
                                },
                            )
                    })
                })
            });
        }
        keys
    }
    pub fn entry_count(&self) -> usize {
        self.tree.size()
    }
}
fn node_entry(n: &Node) -> Entry {
    Entry {
        key: ObjectKey::Node(n.id),
        bounds: n.bounds,
        primitive: Primitive::Node(n.shape),
    }
}
fn segments(key: ObjectKey, points: &[Point], radius: f64) -> Vec<Entry> {
    let make = |a, b| Entry {
        key,
        bounds: expand(rect(a, b), radius),
        primitive: Primitive::Segment { a, b, radius },
    };
    if points.len() == 1 {
        return vec![make(points[0], points[0])];
    }
    points.windows(2).map(|p| make(p[0], p[1])).collect()
}
