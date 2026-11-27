use crate::{Ids, Scene, View, invalid, point_ok, rect_ok};
use std::io;
use wenlan_model::{
    board::{Edge, Endpoint, Node, Port, Shape},
    drawing::{Point, Rect},
    id::NodeId,
};

pub fn node(
    ids: &mut Ids,
    shape: Shape,
    label: impl Into<String>,
    bounds: Rect,
) -> io::Result<Node> {
    if !rect_ok(bounds) {
        return Err(invalid("invalid node rectangle"));
    }
    let id = ids.node()?;
    let ports = [(0.5, 0.), (1., 0.5), (0.5, 1.), (0., 0.5)]
        .into_iter()
        .map(|(x, y)| {
            Ok(Port {
                id: ids.port()?,
                anchor: Point { x, y },
            })
        })
        .collect::<io::Result<_>>()?;
    Ok(Node {
        id,
        shape,
        label: label.into(),
        bounds,
        ports,
        lane: None,
        group: None,
        locked: false,
        fill: None,
    })
}
pub fn centered(ids: &mut Ids, shape: Shape, center: Point) -> io::Result<Node> {
    use Shape::*;
    let (w, h, label) = match shape {
        Process => (156., 64., "流程步骤"),
        Decision => (180., 96., "判断"),
        Terminator => (156., 56., "起止"),
        Note => (156., 120., "便签"),
        Text => (156., 48., "文本"),
        Lane => (510., 160., "泳道"),
        Database => (112., 84., "数据库"),
        BpmnTask => (156., 72., "任务"),
        BpmnGateway => (80., 80., "网关"),
        BpmnEvent => (48., 48., "开始"),
        BpmnIntermediateEvent => (48., 48., "中间事件"),
        BpmnEndEvent => (48., 48., "结束"),
        BpmnDataObject => (64., 80., "数据对象"),
    };
    node(
        ids,
        shape,
        label,
        Rect {
            x: (center.x - w * 0.5).round(),
            y: (center.y - h * 0.5).round(),
            width: w,
            height: h,
        },
    )
}
pub fn edge(ids: &mut Ids, from: NodeId, to: NodeId, label: impl Into<String>) -> io::Result<Edge> {
    Ok(Edge {
        id: ids.edge()?,
        from: Endpoint {
            node: from,
            port: None,
        },
        to: Endpoint {
            node: to,
            port: None,
        },
        label: label.into(),
        waypoints: Vec::new(),
        locked: false,
        group: None,
    })
}
/// Logical drawing bounds for navigation, including a margin on all four sides.
pub fn bounds(scene: &Scene) -> Rect {
    let mut x = f64::INFINITY;
    let mut y = f64::INFINITY;
    let mut r = f64::NEG_INFINITY;
    let mut b = f64::NEG_INFINITY;
    let mut include = |p: Point| {
        x = x.min(p.x);
        r = r.max(p.x);
        y = y.min(p.y);
        b = b.max(p.y);
    };
    for n in &scene.board.nodes {
        let a = n.bounds;
        include(Point { x: a.x, y: a.y });
        include(Point {
            x: a.x + a.width,
            y: a.y + a.height,
        });
    }
    for p in scene
        .board
        .strokes
        .iter()
        .flat_map(|s| &s.points)
        .chain(scene.board.edges.iter().flat_map(|e| &e.waypoints))
    {
        include(*p);
    }
    if !x.is_finite() {
        return Rect {
            x: 0.,
            y: 0.,
            width: 640.,
            height: 360.,
        };
    }
    Rect {
        x: x - 24.,
        y: y - 24.,
        width: r - x + 48.,
        height: b - y + 48.,
    }
}
pub fn fit_view(scene: &Scene, width: f64, height: f64) -> io::Result<View> {
    if !point_ok(Point {
        x: width,
        y: height,
    }) || width <= 0.
        || height <= 0.
    {
        return Err(invalid("invalid viewport"));
    }
    let b = bounds(scene);
    let zoom = (width / b.width).min(height / b.height).clamp(0.01, 1.2);
    Ok(View {
        x: (width - b.width * zoom) / 2. - b.x * zoom,
        y: (height - b.height * zoom) / 2. - b.y * zoom,
        zoom,
    })
}
