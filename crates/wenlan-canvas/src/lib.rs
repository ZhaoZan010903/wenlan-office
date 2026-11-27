//! Offline diagram editing. Scene coordinates are logical document units.
pub mod exchange;
pub mod mermaid;
pub mod ports;
pub mod render;
pub mod router;
pub mod shapes;
pub mod spatial;
pub mod templates;
pub mod tools;

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};
use wenlan_model::{
    Validate,
    board::{Board, Shape},
    drawing::{Point, Rect},
    id::*,
};

pub(crate) fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneOrientation {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}
impl Default for View {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            zoom: 1.,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub board: Board,
    pub title: String,
    pub lane_orientation: BTreeMap<NodeId, LaneOrientation>,
    /// Fraction of the length of the actual routed polyline, from its source.
    pub label_positions: BTreeMap<EdgeId, f64>,
    pub view: View,
}
pub(crate) fn coordinate(n: f64) -> bool {
    n.is_finite() && n.abs() <= 100_000_000.
}
pub(crate) fn point_ok(p: Point) -> bool {
    coordinate(p.x) && coordinate(p.y)
}
pub(crate) fn rect_ok(r: Rect) -> bool {
    r.width > 0.
        && r.height > 0.
        && [r.x, r.y, r.x + r.width, r.y + r.height]
            .into_iter()
            .all(coordinate)
}
impl Scene {
    pub fn validate(&self) -> io::Result<()> {
        self.board.validate().map_err(invalid)?;
        let text_ok = |s: &str| s.len() <= 65536 && !s.contains('\0');
        if !text_ok(&self.title)
            || !coordinate(self.view.x)
            || !coordinate(self.view.y)
            || !self.view.zoom.is_finite()
            || self.view.zoom <= 0.
            || self.view.zoom > 256.
        {
            return Err(invalid("invalid canvas title or view"));
        }
        if self
            .board
            .nodes
            .iter()
            .any(|n| !rect_ok(n.bounds) || !text_ok(&n.label))
            || self
                .board
                .edges
                .iter()
                .any(|e| !text_ok(&e.label) || e.waypoints.iter().any(|&p| !point_ok(p)))
            || self
                .board
                .strokes
                .iter()
                .any(|s| s.width > 1_000_000. || s.points.iter().any(|&p| !point_ok(p)))
            || self.board.groups.iter().any(|g| !text_ok(&g.label))
        {
            return Err(invalid("invalid canvas object bounds or text"));
        }
        let lanes: std::collections::BTreeSet<_> = self
            .board
            .nodes
            .iter()
            .filter(|n| n.shape == Shape::Lane)
            .map(|n| n.id)
            .collect();
        let edges: std::collections::BTreeSet<_> = self.board.edges.iter().map(|e| e.id).collect();
        if !self.lane_orientation.keys().all(|id| lanes.contains(id))
            || !self
                .label_positions
                .iter()
                .all(|(id, v)| edges.contains(id) && (0.0..=1.0).contains(v))
        {
            return Err(invalid("invalid lane orientation or edge label anchor"));
        }
        Ok(())
    }
}

/// Random UUIDs for authored objects. A caller-supplied namespace is also
/// available for deterministic imports/tests. Never clone or rewind an allocator on undo.
pub struct Ids {
    namespace: Option<u64>,
    next: u64,
}
impl Default for Ids {
    fn default() -> Self {
        Self {
            namespace: None,
            next: 0,
        }
    }
}
impl Ids {
    pub fn new(namespace: u64) -> io::Result<Self> {
        if namespace == 0 {
            return Err(invalid("ID namespace cannot be zero"));
        }
        Ok(Self {
            namespace: Some(namespace),
            next: 0,
        })
    }
    fn take(&mut self) -> io::Result<u128> {
        if let Some(ns) = self.namespace {
            self.next = self
                .next
                .checked_add(1)
                .ok_or_else(|| invalid("exhausted canvas ID namespace"))?;
            Ok((u128::from(ns) << 64) | u128::from(self.next))
        } else {
            Ok(uuid::Uuid::new_v4().as_u128())
        }
    }
}
macro_rules! ids{($($method:ident:$ty:ident),+)=>{impl Ids{$(pub fn $method(&mut self)->io::Result<$ty>{$ty::from_u128(self.take()?).map_err(invalid)})+}};}
ids!(node:NodeId,edge:EdgeId,port:PortId,group:GroupId,stroke:StrokeId);
