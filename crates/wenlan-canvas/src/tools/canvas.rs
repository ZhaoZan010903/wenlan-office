use super::*;
use crate::{
    Ids, ports,
    router::RouteOptions,
    templates::{self, Template},
};

/// Editing entry point for a viewport. Published geometry, history and the
/// spatial/routing index always describe the same committed scene.
pub struct Canvas {
    editor: Editor,
    routes: RoutingIndex,
}
impl Canvas {
    pub fn new(scene: Scene, options: RouteOptions) -> io::Result<Self> {
        let editor = Editor::new(scene)?;
        let routes = RoutingIndex::build(&editor.scene.board, options)?;
        Ok(Self { editor, routes })
    }
    pub fn scene(&self) -> &Scene {
        self.editor.scene()
    }
    pub fn routes(&self) -> &RoutingIndex {
        &self.routes
    }
    pub fn history_depth(&self) -> (usize, usize) {
        self.editor.history_depth()
    }
    pub fn transact(&mut self, commands: impl IntoIterator<Item = Command>) -> io::Result<bool> {
        let next = self.editor.prepare(commands)?;
        if self.scene() == &next {
            return Ok(false);
        }
        let index = RoutingIndex::build(&next.board, self.routes.options())?;
        self.editor.commit(next);
        self.routes = index;
        Ok(true)
    }
    pub fn insert_template(&mut self, ids: &mut Ids, kind: Template) -> io::Result<Vec<NodeId>> {
        let (cmd, nodes) = templates::commands(self.scene(), ids, kind)?;
        self.transact(cmd)?;
        Ok(nodes)
    }
    pub fn drag(&mut self, item: Item) -> io::Result<Drag<'_>> {
        self.editor.drag(&mut self.routes, item)
    }
    pub fn undo(&mut self) -> io::Result<bool> {
        self.travel(false)
    }
    pub fn redo(&mut self) -> io::Result<bool> {
        self.travel(true)
    }
    fn travel(&mut self, forward: bool) -> io::Result<bool> {
        let stack = if forward {
            &self.editor.redo
        } else {
            &self.editor.undo
        };
        let Some(frame) = stack.last() else {
            return Ok(false);
        };
        let mut next = self.scene().clone();
        frame.apply(&mut next, forward);
        let index = RoutingIndex::build(&next.board, self.routes.options())?;
        if forward {
            self.editor.redo();
        } else {
            self.editor.undo();
        }
        self.routes = index;
        Ok(true)
    }
    pub fn snap_port(&self, at: Point, radius: f64) -> io::Result<Option<ports::Snap>> {
        if !point_ok(at) || !radius.is_finite() || radius < 0. {
            return Err(invalid("invalid port search"));
        }
        let (left, top) = ((at.x - radius).max(-1e8), (at.y - radius).max(-1e8));
        let r = Rect {
            x: left,
            y: top,
            width: (at.x + radius).min(1e8) - left,
            height: (at.y + radius).min(1e8) - top,
        };
        let candidates = self
            .routes
            .spatial()
            .node_boxes(r)
            .filter_map(|id| self.routes.node(&self.scene().board, id));
        ports::nearest(candidates, at, radius)
    }
}
