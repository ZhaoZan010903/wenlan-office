use crate::{Ids, invalid, point_ok};
use std::io;
use wenlan_model::{
    board::{Endpoint, Node, Port},
    drawing::Point,
    id::PortId,
};

pub fn custom(ids: &mut Ids, anchor: Point) -> io::Result<Port> {
    if !(0.0..=1.0).contains(&anchor.x) || !(0.0..=1.0).contains(&anchor.y) {
        return Err(invalid("port is outside the node unit rectangle"));
    }
    Ok(Port {
        id: ids.port()?,
        anchor,
    })
}
pub fn position(node: &Node, port: PortId) -> io::Result<Point> {
    let p = node
        .ports
        .iter()
        .find(|p| p.id == port)
        .ok_or_else(|| invalid("unknown port on node"))?;
    Ok(Point {
        x: node.bounds.x + node.bounds.width * p.anchor.x,
        y: node.bounds.y + node.bounds.height * p.anchor.y,
    })
}
#[derive(Debug, Clone, PartialEq)]
pub struct Snap {
    pub endpoint: Endpoint,
    pub position: Point,
    pub distance: f64,
}
/// Supply the nodes returned by a spatial query around the pointer. Ties are stable across R-tree order.
pub fn nearest<'a>(
    nodes: impl IntoIterator<Item = &'a Node>,
    cursor: Point,
    radius: f64,
) -> io::Result<Option<Snap>> {
    if !point_ok(cursor) || !radius.is_finite() || radius < 0. {
        return Err(invalid("invalid port snap radius or point"));
    }
    let mut best: Option<Snap> = None;
    for node in nodes {
        for port in &node.ports {
            let p = Point {
                x: node.bounds.x + node.bounds.width * port.anchor.x,
                y: node.bounds.y + node.bounds.height * port.anchor.y,
            };
            let distance = (p.x - cursor.x).hypot(p.y - cursor.y);
            let endpoint = Endpoint {
                node: node.id,
                port: Some(port.id),
            };
            if distance <= radius
                && best.as_ref().is_none_or(|b| {
                    distance < b.distance
                        || (distance == b.distance
                            && (endpoint.node, endpoint.port) < (b.endpoint.node, b.endpoint.port))
                })
            {
                best = Some(Snap {
                    endpoint,
                    position: p,
                    distance,
                });
            }
        }
    }
    Ok(best)
}
