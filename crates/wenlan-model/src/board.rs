//! Editable canvas entities. Edges, groups and lanes retain identity across reordering.
use crate::drawing::{Paint, Point, Rect};
use crate::id::{EdgeId, GroupId, NodeId, PortId, StrokeId};
use crate::{ModelError, Validate, validate_forest};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Process,
    Decision,
    Terminator,
    Database,
    Note,
    Text,
    Lane,
    BpmnTask,
    BpmnEvent,
    BpmnGateway,
    BpmnIntermediateEvent,
    BpmnEndEvent,
    BpmnDataObject,
}
wire_enum!(Shape { Process=0, Decision=1, Terminator=2, Database=3, Note=4, Text=5, Lane=6,
    BpmnTask=7, BpmnEvent=8, BpmnGateway=9, BpmnIntermediateEvent=10, BpmnEndEvent=11,
    BpmnDataObject=12 });

#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    pub id: PortId,
    /// Position in the node's unit rectangle.
    pub anchor: Point,
}
wire_struct!(Port { id, anchor });

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub shape: Shape,
    pub label: String,
    pub bounds: Rect,
    pub ports: Vec<Port>,
    pub lane: Option<NodeId>,
    pub group: Option<GroupId>,
    pub locked: bool,
    pub fill: Option<Paint>,
}
wire_struct!(Node {
    id,
    shape,
    label,
    bounds,
    ports,
    lane,
    group,
    locked,
    fill
});

#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    pub node: NodeId,
    /// An absent port attaches to the boundary chosen by the router.
    pub port: Option<PortId>,
}
wire_struct!(Endpoint { node, port });

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub id: EdgeId,
    pub from: Endpoint,
    pub to: Endpoint,
    pub label: String,
    /// Authored route constraints, in document coordinates.
    pub waypoints: Vec<Point>,
    pub group: Option<GroupId>,
    pub locked: bool,
}
wire_struct!(Edge {
    id,
    from,
    to,
    label,
    waypoints,
    group,
    locked
});

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub id: StrokeId,
    pub points: Vec<Point>,
    pub width: f64,
    pub ink: Paint,
    pub group: Option<GroupId>,
    pub locked: bool,
}
wire_struct!(Stroke {
    id,
    points,
    width,
    ink,
    group,
    locked
});

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: GroupId,
    pub parent: Option<GroupId>,
    pub label: String,
    pub locked: bool,
}
wire_struct!(Group {
    id,
    parent,
    label,
    locked
});

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub strokes: Vec<Stroke>,
    pub groups: Vec<Group>,
}
wire_struct!(Board {
    nodes,
    edges,
    strokes,
    groups
});

impl Board {
    pub(crate) fn entity_ids(&self) -> Vec<u128> {
        self.nodes
            .iter()
            .map(|n| n.id.get())
            .chain(
                self.nodes
                    .iter()
                    .flat_map(|n| n.ports.iter().map(|p| p.id.get())),
            )
            .chain(self.edges.iter().map(|e| e.id.get()))
            .chain(self.strokes.iter().map(|s| s.id.get()))
            .chain(self.groups.iter().map(|g| g.id.get()))
            .collect()
    }
}

impl Validate for Board {
    fn validate(&self) -> Result<(), ModelError> {
        let mut seen = BTreeSet::new();
        if self.entity_ids().into_iter().any(|id| !seen.insert(id)) {
            return Err(ModelError::new("duplicate canvas entity ID"));
        }
        validate_forest(self.groups.iter().map(|g| (g.id, g.parent)))?;
        validate_forest(self.nodes.iter().map(|n| (n.id, n.lane)))?;
        let groups: BTreeSet<_> = self.groups.iter().map(|g| g.id).collect();
        let used_groups = self
            .nodes
            .iter()
            .filter_map(|n| n.group)
            .chain(self.edges.iter().filter_map(|e| e.group))
            .chain(self.strokes.iter().filter_map(|s| s.group));
        if used_groups.into_iter().any(|id| !groups.contains(&id)) {
            return Err(ModelError::new("missing canvas group"));
        }
        let nodes: BTreeMap<_, _> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut ports = BTreeMap::new();
        for node in &self.nodes {
            node.bounds.validate()?;
            if node.bounds.width <= 0.0 || node.bounds.height <= 0.0 {
                return Err(ModelError::new(
                    "canvas node requires positive width and height",
                ));
            }
            if node.lane.is_some_and(|id| nodes[&id].shape != Shape::Lane) {
                return Err(ModelError::new("node parent must be a lane"));
            }
            for port in &node.ports {
                if !(0.0..=1.0).contains(&port.anchor.x) || !(0.0..=1.0).contains(&port.anchor.y) {
                    return Err(ModelError::new("port must lie in unit bounds"));
                }
                ports.insert(port.id, node.id);
            }
        }
        for edge in &self.edges {
            for end in [&edge.from, &edge.to] {
                if !nodes.contains_key(&end.node)
                    || end.port.is_some_and(|id| ports.get(&id) != Some(&end.node))
                {
                    return Err(ModelError::new(
                        "edge endpoint or its port does not belong to the node",
                    ));
                }
            }
            for point in &edge.waypoints {
                point.validate()?;
            }
        }
        for stroke in &self.strokes {
            if stroke.points.is_empty() || !stroke.width.is_finite() || stroke.width <= 0.0 {
                return Err(ModelError::new(
                    "stroke needs points and positive finite width",
                ));
            }
            for point in &stroke.points {
                point.validate()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode};

    fn node(n: u128, shape: Shape) -> Node {
        Node {
            id: NodeId::from_u128(n).unwrap(),
            shape,
            label: "审批".into(),
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 20.0,
            },
            ports: vec![],
            lane: None,
            group: None,
            locked: false,
            fill: None,
        }
    }
    #[test]
    fn bpmn_event_and_data_tags_append_to_the_original_wire_format() {
        for (index, shape) in [
            Shape::BpmnEvent,
            Shape::BpmnGateway,
            Shape::BpmnIntermediateEvent,
            Shape::BpmnEndEvent,
            Shape::BpmnDataObject,
        ]
        .into_iter()
        .enumerate()
        {
            let before = Board {
                nodes: vec![node(index as u128 + 1, shape)],
                ..Default::default()
            };
            let mut data = vec![];
            encode(&before, &mut data).unwrap();
            assert_eq!(decode::<Board>(&data[..]).unwrap(), before);
        }
    }
    #[test]
    fn ports_lanes_and_groups_round_trip_and_wrong_owner_fails() {
        let group = GroupId::from_u128(77).unwrap();
        let mut lane = node(1, Shape::Lane);
        let mut child = node(2, Shape::BpmnTask);
        child.lane = Some(lane.id);
        child.group = Some(group);
        let port = PortId::from_u128(3).unwrap();
        child.ports.push(Port {
            id: port,
            anchor: Point { x: 1.0, y: 0.5 },
        });
        lane.locked = true;
        let edge = Edge {
            id: EdgeId::from_u128(4).unwrap(),
            from: Endpoint {
                node: child.id,
                port: Some(port),
            },
            to: Endpoint {
                node: lane.id,
                port: None,
            },
            label: "完成".into(),
            waypoints: vec![],
            group: None,
            locked: false,
        };
        let mut board = Board {
            nodes: vec![lane, child],
            edges: vec![edge],
            groups: vec![Group {
                id: group,
                parent: None,
                label: "业务".into(),
                locked: true,
            }],
            strokes: vec![],
        };
        let mut output = vec![];
        encode(&board, &mut output).unwrap();
        assert_eq!(decode::<Board>(&output[..]).unwrap(), board);
        board.edges[0].to.port = Some(port);
        assert!(board.validate().is_err());
        board.edges[0].to.port = None;
        board.groups[0].parent = Some(group);
        assert!(board.validate().is_err());
    }

    #[test]
    fn invalid_port_geometry_and_colliding_ids_are_rejected() {
        let mut a = node(4, Shape::Database);
        a.ports.push(Port {
            id: PortId::from_u128(5).unwrap(),
            anchor: Point {
                x: f64::NAN,
                y: 1.0,
            },
        });
        let mut board = Board {
            nodes: vec![a],
            ..Default::default()
        };
        assert!(board.validate().is_err());
        board.nodes[0].ports[0].anchor.x = 1.0;
        board.nodes[0].ports[0].id = PortId::from_u128(4).unwrap();
        assert!(board.validate().is_err());
    }
}
