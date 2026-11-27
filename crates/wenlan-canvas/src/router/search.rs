//! Rectilinear visibility channels. Dijkstra states distinguish the incoming
//! direction, so length, turns and crossings are charged independently.
use super::{RouteMode, RouteOptions, distance};
use crate::spatial::{self, ObjectKey, Primitive, SpatialIndex};
use std::{cmp::Ordering, collections::BinaryHeap};
use wenlan_model::{
    board::Shape,
    drawing::{Point, Rect},
    id::EdgeId,
};

pub(super) fn blocked(a: Point, b: Point, r: Rect) -> bool {
    let right = r.x + r.width;
    let bottom = r.y + r.height;
    if a == b {
        return a.x > r.x && a.x < right && a.y > r.y && a.y < bottom;
    }
    if a.y == b.y {
        a.y > r.y && a.y < bottom && a.x.min(b.x) < right && a.x.max(b.x) > r.x
    } else {
        a.x > r.x && a.x < right && a.y.min(b.y) < bottom && a.y.max(b.y) > r.y
    }
}
#[derive(Default)]
struct Window {
    obstacles: Vec<Rect>,
    segments: Vec<(Point, Point)>,
}
impl Window {
    fn read(
        index: &SpatialIndex,
        id: EdgeId,
        region: Rect,
        options: RouteOptions,
        limit: usize,
    ) -> Option<Self> {
        let mut window = Self::default();
        for e in index.entries(spatial::expand(region, options.clearance)) {
            match (e.key, e.primitive) {
                (ObjectKey::Node(_), Primitive::Node(s)) if s != Shape::Lane => window
                    .obstacles
                    .push(spatial::expand(e.bounds, options.clearance)),
                (ObjectKey::Edge(other), Primitive::Segment { a, b, .. })
                    if other != id && options.crossing_cost > 0. =>
                {
                    window.segments.push((a, b))
                }
                _ => continue,
            }
            if window.obstacles.len() + window.segments.len() > limit {
                return None;
            }
        }
        Some(window)
    }
    fn score(&self, a: Point, b: Point, opt: RouteOptions) -> Option<f64> {
        if self.obstacles.iter().any(|&o| blocked(a, b, o)) {
            return None;
        }
        let mut interference = 0.;
        for &(c, d) in &self.segments {
            if crosses(a, b, c, d) {
                interference += 1.;
            } else if a.x == b.x && c.x == d.x && a.x == c.x {
                interference += overlap(a.y, b.y, c.y, d.y) / opt.clearance.max(1.);
            } else if a.y == b.y && c.y == d.y && a.y == c.y {
                interference += overlap(a.x, b.x, c.x, d.x) / opt.clearance.max(1.);
            }
        }
        Some(distance(a, b) + opt.crossing_cost * interference)
    }
}
fn overlap(a: f64, b: f64, c: f64, d: f64) -> f64 {
    (a.max(b).min(c.max(d)) - a.min(b).max(c.min(d))).max(0.)
}
pub(super) fn axis(a: Point, b: Point) -> Option<usize> {
    if a == b {
        None
    } else {
        Some(usize::from(a.x == b.x))
    }
}
#[derive(Clone, Copy)]
pub(super) struct Ends {
    pub previous: Option<usize>,
    pub next: Option<usize>,
}
impl Ends {
    fn extra(&self, first: usize, last: usize) -> usize {
        usize::from(self.previous.is_some_and(|v| v != first))
            + usize::from(self.next.is_some_and(|v| v != last))
    }
}
fn crosses(a: Point, b: Point, c: Point, d: Point) -> bool {
    // Half-open moving segments count a crossing on a visibility vertex once.
    // Arrivals at another edge's terminal do not incur a crossing penalty.
    if a.y == b.y && c.x == d.x {
        c.x >= a.x.min(b.x) && c.x < a.x.max(b.x) && a.y > c.y.min(d.y) && a.y < c.y.max(d.y)
    } else if a.x == b.x && c.y == d.y {
        c.y >= a.y.min(b.y) && c.y < a.y.max(b.y) && a.x > c.x.min(d.x) && a.x < c.x.max(d.x)
    } else {
        false
    }
}
pub(super) fn route_leg(
    index: &SpatialIndex,
    id: EdgeId,
    a: Point,
    b: Point,
    opt: RouteOptions,
    mode: RouteMode,
    ends: Ends,
) -> Option<Vec<Point>> {
    let base = spatial::rect(a, b);
    let attempts = if mode == RouteMode::Preview { 2 } else { 4 };
    let initial = (opt.clearance * 4.)
        .max(32.)
        .max((base.width + base.height).min(640.) / 6.);
    let mut best: Option<(f64, Vec<Point>)> = None;
    for i in 0..attempts {
        let region = spatial::expand(base, initial * (1usize << i) as f64);
        if !spatial::valid(region) {
            return None;
        }
        let limit = if mode == RouteMode::Preview {
            512
        } else {
            2048
        };
        let Some(context) = Window::read(index, id, region, opt, limit) else {
            break;
        };
        if context
            .obstacles
            .iter()
            .any(|o| blocked(a, a, *o) || blocked(b, b, *o))
        {
            return None;
        }
        if a == b {
            return Some(vec![a]);
        }
        let direct = distance(a, b);
        if a.x == b.x || a.y == b.y {
            if context.score(a, b, opt) == Some(direct) {
                return Some(vec![a, b]);
            }
        } else {
            let target_bends = ends.extra(0, 1).min(ends.extra(1, 0));
            for mid in [Point { x: a.x, y: b.y }, Point { x: b.x, y: a.y }] {
                if context.score(a, mid, opt) == Some(distance(a, mid))
                    && context.score(mid, b, opt) == Some(distance(mid, b))
                    && ends.extra(axis(a, mid)?, axis(mid, b)?) == target_bends
                {
                    // Manhattan length and one bend are a tight lower bound.
                    return Some(vec![a, mid, b]);
                }
            }
        }
        if let Some(path) = channels(&context, a, b, region, opt, mode, ends) {
            let cost = path
                .windows(2)
                .filter_map(|p| context.score(p[0], p[1], opt))
                .sum::<f64>()
                + (path.len().saturating_sub(2)
                    + ends.extra(axis(path[0], path[1])?, axis(path[path.len() - 2], b)?))
                    as f64
                    * opt.bend_cost;
            if best.as_ref().is_none_or(|(prev, _)| cost < *prev) {
                best = Some((cost, path));
            }
        }
        // Any route leaving the current rectangle must reach at least one
        // side and come back. If that lower bound exceeds the best path cost,
        // further expansion cannot improve the result.
        let escape_bound = distance(a, b) + 2. * (base.x - region.x);
        if best
            .as_ref()
            .is_some_and(|(score, _)| *score <= escape_bound)
        {
            break;
        }
    }
    best.map(|(_, path)| path)
}
#[derive(Clone, Copy, Debug)]
struct Visit {
    potential: f64,
    cost: f64,
    state: usize,
}
impl PartialEq for Visit {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Visit {}
impl PartialOrd for Visit {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Visit {
    fn cmp(&self, o: &Self) -> Ordering {
        o.potential
            .total_cmp(&self.potential)
            .then_with(|| o.cost.total_cmp(&self.cost))
            .then_with(|| o.state.cmp(&self.state))
    }
}
fn clean_axis(v: &mut Vec<f64>, lo: f64, hi: f64) {
    v.retain(|n| n.is_finite() && *n >= lo && *n <= hi);
    for x in v.iter_mut() {
        if *x == 0. {
            *x = 0.;
        }
    } // coalesce signed zero for binary lookup
    v.sort_by(f64::total_cmp);
    v.dedup();
}
fn coord_index(v: &[f64], x: f64) -> Option<usize> {
    v.binary_search_by(|n| n.partial_cmp(&x).unwrap_or(Ordering::Equal))
        .ok()
}
fn channels(
    window: &Window,
    a: Point,
    b: Point,
    r: Rect,
    opt: RouteOptions,
    mode: RouteMode,
    ends: Ends,
) -> Option<Vec<Point>> {
    let mut xs = vec![r.x, r.x + r.width, a.x, b.x];
    let mut ys = vec![r.y, r.y + r.height, a.y, b.y];
    for o in &window.obstacles {
        xs.extend([o.x, o.x + o.width]);
        ys.extend([o.y, o.y + o.height]);
    }
    let gap = opt.clearance.max(1.);
    // Channels just beyond crossing segments also allow detours in otherwise
    // empty space when avoiding an existing wire outweighs the added length.
    for &(p, q) in &window.segments {
        if p.x == q.x {
            ys.extend([p.y.min(q.y) - gap, p.y.max(q.y) + gap]);
        }
        if p.y == q.y {
            xs.extend([p.x.min(q.x) - gap, p.x.max(q.x) + gap]);
        }
    }
    clean_axis(&mut xs, r.x, r.x + r.width);
    clean_axis(&mut ys, r.y, r.y + r.height);
    let w = xs.len();
    let h = ys.len();
    let count = w.checked_mul(h)?;
    let (max_vertices, max_tests) = if mode == RouteMode::Preview {
        (4096, 500_000)
    } else {
        (16384, 5_000_000)
    };
    if count > max_vertices
        || count.saturating_mul(window.obstacles.len() + window.segments.len()) > max_tests
    {
        return None;
    }
    let point = |v: usize| Point {
        x: xs[v % w],
        y: ys[v / w],
    };
    let addr = |p: Point| Some(coord_index(&ys, p.y)? * w + coord_index(&xs, p.x)?);
    let start = addr(a)?;
    let goal = addr(b)?;
    let mut costs = vec![f64::INFINITY; count * 2];
    let mut prev = vec![usize::MAX; count * 2];
    let mut q = BinaryHeap::new();
    for dir in 0..2 {
        if ends.previous.is_some_and(|v| v != dir) {
            continue;
        }
        let state = start * 2 + dir;
        costs[state] = 0.;
        q.push(Visit {
            state,
            cost: 0.,
            potential: distance(a, b),
        });
    }
    while let Some(Visit { state, cost, .. }) = q.pop() {
        if cost > costs[state] {
            continue;
        }
        let i = state / 2;
        if i == goal {
            let mut answer = vec![];
            let mut at = state;
            loop {
                answer.push(point(at / 2));
                if prev[at] == usize::MAX {
                    break;
                }
                at = prev[at];
            }
            answer.reverse();
            // Collapse visibility vertices on the same horizontal/vertical run.
            let mut out: Vec<Point> = vec![];
            for p in answer {
                if out.len() >= 2 {
                    let k = out.len();
                    let (a, b) = (out[k - 2], out[k - 1]);
                    if (a.x == b.x && b.x == p.x) || (a.y == b.y && b.y == p.y) {
                        out.pop();
                    }
                }
                out.push(p);
            }
            return Some(out);
        }
        for (next, dir) in [
            ((i % w > 0).then(|| i - 1), 0),
            ((i % w + 1 < w).then(|| i + 1), 0),
            ((i >= w).then(|| i - w), 1),
            ((i / w + 1 < h).then(|| i + w), 1),
        ] {
            let Some(vertex) = next else {
                continue;
            };
            let p = point(vertex);
            let Some(step) = window.score(point(i), p, opt) else {
                continue;
            };
            let terminal_turn = usize::from(vertex == goal && ends.next.is_some_and(|v| v != dir));
            let total = cost
                + step
                + (usize::from(dir != state % 2) + terminal_turn) as f64 * opt.bend_cost;
            let ns = vertex * 2 + dir;
            if total < costs[ns] {
                costs[ns] = total;
                prev[ns] = state;
                q.push(Visit {
                    state: ns,
                    cost: total,
                    potential: total + distance(p, b),
                });
            }
        }
    }
    None
}
