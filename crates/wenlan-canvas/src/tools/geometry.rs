use crate::{invalid, point_ok, rect_ok};
use std::io;
use wenlan_model::{
    board::Node,
    drawing::{Point, Rect},
    id::NodeId,
};

pub(crate) fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx * dx + dy * dy;
    let t = if len == 0. {
        0.
    } else {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / len).clamp(0., 1.)
    };
    (p.x - (a.x + t * dx)).hypot(p.y - (a.y + t * dy))
}
/// Iterative Ramer–Douglas–Peucker. On exhaustion of the work budget retain the
/// remaining original samples so that the error bound still holds.
pub fn simplify(points: &[Point], tolerance: f64) -> io::Result<Vec<Point>> {
    if points.is_empty()
        || points.len() > 1_000_000
        || !tolerance.is_finite()
        || tolerance < 0.
        || points.iter().any(|&p| !point_ok(p))
    {
        return Err(invalid("invalid pen samples or tolerance"));
    }
    if points.len() < 3 {
        return Ok(points.to_vec());
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut pending = vec![(0, points.len() - 1)];
    let mut work = points.len().saturating_mul(64);
    while let Some((a, b)) = pending.pop() {
        if b <= a + 1 {
            continue;
        }
        if work < b - a {
            keep[a..=b].fill(true);
            continue;
        }
        work -= b - a;
        let Some((distance, i)) = points[a + 1..b]
            .iter()
            .enumerate()
            .map(|(i, &p)| (segment_distance(p, points[a], points[b]), a + 1 + i))
            .max_by(|x, y| x.0.total_cmp(&y.0))
        else {
            continue;
        };
        if distance > tolerance {
            keep[i] = true;
            pending.push((a, i));
            pending.push((i, b));
        }
    }
    Ok(points
        .iter()
        .zip(keep)
        .filter_map(|(&p, k)| k.then_some(p))
        .collect())
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}
impl Axis {
    fn extent(self, r: Rect) -> (f64, f64, f64, f64) {
        match self {
            Self::Horizontal => (r.x, r.width, r.y, r.height),
            Self::Vertical => (r.y, r.height, r.x, r.width),
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum Guide {
    Alignment {
        axis: Axis,
        coordinate: f64,
        reference: NodeId,
    },
    EqualGap {
        axis: Axis,
        gap: f64,
        first: NodeId,
        second: NodeId,
    },
}
#[derive(Debug, Clone, PartialEq)]
pub struct SnapResult {
    pub delta: Point,
    pub guides: Vec<Guide>,
}
/// Snap against nearby nodes supplied by the viewport's spatial index.
pub fn snap<'a>(
    moving: Rect,
    neighbors: impl IntoIterator<Item = &'a Node>,
    tolerance: f64,
) -> io::Result<SnapResult> {
    if !rect_ok(moving) || !tolerance.is_finite() || tolerance < 0. {
        return Err(invalid("invalid alignment query"));
    }
    let mut nodes: Vec<_> = neighbors.into_iter().collect();
    nodes.sort_by_key(|n| n.id);
    let mut delta = Point { x: 0., y: 0. };
    let mut guides = vec![];
    for axis in [Axis::Horizontal, Axis::Vertical] {
        let (start, len, cross, cross_len) = axis.extent(moving);
        let mut best: Option<(f64, Guide)> = None;
        let mut consider = |d: f64, guide: Guide| {
            if d.abs() <= tolerance && best.as_ref().is_none_or(|b| d.abs() < b.0.abs()) {
                best = Some((d, guide));
            }
        };
        let mut candidates = vec![];
        for n in &nodes {
            let (v, w, ortho, h) = axis.extent(n.bounds);
            for ref_at in [v, v + w / 2., v + w] {
                for a in [start, start + len / 2., start + len] {
                    consider(
                        ref_at - a,
                        Guide::Alignment {
                            axis,
                            coordinate: ref_at,
                            reference: n.id,
                        },
                    );
                }
            }
            if ortho < cross + cross_len && cross < ortho + h {
                candidates.push((v, w, n.id));
            }
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        for pair in candidates.windows(2) {
            let [(x, w, first), (y, h, second)] = [pair[0], pair[1]];
            let gap = y - x - w;
            if gap < 0. {
                continue;
            }
            let middle = (gap - len) / 2.;
            if middle >= 0. {
                consider(
                    x + w + middle - start,
                    Guide::EqualGap {
                        axis,
                        gap: middle,
                        first,
                        second,
                    },
                );
            }
            for new_start in [x - gap - len, y + h + gap] {
                consider(
                    new_start - start,
                    Guide::EqualGap {
                        axis,
                        gap,
                        first,
                        second,
                    },
                );
            }
        }
        if let Some((d, g)) = best {
            match axis {
                Axis::Horizontal => delta.x = d,
                Axis::Vertical => delta.y = d,
            };
            guides.push(g);
        }
    }
    Ok(SnapResult { delta, guides })
}
pub(super) fn distribution<'a>(
    nodes: impl Iterator<Item = &'a Node>,
    axis: Axis,
) -> io::Result<Vec<(NodeId, Point)>> {
    let mut entries: Vec<_> = nodes
        .map(|n| {
            let (min, len, _, _) = axis.extent(n.bounds);
            (min, len, n.id)
        })
        .collect();
    if entries.len() < 3 {
        return Err(invalid("equal spacing requires at least three nodes"));
    }
    entries.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    let first = entries[0];
    let last = entries[entries.len() - 1];
    let gap = (last.0 + last.1 - first.0 - entries.iter().map(|p| p.1).sum::<f64>())
        / (entries.len() - 1) as f64;
    let mut pos = first.0;
    let mut result = vec![];
    for (i, (x, w, id)) in entries.iter().enumerate() {
        if i > 0 && i + 1 < entries.len() {
            let mut d = Point { x: 0., y: 0. };
            match axis {
                Axis::Horizontal => d.x = pos - x,
                Axis::Vertical => d.y = pos - x,
            };
            result.push((*id, d));
        }
        pos += w + gap;
    }
    Ok(result)
}
