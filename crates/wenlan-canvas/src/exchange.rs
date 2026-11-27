//! Portable scene interchange. Version 1 is the original YanYe board JSON.
use crate::{LaneOrientation, Scene, View, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
};
use wenlan_model::{
    board::*,
    drawing::{ColorToken, Paint, Point, Rect, Rgba},
    id::*,
};

const MAX_JSON: u64 = 64 << 20;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    title: String,
    view: View,
    nodes: Vec<JsonNode>,
    edges: Vec<JsonEdge>,
    strokes: Vec<JsonStroke>,
    groups: Vec<JsonGroup>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonNode {
    id: String,
    kind: String,
    label: String,
    bounds: [f64; 4],
    ports: Vec<JsonPort>,
    lane: Option<String>,
    group: Option<String>,
    locked: bool,
    fill: Option<String>,
    orientation: Option<LaneOrientation>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonPort {
    id: String,
    anchor: [f64; 2],
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    node: String,
    port: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonEdge {
    id: String,
    from: End,
    to: End,
    label: String,
    waypoints: Vec<[f64; 2]>,
    group: Option<String>,
    locked: bool,
    label_position: Option<f64>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonStroke {
    id: String,
    points: Vec<[f64; 2]>,
    width: f64,
    ink: String,
    group: Option<String>,
    locked: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonGroup {
    id: String,
    parent: Option<String>,
    label: String,
    locked: bool,
}
const SHAPES: &[(Shape, &str)] = &[
    (Shape::Process, "process"),
    (Shape::Decision, "decision"),
    (Shape::Terminator, "terminal"),
    (Shape::Note, "note"),
    (Shape::Text, "text"),
    (Shape::Lane, "lane"),
    (Shape::Database, "database"),
    (Shape::BpmnTask, "bpmn-task"),
    (Shape::BpmnGateway, "bpmn-gateway"),
    (Shape::BpmnEvent, "bpmn-start"),
    (Shape::BpmnIntermediateEvent, "bpmn-intermediate"),
    (Shape::BpmnEndEvent, "bpmn-end"),
    (Shape::BpmnDataObject, "bpmn-data-object"),
];
fn name(shape: Shape) -> io::Result<String> {
    SHAPES
        .iter()
        .find(|(s, _)| *s == shape)
        .map(|(_, v)| v.to_string())
        .ok_or_else(|| invalid("unknown shape"))
}
fn shape(value: &str) -> io::Result<Shape> {
    SHAPES
        .iter()
        .find(|(_, s)| *s == value)
        .map(|(s, _)| *s)
        .ok_or_else(|| invalid(format!("unknown canvas shape {value}")))
}
fn ink(p: Paint) -> String {
    match p {
        Paint::Theme(t) => format!("{t:?}"),
        Paint::Authored(c) => format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a),
    }
}
fn paint(s: &str) -> io::Result<Paint> {
    if let Some(hex) = s.strip_prefix('#')
        && (hex.len() == 6 || hex.len() == 8)
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let n = u32::from_str_radix(hex, 16).map_err(invalid)?;
        let [r, g, b, a] = if hex.len() == 6 {
            ((n << 8) | 255).to_be_bytes()
        } else {
            n.to_be_bytes()
        };
        return Ok(Paint::Authored(Rgba { r, g, b, a }));
    }
    ColorToken::ALL
        .iter()
        .find(|t| format!("{t:?}") == s)
        .map(|t| Paint::Theme(*t))
        .ok_or_else(|| invalid("unknown canvas color token"))
}
fn bits(s: &str) -> io::Result<u128> {
    if s.len() != 32 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid("expected 32 hexadecimal digits in a canvas ID"));
    }
    u128::from_str_radix(s, 16).map_err(invalid)
}
macro_rules! read_id {
    ($name:ident,$ty:ident) => {
        fn $name(s: &str) -> io::Result<$ty> {
            $ty::from_u128(bits(s)?).map_err(invalid)
        }
    };
}
read_id!(node_id, NodeId);
read_id!(edge_id, EdgeId);
read_id!(port_id, PortId);
read_id!(group_id, GroupId);
read_id!(stroke_id, StrokeId);
fn xy(p: Point) -> [f64; 2] {
    [p.x, p.y]
}
fn pt([x, y]: [f64; 2]) -> Point {
    Point { x, y }
}
fn end(e: &Endpoint) -> End {
    End {
        node: e.node.to_string(),
        port: e.port.map(|p| p.to_string()),
    }
}
fn endpoint(e: End) -> io::Result<Endpoint> {
    Ok(Endpoint {
        node: node_id(&e.node)?,
        port: e.port.as_deref().map(port_id).transpose()?,
    })
}
impl File {
    fn from_scene(scene: &Scene) -> io::Result<Self> {
        scene.validate()?;
        let b = &scene.board;
        let mut nodes = Vec::with_capacity(b.nodes.len());
        for n in &b.nodes {
            let r = n.bounds;
            nodes.push(JsonNode {
                id: n.id.to_string(),
                kind: name(n.shape)?,
                label: n.label.clone(),
                bounds: [r.x, r.y, r.width, r.height],
                ports: n
                    .ports
                    .iter()
                    .map(|p| JsonPort {
                        id: p.id.to_string(),
                        anchor: xy(p.anchor),
                    })
                    .collect(),
                lane: n.lane.map(|i| i.to_string()),
                group: n.group.map(|i| i.to_string()),
                locked: n.locked,
                fill: n.fill.map(ink),
                orientation: scene.lane_orientation.get(&n.id).copied(),
            });
        }
        let edges = b
            .edges
            .iter()
            .map(|e| JsonEdge {
                id: e.id.to_string(),
                from: end(&e.from),
                to: end(&e.to),
                label: e.label.clone(),
                waypoints: e.waypoints.iter().copied().map(xy).collect(),
                group: e.group.map(|i| i.to_string()),
                locked: e.locked,
                label_position: scene.label_positions.get(&e.id).copied(),
            })
            .collect();
        let strokes = b
            .strokes
            .iter()
            .map(|s| JsonStroke {
                id: s.id.to_string(),
                points: s.points.iter().copied().map(xy).collect(),
                width: s.width,
                ink: ink(s.ink),
                group: s.group.map(|i| i.to_string()),
                locked: s.locked,
            })
            .collect();
        let groups = b
            .groups
            .iter()
            .map(|g| JsonGroup {
                id: g.id.to_string(),
                parent: g.parent.map(|i| i.to_string()),
                label: g.label.clone(),
                locked: g.locked,
            })
            .collect();
        Ok(Self {
            version: 2,
            title: scene.title.clone(),
            view: scene.view,
            nodes,
            edges,
            strokes,
            groups,
        })
    }
    fn scene(self) -> io::Result<Scene> {
        let mut s = Scene {
            title: self.title,
            view: self.view,
            ..Default::default()
        };
        for n in self.nodes {
            let id = node_id(&n.id)?;
            let [x, y, width, height] = n.bounds;
            if let Some(orientation) = n.orientation {
                s.lane_orientation.insert(id, orientation);
            }
            s.board.nodes.push(Node {
                id,
                shape: shape(&n.kind)?,
                label: n.label,
                bounds: Rect {
                    x,
                    y,
                    width,
                    height,
                },
                ports: n
                    .ports
                    .into_iter()
                    .map(|p| {
                        Ok(Port {
                            id: port_id(&p.id)?,
                            anchor: pt(p.anchor),
                        })
                    })
                    .collect::<io::Result<_>>()?,
                lane: n.lane.as_deref().map(node_id).transpose()?,
                group: n.group.as_deref().map(group_id).transpose()?,
                locked: n.locked,
                fill: n.fill.as_deref().map(paint).transpose()?,
            });
        }
        for e in self.edges {
            let id = edge_id(&e.id)?;
            if let Some(f) = e.label_position {
                s.label_positions.insert(id, f);
            }
            s.board.edges.push(Edge {
                id,
                from: endpoint(e.from)?,
                to: endpoint(e.to)?,
                label: e.label,
                waypoints: e.waypoints.into_iter().map(pt).collect(),
                group: e.group.as_deref().map(group_id).transpose()?,
                locked: e.locked,
            });
        }
        for a in self.strokes {
            s.board.strokes.push(Stroke {
                id: stroke_id(&a.id)?,
                points: a.points.into_iter().map(pt).collect(),
                width: a.width,
                ink: paint(&a.ink)?,
                group: a.group.as_deref().map(group_id).transpose()?,
                locked: a.locked,
            });
        }
        for g in self.groups {
            s.board.groups.push(Group {
                id: group_id(&g.id)?,
                label: g.label,
                parent: g.parent.as_deref().map(group_id).transpose()?,
                locked: g.locked,
            });
        }
        s.validate()?;
        Ok(s)
    }
}
pub fn write_json(scene: &Scene, w: impl Write) -> io::Result<()> {
    let dto = File::from_scene(scene)?;
    // Check the same bound as the reader before writing to a caller's destination.
    struct Size(u64);
    impl Write for Size {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0 = self.0.saturating_add(buf.len() as u64);
            if self.0 > MAX_JSON {
                return Err(invalid("canvas JSON exceeds output limit"));
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Size(0), &dto).map_err(io::Error::from)?;
    serde_json::to_writer(w, &dto).map_err(io::Error::from)
}
pub fn read_json(r: impl Read) -> io::Result<Scene> {
    let mut bytes = Vec::new();
    r.take(MAX_JSON + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_JSON {
        return Err(invalid("canvas JSON exceeds input limit"));
    }
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    match serde_json::from_slice::<Header>(&bytes)
        .map_err(invalid)?
        .version
    {
        1 => serde_json::from_slice::<Legacy>(&bytes)
            .map_err(invalid)?
            .scene(),
        2 => serde_json::from_slice::<File>(&bytes)
            .map_err(invalid)?
            .scene(),
        v => Err(invalid(format!("unsupported canvas JSON version {v}"))),
    }
}
#[derive(Deserialize)]
struct Legacy {
    nodes: Vec<LegacyNode>,
    edges: Vec<LegacyEdge>,
    strokes: Vec<LegacyStroke>,
    view: View,
}
#[derive(Deserialize)]
struct LegacyNode {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    label: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    fill: String,
}
#[derive(Deserialize)]
struct LegacyEdge {
    id: String,
    from: String,
    to: String,
    label: String,
}
#[derive(Deserialize)]
struct LegacyStroke {
    id: String,
    points: Vec<[f64; 2]>,
}
fn legacy_id(s: &str) -> io::Result<uuid::Uuid> {
    if s.is_empty() || s.encode_utf16().count() > 80 {
        return Err(invalid("invalid legacy canvas ID"));
    }
    Ok(uuid::Uuid::parse_str(s).unwrap_or_else(|_| {
        uuid::Uuid::new_v5(
            &uuid::Uuid::from_u128(0x3a838011_77c7_5da3_8284_e4b2878addd0),
            s.as_bytes(),
        )
    }))
}
impl Legacy {
    fn scene(self) -> io::Result<Scene> {
        if self.view.zoom > 4. {
            return Err(invalid("invalid legacy zoom"));
        }
        let mut s = Scene {
            view: self.view,
            ..Default::default()
        };
        let mut ids = BTreeMap::new();
        for n in self.nodes {
            let key = legacy_id(&n.id)?;
            let id = NodeId::from_u128(key.as_u128()).map_err(invalid)?;
            ids.insert(n.id, id);
            let shape = shape(&n.kind)?;
            if !SHAPES[..6].iter().any(|(v, _)| *v == shape)
                || n.w < 32.
                || n.h < 24.
                || n.label.encode_utf16().count() > 4096
                || !["#ffffff", "#f7f6f3", "#fbf1c9", "#e5eff7", "#e6f1e8"]
                    .contains(&n.fill.as_str())
            {
                return Err(invalid("invalid legacy node"));
            }
            let mut ports = vec![];
            for (side, [x, y]) in [[0.5, 0.], [1., 0.5], [0.5, 1.], [0., 0.5]]
                .into_iter()
                .enumerate()
            {
                ports.push(Port {
                    id: PortId::from_u128(uuid::Uuid::new_v5(&key, &[side as u8]).as_u128())
                        .map_err(invalid)?,
                    anchor: Point { x, y },
                });
            }
            s.board.nodes.push(Node {
                id,
                shape,
                label: n.label,
                bounds: Rect {
                    x: n.x,
                    y: n.y,
                    width: n.w,
                    height: n.h,
                },
                ports,
                fill: Some(paint(&n.fill)?),
                locked: false,
                group: None,
                lane: None,
            });
        }
        let lanes: Vec<_> = s
            .board
            .nodes
            .iter()
            .filter(|n| n.shape == Shape::Lane)
            .map(|n| (n.id, n.bounds))
            .collect();
        for n in &mut s.board.nodes {
            if n.shape != Shape::Lane {
                let r = n.bounds;
                let (x, y) = (r.x + r.width / 2., r.y + r.height / 2.);
                n.lane = lanes
                    .iter()
                    .find(|(_, r)| {
                        x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height
                    })
                    .map(|(id, _)| *id);
            }
        }
        for e in self.edges {
            if e.label.encode_utf16().count() > 4096 {
                return Err(invalid("invalid legacy edge label"));
            }
            let node = |id: &str| {
                ids.get(id)
                    .copied()
                    .map(|node| Endpoint { node, port: None })
                    .ok_or_else(|| invalid("unknown legacy endpoint"))
            };
            s.board.edges.push(Edge {
                id: EdgeId::from_u128(legacy_id(&e.id)?.as_u128()).map_err(invalid)?,
                from: node(&e.from)?,
                to: node(&e.to)?,
                label: e.label,
                waypoints: vec![],
                group: None,
                locked: false,
            });
        }
        for a in self.strokes {
            s.board.strokes.push(Stroke {
                id: StrokeId::from_u128(legacy_id(&a.id)?.as_u128()).map_err(invalid)?,
                points: a.points.into_iter().map(pt).collect(),
                width: 2.,
                ink: Paint::Theme(ColorToken::Text),
                group: None,
                locked: false,
            });
        }
        s.validate()?;
        Ok(s)
    }
}
