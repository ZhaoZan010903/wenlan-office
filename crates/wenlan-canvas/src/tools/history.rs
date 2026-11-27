use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
struct Delta<T> {
    before: Vec<(usize, T)>,
    after: Vec<(usize, T)>,
}
impl<T: Clone + PartialEq> Delta<T> {
    fn between<K: Ord + Copy>(a: &[T], b: &[T], id: impl Fn(&T) -> K) -> Self {
        let old: BTreeMap<_, _> = a.iter().map(|v| (id(v), v)).collect();
        let new: BTreeMap<_, _> = b.iter().map(|v| (id(v), v)).collect();
        let reordered = !a
            .iter()
            .map(&id)
            .filter(|k| new.contains_key(k))
            .eq(b.iter().map(&id).filter(|k| old.contains_key(k)));
        let side = |values: &[T], others: &BTreeMap<K, &T>| {
            values
                .iter()
                .enumerate()
                .filter(|(_, v)| reordered || others.get(&id(*v)).copied() != Some(*v))
                .map(|(i, v)| (i, v.clone()))
                .collect()
        };
        Self {
            before: side(a, &new),
            after: side(b, &old),
        }
    }
    fn apply<K: Ord>(&self, rows: &mut Vec<T>, forward: bool, id: impl Fn(&T) -> K) {
        let (remove, insert) = if forward {
            (&self.before, &self.after)
        } else {
            (&self.after, &self.before)
        };
        if remove.is_empty() && insert.is_empty() {
            return;
        }
        let keys: BTreeSet<_> = remove.iter().map(|(_, v)| id(v)).collect();
        rows.retain(|v| !keys.contains(&id(v)));
        for (i, item) in insert {
            rows.insert(*i, item.clone());
        }
    }
}
#[derive(Clone, PartialEq)]
struct Metadata {
    title: String,
    view: View,
    lanes: BTreeMap<NodeId, LaneOrientation>,
    labels: BTreeMap<EdgeId, f64>,
}
impl From<&Scene> for Metadata {
    fn from(s: &Scene) -> Self {
        Self {
            title: s.title.clone(),
            view: s.view,
            lanes: s.lane_orientation.clone(),
            labels: s.label_positions.clone(),
        }
    }
}
pub(super) struct Frame {
    nodes: Delta<Node>,
    edges: Delta<Edge>,
    strokes: Delta<Stroke>,
    groups: Delta<Group>,
    metadata: Option<(Metadata, Metadata)>,
}
impl Frame {
    pub(super) fn between(a: &Scene, b: &Scene) -> Self {
        let (old, new) = (Metadata::from(a), Metadata::from(b));
        Self {
            nodes: Delta::between(&a.board.nodes, &b.board.nodes, |v| v.id),
            edges: Delta::between(&a.board.edges, &b.board.edges, |v| v.id),
            strokes: Delta::between(&a.board.strokes, &b.board.strokes, |v| v.id),
            groups: Delta::between(&a.board.groups, &b.board.groups, |v| v.id),
            metadata: (old != new).then_some((old, new)),
        }
    }
    pub(super) fn apply(&self, s: &mut Scene, forward: bool) {
        self.nodes.apply(&mut s.board.nodes, forward, |v| v.id);
        self.edges.apply(&mut s.board.edges, forward, |v| v.id);
        self.strokes.apply(&mut s.board.strokes, forward, |v| v.id);
        self.groups.apply(&mut s.board.groups, forward, |v| v.id);
        if let Some((a, b)) = &self.metadata {
            let m = if forward { b } else { a };
            s.title.clone_from(&m.title);
            s.view = m.view;
            s.lane_orientation.clone_from(&m.lanes);
            s.label_positions.clone_from(&m.labels);
        }
    }
}
