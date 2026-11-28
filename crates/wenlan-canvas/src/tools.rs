//! Transactional commands and cancellable drag gestures over a validated scene.
mod canvas;
mod geometry;
mod history;
mod motion;
use crate::{
    LaneOrientation, Scene, View, invalid, point_ok, rect_ok,
    router::{RouteMode, RoutingIndex, UpdateReport},
};
pub use canvas::Canvas;
pub use geometry::{Axis, Guide, SnapResult, simplify, snap};
use history::Frame;
use motion::{Motion, check_groups, unlocked};
use std::{collections::BTreeSet, io};
use wenlan_model::{
    board::*,
    drawing::{Point, Rect},
    id::*,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Item {
    Node(NodeId),
    Edge(EdgeId),
    Stroke(StrokeId),
    Group(GroupId),
}
#[derive(Clone, Debug)]
pub enum Command {
    AddNode(Node),
    Connect(Edge),
    AddGroup(Group),
    AddStroke(Stroke),
    Delete(Item),
    Move(Item, Point),
    SetLock(Item, bool),
    SetGroup(Item, Option<GroupId>),
    SetLane(NodeId, Option<NodeId>),
    SetLaneOrientation(NodeId, LaneOrientation),
    EditNode(Node),
    EditEdge(Edge),
    SetLabelPosition(EdgeId, f64),
    Distribute(Vec<NodeId>, Axis),
    Erase { at: Point, radius: f64 },
    SetTitle(String),
    SetView(View),
}
pub struct Editor {
    scene: Scene,
    undo: Vec<Frame>,
    redo: Vec<Frame>,
}
impl Editor {
    pub fn new(scene: Scene) -> io::Result<Self> {
        scene.validate()?;
        Ok(Self {
            scene,
            undo: vec![],
            redo: vec![],
        })
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    pub fn into_scene(self) -> Scene {
        self.scene
    }
    pub fn history_depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
    /// A failed command leaves the entire batch and both history stacks intact.
    pub fn transact(&mut self, commands: impl IntoIterator<Item = Command>) -> io::Result<bool> {
        let draft = self.prepare(commands)?;
        Ok(self.commit(draft))
    }
    fn prepare(&self, commands: impl IntoIterator<Item = Command>) -> io::Result<Scene> {
        let mut draft = self.scene.clone();
        for command in commands {
            apply(&mut draft, command)?;
        }
        draft.validate()?;
        Ok(draft)
    }
    fn commit(&mut self, draft: Scene) -> bool {
        if self.scene == draft {
            return false;
        }
        self.undo.push(Frame::between(&self.scene, &draft));
        self.redo.clear();
        self.scene = draft;
        true
    }
    pub fn undo(&mut self) -> bool {
        if let Some(f) = self.undo.pop() {
            f.apply(&mut self.scene, false);
            self.redo.push(f);
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self) -> bool {
        if let Some(f) = self.redo.pop() {
            f.apply(&mut self.scene, true);
            self.undo.push(f);
            true
        } else {
            false
        }
    }
    pub fn drag<'a>(
        &'a mut self,
        routes: &'a mut RoutingIndex,
        item: Item,
    ) -> io::Result<Drag<'a>> {
        let motion = Motion::plan(&self.scene, item)?;
        let before = self.scene.clone();
        routes.begin_gesture()?;
        Ok(Drag {
            editor: self,
            routes,
            before: Some(before),
            motion,
        })
    }
}
/// Deltas are relative to pointer-down, including repeated previews. Dropping
/// the gesture without finishing restores the scene and its derived routes.
pub struct Drag<'a> {
    editor: &'a mut Editor,
    routes: &'a mut RoutingIndex,
    before: Option<Scene>,
    motion: Motion,
}
impl Drag<'_> {
    pub fn scene(&self) -> &Scene {
        self.editor.scene()
    }
    pub fn preview(&mut self, delta: Point) -> io::Result<UpdateReport> {
        let start = self
            .before
            .as_ref()
            .ok_or_else(|| invalid("closed canvas gesture"))?;
        self.motion.place(&mut self.editor.scene, start, delta)?;
        match self
            .motion
            .route(self.routes, &self.editor.scene, RouteMode::Preview)
        {
            Ok(report) => Ok(report),
            Err(err) => {
                self.restore()?;
                Err(err)
            }
        }
    }
    pub fn finish(mut self) -> io::Result<UpdateReport> {
        if self.before.is_none() {
            return Err(invalid("closed canvas gesture"));
        }
        let report = self
            .motion
            .route(self.routes, &self.editor.scene, RouteMode::Final)?;
        let start = self
            .before
            .take()
            .ok_or_else(|| invalid("closed canvas gesture"))?;
        if start != self.editor.scene {
            self.routes.accept_gesture();
            self.editor
                .undo
                .push(Frame::between(&start, &self.editor.scene));
            self.editor.redo.clear();
        } else {
            self.routes
                .rewind_gesture(&start.board, &self.motion.nodes, &self.motion.strokes);
        }
        Ok(report)
    }
    pub fn cancel(mut self) -> io::Result<()> {
        self.restore()
    }
    fn restore(&mut self) -> io::Result<()> {
        if let Some(s) = self.before.take() {
            self.routes
                .rewind_gesture(&s.board, &self.motion.nodes, &self.motion.strokes);
            self.editor.scene = s;
        }
        Ok(())
    }
}
impl Drop for Drag<'_> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn nmut(s: &mut Scene, id: NodeId) -> io::Result<&mut Node> {
    s.board
        .nodes
        .iter_mut()
        .find(|v| v.id == id)
        .ok_or_else(|| invalid("unknown node"))
}
fn emut(s: &mut Scene, id: EdgeId) -> io::Result<&mut Edge> {
    s.board
        .edges
        .iter_mut()
        .find(|v| v.id == id)
        .ok_or_else(|| invalid("unknown edge"))
}
fn smut(s: &mut Scene, id: StrokeId) -> io::Result<&mut Stroke> {
    s.board
        .strokes
        .iter_mut()
        .find(|v| v.id == id)
        .ok_or_else(|| invalid("unknown stroke"))
}
fn gmut(s: &mut Scene, id: GroupId) -> io::Result<&mut Group> {
    s.board
        .groups
        .iter_mut()
        .find(|v| v.id == id)
        .ok_or_else(|| invalid("unknown group"))
}

fn endpoints(s: &Scene, e: &Edge) -> io::Result<()> {
    for end in [&e.from, &e.to] {
        let n = s
            .board
            .nodes
            .iter()
            .find(|n| n.id == end.node)
            .ok_or_else(|| invalid("edge endpoint missing"))?;
        if n.shape == Shape::Lane {
            return Err(invalid("cannot connect to a lane container"));
        }
        if end.port.is_some_and(|p| !n.ports.iter().any(|v| v.id == p)) {
            return Err(invalid("endpoint port missing"));
        }
    }
    Ok(())
}
fn apply(s: &mut Scene, c: Command) -> io::Result<()> {
    use Command::*;
    match c {
        AddNode(n) => {
            check_groups(s, n.group)?;
            if let Some(lane) = n.lane {
                unlocked(s, Item::Node(lane), false)?;
            }
            s.board.nodes.push(n);
        }
        AddStroke(v) => {
            check_groups(s, v.group)?;
            s.board.strokes.push(v);
        }
        AddGroup(g) => {
            check_groups(s, g.parent)?;
            s.board.groups.push(g);
        }
        Connect(e) => {
            check_groups(s, e.group)?;
            endpoints(s, &e)?;
            if e.from == e.to
                || s.board
                    .edges
                    .iter()
                    .any(|v| v.from == e.from && v.to == e.to && v.label == e.label)
            {
                return Ok(());
            }
            s.board.edges.push(e);
        }
        Delete(i) => delete(s, i)?,
        Move(i, d) => {
            let m = Motion::plan(s, i)?;
            m.place(s, &s.clone(), d)?;
        }
        SetLock(i, value) => {
            unlocked(s, i, true)?;
            match i {
                Item::Node(id) => nmut(s, id)?.locked = value,
                Item::Edge(id) => emut(s, id)?.locked = value,
                Item::Stroke(id) => smut(s, id)?.locked = value,
                Item::Group(id) => gmut(s, id)?.locked = value,
            }
        }
        SetGroup(i, parent) => {
            unlocked(s, i, false)?;
            check_groups(s, parent)?;
            match i {
                Item::Node(id) => nmut(s, id)?.group = parent,
                Item::Edge(id) => emut(s, id)?.group = parent,
                Item::Stroke(id) => smut(s, id)?.group = parent,
                Item::Group(id) => gmut(s, id)?.parent = parent,
            }
        }
        SetLane(id, lane) => {
            unlocked(s, Item::Node(id), false)?;
            if let Some(l) = lane {
                unlocked(s, Item::Node(l), false)?;
            }
            nmut(s, id)?.lane = lane;
        }
        SetLaneOrientation(id, o) => {
            unlocked(s, Item::Node(id), false)?;
            s.lane_orientation.insert(id, o);
        }
        EditNode(n) => {
            unlocked(s, Item::Node(n.id), false)?;
            let original = nmut(s, n.id)?;
            if (n.group, n.lane, n.locked) != (original.group, original.lane, original.locked) {
                return Err(invalid(
                    "change node ownership or locks with explicit commands",
                ));
            }
            if (n.bounds.x != original.bounds.x || n.bounds.y != original.bounds.y)
                && (original.shape == Shape::Lane || original.group.is_some())
            {
                return Err(invalid(
                    "use Move to translate a group or lane with its contents",
                ));
            }
            *original = n;
        }
        EditEdge(e) => {
            unlocked(s, Item::Edge(e.id), false)?;
            let old = emut(s, e.id)?;
            if old.from != e.from || old.to != e.to {
                endpoints(s, &e)?;
                if e.from == e.to {
                    return Err(invalid("both edited endpoints are identical"));
                }
            }
            if s.board
                .edges
                .iter()
                .any(|v| v.id != e.id && v.from == e.from && v.to == e.to && v.label == e.label)
            {
                return Err(invalid("duplicate edited connection"));
            }
            let original = emut(s, e.id)?;
            if (e.group, e.locked) != (original.group, original.locked) {
                return Err(invalid(
                    "change edge ownership or locks with explicit commands",
                ));
            }
            *original = e;
        }
        SetLabelPosition(id, v) => {
            unlocked(s, Item::Edge(id), false)?;
            s.label_positions.insert(id, v);
        }
        Distribute(ids, axis) => {
            let selected: BTreeSet<_> = ids.iter().copied().collect();
            if selected.len() != ids.len() {
                return Err(invalid("duplicate distribution selection"));
            }
            for &id in &ids {
                unlocked(s, Item::Node(id), false)?;
                let n = nmut(s, id)?;
                if n.group.is_some() || n.shape == Shape::Lane {
                    return Err(invalid(
                        "individual distribution requires ungrouped non-container nodes",
                    ));
                }
            }
            let moves = geometry::distribution(
                s.board.nodes.iter().filter(|n| selected.contains(&n.id)),
                axis,
            )?;
            for (id, d) in moves {
                let n = nmut(s, id)?;
                n.bounds.x += d.x;
                n.bounds.y += d.y;
            }
        }
        Erase { at, radius } => {
            if !point_ok(at) || !radius.is_finite() || radius < 0. {
                return Err(invalid("invalid eraser query"));
            }
            let gone: BTreeSet<_> = s
                .board
                .strokes
                .iter()
                .filter(|v| {
                    let tol = radius + v.width * 0.5;
                    v.points
                        .first()
                        .is_some_and(|&p| geometry::segment_distance(at, p, p) <= tol)
                        || v.points
                            .windows(2)
                            .any(|p| geometry::segment_distance(at, p[0], p[1]) <= tol)
                })
                .filter(|v| unlocked(s, Item::Stroke(v.id), false).is_ok())
                .map(|v| v.id)
                .collect();
            s.board.strokes.retain(|v| !gone.contains(&v.id));
        }
        SetTitle(t) => s.title = t,
        SetView(v) => s.view = v,
    }
    Ok(())
}
fn delete(s: &mut Scene, item: Item) -> io::Result<()> {
    unlocked(s, item, false)?;
    match item {
        Item::Node(id) => {
            let edges: BTreeSet<_> = s
                .board
                .edges
                .iter()
                .filter(|e| e.from.node == id || e.to.node == id)
                .map(|e| e.id)
                .collect();
            for &e in &edges {
                unlocked(s, Item::Edge(e), false)?;
            }
            let parent = s
                .board
                .nodes
                .iter()
                .find(|n| n.id == id)
                .and_then(|n| n.lane);
            for n in &s.board.nodes {
                if n.lane == Some(id) {
                    unlocked(s, Item::Node(n.id), false)?;
                }
            }
            for n in &mut s.board.nodes {
                if n.lane == Some(id) {
                    n.lane = parent;
                }
            }
            s.board.nodes.retain(|n| n.id != id);
            s.board.edges.retain(|e| !edges.contains(&e.id));
            s.label_positions.retain(|key, _| !edges.contains(key));
            s.lane_orientation.remove(&id);
        }
        Item::Edge(id) => {
            s.board.edges.retain(|e| e.id != id);
            s.label_positions.remove(&id);
        }
        Item::Stroke(id) => s.board.strokes.retain(|v| v.id != id),
        Item::Group(id) => {
            let parent = gmut(s, id)?.parent;
            let members: Vec<_> = s
                .board
                .nodes
                .iter()
                .filter(|n| n.group == Some(id))
                .map(|n| Item::Node(n.id))
                .chain(
                    s.board
                        .edges
                        .iter()
                        .filter(|e| e.group == Some(id))
                        .map(|e| Item::Edge(e.id)),
                )
                .chain(
                    s.board
                        .strokes
                        .iter()
                        .filter(|a| a.group == Some(id))
                        .map(|a| Item::Stroke(a.id)),
                )
                .chain(
                    s.board
                        .groups
                        .iter()
                        .filter(|g| g.parent == Some(id))
                        .map(|g| Item::Group(g.id)),
                )
                .collect();
            for m in members {
                apply(s, Command::SetGroup(m, parent))?;
            }
            s.board.groups.retain(|g| g.id != id);
        }
    }
    Ok(())
}
