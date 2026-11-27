use super::*;

fn group_chain(s: &Scene, mut id: Option<GroupId>) -> io::Result<Vec<GroupId>> {
    let mut out = vec![];
    let mut seen = BTreeSet::new();
    while let Some(g) = id {
        if !seen.insert(g) {
            return Err(invalid("cyclic group"));
        }
        let group = s
            .board
            .groups
            .iter()
            .find(|a| a.id == g)
            .ok_or_else(|| invalid("unknown group"))?;
        out.push(g);
        id = group.parent;
    }
    Ok(out)
}
fn info(s: &Scene, item: Item) -> io::Result<(bool, Option<GroupId>)> {
    match item {
        Item::Node(id) => s
            .board
            .nodes
            .iter()
            .find(|v| v.id == id)
            .map(|v| (v.locked, v.group)),
        Item::Edge(id) => s
            .board
            .edges
            .iter()
            .find(|v| v.id == id)
            .map(|v| (v.locked, v.group)),
        Item::Stroke(id) => s
            .board
            .strokes
            .iter()
            .find(|v| v.id == id)
            .map(|v| (v.locked, v.group)),
        Item::Group(id) => s
            .board
            .groups
            .iter()
            .find(|v| v.id == id)
            .map(|v| (v.locked, v.parent)),
    }
    .ok_or_else(|| invalid("unknown canvas object"))
}
pub(super) fn unlocked(s: &Scene, item: Item, ignore_own: bool) -> io::Result<()> {
    let (own, group) = info(s, item)?;
    if own && !ignore_own {
        return Err(invalid("object is locked"));
    }
    check_groups(s, group)?;
    if let Item::Node(id) = item {
        let mut id = s
            .board
            .nodes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.lane);
        let mut seen = BTreeSet::new();
        while let Some(lane) = id {
            if !seen.insert(lane) {
                return Err(invalid("cyclic lane ownership"));
            }
            let n = s
                .board
                .nodes
                .iter()
                .find(|n| n.id == lane)
                .ok_or_else(|| invalid("unknown parent lane"))?;
            if n.locked {
                return Err(invalid("parent lane is locked"));
            }
            check_groups(s, n.group)?;
            id = n.lane;
        }
    }
    Ok(())
}
pub(super) fn check_groups(s: &Scene, group: Option<GroupId>) -> io::Result<()> {
    for id in group_chain(s, group)? {
        if s.board.groups.iter().any(|g| g.id == id && g.locked) {
            return Err(invalid("parent group is locked"));
        }
    }
    Ok(())
}
pub(super) struct Motion {
    pub nodes: Vec<usize>,
    pub edges: Vec<usize>,
    pub strokes: Vec<usize>,
}
impl Motion {
    pub fn plan(s: &Scene, item: Item) -> io::Result<Self> {
        unlocked(s, item, false)?;
        // Most pointer gestures move one independent node. A self-loop with
        // authored bends must instead participate in the full ownership walk.
        if let Item::Node(id) = item {
            if let Some(i) = s.board.nodes.iter().position(|n| n.id == id) {
                let n = &s.board.nodes[i];
                if n.group.is_none()
                    && n.shape != Shape::Lane
                    && !s
                        .board
                        .edges
                        .iter()
                        .any(|e| e.from.node == id && e.to.node == id && !e.waypoints.is_empty())
                {
                    return Ok(Self {
                        nodes: vec![i],
                        edges: vec![],
                        strokes: vec![],
                    });
                }
            }
        }
        use std::collections::BTreeMap;
        let mut linked = BTreeMap::<Item, Vec<Item>>::new();
        let mut attach = |child: Item, parent: Option<GroupId>| {
            if let Some(g) = parent {
                linked.entry(child).or_default().push(Item::Group(g));
                linked.entry(Item::Group(g)).or_default().push(child);
            }
        };
        for n in &s.board.nodes {
            attach(Item::Node(n.id), n.group);
        }
        for e in &s.board.edges {
            attach(Item::Edge(e.id), e.group);
        }
        for pen in &s.board.strokes {
            attach(Item::Stroke(pen.id), pen.group);
        }
        for g in &s.board.groups {
            attach(Item::Group(g.id), g.parent);
        }
        for n in &s.board.nodes {
            if let Some(parent) = n.lane {
                linked
                    .entry(Item::Node(parent))
                    .or_default()
                    .push(Item::Node(n.id));
            }
        }
        let mut internal = BTreeMap::<NodeId, Vec<&Edge>>::new();
        for e in &s.board.edges {
            if !e.waypoints.is_empty() {
                internal.entry(e.from.node).or_default().push(e);
                internal.entry(e.to.node).or_default().push(e);
            }
        }
        let mut selected = BTreeSet::new();
        let mut todo = vec![item];
        while let Some(next) = todo.pop() {
            if !selected.insert(next) {
                continue;
            }
            unlocked(s, next, false)?;
            if let Some(connected) = linked.get(&next) {
                todo.extend(connected.iter().copied());
            }
            if let Item::Node(id) = next {
                if let Some(n) = s
                    .board
                    .nodes
                    .iter()
                    .find(|n| n.id == id && n.shape == Shape::Lane)
                {
                    let r = n.bounds;
                    for pen in &s.board.strokes {
                        if pen
                            .points
                            .iter()
                            .all(|p| super::super::spatial::contains(r, *p))
                        {
                            todo.push(Item::Stroke(pen.id));
                        }
                    }
                }
                for e in internal.get(&id).into_iter().flatten() {
                    if selected.contains(&Item::Node(e.from.node))
                        && selected.contains(&Item::Node(e.to.node))
                    {
                        todo.push(Item::Edge(e.id));
                    }
                }
            }
        }
        let nodes = s
            .board
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| selected.contains(&Item::Node(n.id)).then_some(i))
            .collect();
        let edges = s
            .board
            .edges
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                (!e.waypoints.is_empty() && selected.contains(&Item::Edge(e.id))).then_some(i)
            })
            .collect();
        let strokes = s
            .board
            .strokes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| selected.contains(&Item::Stroke(p.id)).then_some(i))
            .collect();
        Ok(Self {
            nodes,
            edges,
            strokes,
        })
    }
    pub fn place(&self, s: &mut Scene, origin: &Scene, d: Point) -> io::Result<()> {
        if !point_ok(d) {
            return Err(invalid("invalid translation"));
        }
        let shifted = |p: Point| Point {
            x: p.x + d.x,
            y: p.y + d.y,
        };
        let moved_rect = |r: Rect| Rect {
            x: r.x + d.x,
            y: r.y + d.y,
            ..r
        };
        if self
            .nodes
            .iter()
            .any(|&i| !rect_ok(moved_rect(origin.board.nodes[i].bounds)))
            || self.edges.iter().any(|&i| {
                origin.board.edges[i]
                    .waypoints
                    .iter()
                    .any(|&p| !point_ok(shifted(p)))
            })
            || self.strokes.iter().any(|&i| {
                origin.board.strokes[i]
                    .points
                    .iter()
                    .any(|&p| !point_ok(shifted(p)))
            })
        {
            return Err(invalid("translated geometry exceeds bounds"));
        }
        for &i in &self.nodes {
            s.board.nodes[i].bounds = moved_rect(origin.board.nodes[i].bounds);
        }
        for &i in &self.edges {
            for (p, &q) in s.board.edges[i]
                .waypoints
                .iter_mut()
                .zip(&origin.board.edges[i].waypoints)
            {
                *p = shifted(q);
            }
        }
        for &i in &self.strokes {
            for (p, &q) in s.board.strokes[i]
                .points
                .iter_mut()
                .zip(&origin.board.strokes[i].points)
            {
                *p = shifted(q);
            }
        }
        Ok(())
    }
    pub fn route(
        &self,
        index: &mut RoutingIndex,
        s: &Scene,
        mode: RouteMode,
    ) -> io::Result<UpdateReport> {
        let ids: Vec<_> = self.nodes.iter().map(|&i| s.board.nodes[i].id).collect();
        let mut report = index.update_moved(&s.board, &ids, mode)?;
        let edges: Vec<_> = self
            .edges
            .iter()
            .map(|&i| s.board.edges[i].id)
            .filter(|id| !report.rerouted.contains(id))
            .collect();
        let strokes: Vec<_> = self
            .strokes
            .iter()
            .map(|&i| s.board.strokes[i].id)
            .collect();
        if !edges.is_empty() || !strokes.is_empty() {
            let r = index.update_authored(&s.board, &edges, &strokes, mode)?;
            report.rerouted.extend(r.rerouted);
            report.degraded += r.degraded;
        }
        Ok(report)
    }
}
