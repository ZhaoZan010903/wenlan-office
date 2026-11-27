use std::io;
use wenlan_canvas::{
    router::{RouteMode, RouteOptions, RouteStatus, RoutingIndex},
    spatial::{ObjectKey, SpatialIndex},
};
use wenlan_model::{
    board::{Board, Edge, Endpoint, Node, Port, Shape, Stroke},
    drawing::{ColorToken, Paint, Point, Rect},
    id::{EdgeId, NodeId, PortId, StrokeId},
};

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}
fn ni(i: u128) -> NodeId {
    NodeId::from_u128(i).unwrap()
}
fn ei(i: u128) -> EdgeId {
    EdgeId::from_u128(i).unwrap()
}
fn node(i: u128, x: f64, y: f64) -> Node {
    Node {
        id: ni(i),
        shape: Shape::Process,
        label: "".into(),
        bounds: r(x, y, 40., 40.),
        ports: vec![],
        lane: None,
        group: None,
        locked: false,
        fill: None,
    }
}
fn edge(i: u128, a: u128, b: u128) -> Edge {
    Edge {
        id: ei(i),
        from: Endpoint {
            node: ni(a),
            port: None,
        },
        to: Endpoint {
            node: ni(b),
            port: None,
        },
        waypoints: vec![],
        group: None,
        locked: false,
        label: "审阅".into(),
    }
}
fn inside_segment(pair: &[Point], rect: Rect) -> bool {
    let (a, b) = (pair[0], pair[1]);
    if a.x == b.x {
        a.x > rect.x
            && a.x < rect.x + rect.width
            && a.y.min(b.y) < rect.y + rect.height
            && a.y.max(b.y) > rect.y
    } else {
        a.y > rect.y
            && a.y < rect.y + rect.height
            && a.x.min(b.x) < rect.x + rect.width
            && a.x.max(b.x) > rect.x
    }
}
#[test]
fn obstacle_clearance_custom_port_mandatory_waypoint_and_labels() -> io::Result<()> {
    let mut b = Board::default();
    let mut a = node(1, 0., 0.);
    let port = PortId::from_u128(32).unwrap();
    a.ports.push(Port {
        id: port,
        anchor: p(1., 0.25),
    });
    b.nodes = vec![a, node(2, 240., 0.), node(3, 110., -10.)];
    let mut link = edge(100, 1, 2);
    link.from.port = Some(port);
    link.waypoints = vec![p(180., 50.), p(200., 50.)];
    b.edges.push(link);
    let original = b.clone();
    let idx = RoutingIndex::build(&b, Default::default())?;
    let route = idx.route(ei(100)).unwrap();
    assert_eq!(route.status, RouteStatus::Clear);
    assert_eq!(route.points.first(), Some(&p(40., 10.)));
    assert_eq!(route.points.last(), Some(&p(240., 20.)));
    for wp in &b.edges[0].waypoints {
        assert!(route.points.contains(wp));
    }
    let padded = r(100., -20., 60., 60.);
    for seg in route.points.windows(2) {
        assert!(seg[0].x == seg[1].x || seg[0].y == seg[1].y);
        assert!(!inside_segment(seg, padded), "{seg:?}");
    }
    assert_eq!(route.label_at(0.), route.points[0]);
    assert_eq!(route.label_at(1.), *route.points.last().unwrap());
    assert!(
        idx.spatial()
            .hit(route.label_at(0.37), 0.01)
            .contains(&ObjectKey::Edge(ei(100)))
    );
    assert_eq!(b, original);
    Ok(())
}
#[test]
fn moved_obstacle_invalidates_previously_unrelated_edge_and_final_recovers_short_route()
-> io::Result<()> {
    let mut b = Board {
        nodes: vec![
            node(1, 0., 0.),
            node(2, 220., 0.),
            node(3, 100., 120.),
            node(4, 0., 320.),
            node(5, 220., 320.),
        ],
        edges: vec![edge(100, 1, 2), edge(101, 4, 5)],
        ..Default::default()
    };
    let mut idx = RoutingIndex::build(&b, Default::default())?;
    let before = idx.route(ei(100)).unwrap().clone();
    let other = idx.route(ei(101)).unwrap().clone();
    b.nodes[2].bounds.y = 0.;
    let report = idx.update_moved(&b, &[ni(3)], RouteMode::Preview)?;
    assert_eq!(report.rerouted, vec![ei(100)]);
    let after = idx.route(ei(100)).unwrap();
    assert_ne!(before.label_at(0.5), after.label_at(0.5));
    assert_eq!(other, *idx.route(ei(101)).unwrap());
    b.nodes[2].bounds.y = 120.;
    idx.update_moved(&b, &[ni(3)], RouteMode::Preview)?;
    let final_drag = idx.update_moved(&b, &[], RouteMode::Final)?;
    assert_eq!(final_drag.rerouted, vec![ei(100)]);
    assert_eq!(before, *idx.route(ei(100)).unwrap());
    Ok(())
}
#[test]
fn crossing_cost_can_choose_a_longer_uncrossed_route() -> io::Result<()> {
    let mut b = Board {
        nodes: vec![
            node(1, 120., 0.),
            node(2, 120., 180.),
            node(3, 0., 90.),
            node(4, 280., 90.),
        ],
        edges: vec![edge(50, 1, 2), edge(51, 3, 4)],
        ..Default::default()
    };
    let free = RoutingIndex::build(
        &b,
        RouteOptions {
            crossing_cost: 0.,
            ..Default::default()
        },
    )?;
    assert!(
        free.route(ei(51))
            .unwrap()
            .points
            .iter()
            .all(|p| p.y == 110.)
    );
    let penalized = RoutingIndex::build(
        &b,
        RouteOptions {
            crossing_cost: 400.,
            ..Default::default()
        },
    )?;
    let path = penalized.route(ei(51)).unwrap();
    assert_eq!(path.status, RouteStatus::Clear);
    assert!(path.points.iter().any(|p| p.y != 110.), "{:?}", path.points);
    for pair in path.points.windows(2) {
        assert!(!inside_segment(pair, r(139.999, 40.001, 0.002, 139.998)));
    }
    // User waypoint intentionally placed inside an unrelated obstruction.
    b.edges[1].waypoints = vec![p(130., 12.)];
    let bad = RoutingIndex::build(&b, Default::default())?;
    let path = bad.route(ei(51)).unwrap();
    assert_eq!(path.status, RouteStatus::NeedsAdjustment);
    assert!(path.points.contains(&p(130., 12.)));
    assert_eq!(path.points.first(), Some(&p(40., 110.)));
    assert_eq!(path.points.last(), Some(&p(280., 110.)));
    Ok(())
}
#[test]
fn crowded_terminals_keep_their_authored_attachment_and_editable_orthogonal_fallback()
-> io::Result<()> {
    let b = Board {
        nodes: vec![node(1, 0., 0.), node(2, 44., 0.)],
        edges: vec![edge(70, 1, 2)],
        ..Default::default()
    };
    let idx = RoutingIndex::build(&b, Default::default())?;
    let route = idx.route(ei(70)).unwrap();
    assert_eq!(route.status, RouteStatus::NeedsAdjustment);
    assert_eq!(route.points.first(), Some(&p(40., 20.)));
    assert_eq!(route.points.last(), Some(&p(44., 20.)));
    Ok(())
}
#[test]
fn rtree_handles_corners_distant_and_diagonal_ink_crossing_and_containment() -> io::Result<()> {
    let mut d = node(1, 0., 0.);
    d.shape = Shape::Decision;
    let ink = StrokeId::from_u128(44).unwrap();
    let b = Board {
        nodes: vec![d],
        strokes: vec![Stroke {
            id: ink,
            points: vec![p(-150., -150.), p(150., 150.), p(160., 150.)],
            width: 4.,
            ink: Paint::Theme(ColorToken::Primary),
            group: None,
            locked: false,
        }],
        ..Default::default()
    };
    let index = SpatialIndex::build(&b)?;
    assert!(!index.hit(p(1., 1.), 0.).contains(&ObjectKey::Node(ni(1))));
    assert!(index.hit(p(20., 20.), 0.).contains(&ObjectKey::Node(ni(1))));
    assert!(
        !index
            .hit(p(100., -100.), 1.)
            .contains(&ObjectKey::Stroke(ink))
    );
    assert_eq!(
        index.viewport(r(-40., -40., 4., 4.)),
        vec![ObjectKey::Stroke(ink)]
    );
    assert!(index.select(r(-40., -40., 4., 4.), true).is_empty());
    assert_eq!(
        index.select(r(-155., -155., 320., 320.), true),
        vec![ObjectKey::Node(ni(1)), ObjectKey::Stroke(ink)]
    );
    assert!(index.viewport(r(f64::NAN, 0., 1., 1.)).is_empty());
    Ok(())
}

#[test]
fn moved_strokes_rebound_ports_and_manual_bends_refresh_their_exact_spatial_entries()
-> io::Result<()> {
    let stroke = StrokeId::from_u128(40).unwrap();
    let mut board = Board {
        nodes: vec![node(1, 0., 0.), node(2, 150., 0.), node(3, 300., 100.)],
        edges: vec![edge(70, 1, 2)],
        strokes: vec![Stroke {
            id: stroke,
            points: vec![p(5., 5.)],
            width: 4.,
            ink: Paint::Theme(ColorToken::Primary),
            group: None,
            locked: false,
        }],
        ..Default::default()
    };
    let mut index = RoutingIndex::build(&board, Default::default())?;
    board.strokes[0].points = vec![p(200., 200.)];
    board.edges[0].to.node = ni(3);
    board.edges[0].waypoints = vec![p(105., 80.)];
    index.update_authored(&board, &[ei(70)], &[stroke], RouteMode::Final)?;
    assert!(
        !index
            .spatial()
            .hit(p(5., 5.), 0.)
            .contains(&ObjectKey::Stroke(stroke))
    );
    assert!(
        index
            .spatial()
            .hit(p(200., 200.), 0.)
            .contains(&ObjectKey::Stroke(stroke))
    );
    assert!(
        index
            .spatial()
            .hit(p(105., 80.), 0.)
            .contains(&ObjectKey::Edge(ei(70)))
    );
    board.nodes[2].bounds.x += 200.;
    assert!(
        index
            .update_moved(&board, &[ni(3)], RouteMode::Preview)?
            .rerouted
            .contains(&ei(70))
    );
    assert_eq!(
        index.route(ei(70)).unwrap().points.last(),
        Some(&p(500., 120.))
    );
    Ok(())
}

#[test]
fn narrow_phase_uses_rendered_curves_and_folded_corners() -> io::Result<()> {
    let mut board = Board::default();
    for (i, shape) in [
        Shape::Note,
        Shape::BpmnDataObject,
        Shape::Database,
        Shape::BpmnEndEvent,
        Shape::BpmnTask,
    ]
    .into_iter()
    .enumerate()
    {
        let mut n = node(1 + i as u128, 80. * i as f64, 0.);
        n.shape = shape;
        board.nodes.push(n);
    }
    let index = SpatialIndex::build(&board)?;
    for n in &board.nodes {
        let x = n.bounds.x + 39.8;
        assert!(!index.hit(p(x, 0.2), 0.).contains(&ObjectKey::Node(n.id)));
        assert!(
            !index
                .viewport(r(x, 0.1, 0.1, 0.1))
                .contains(&ObjectKey::Node(n.id))
        );
        assert!(
            index
                .hit(p(n.bounds.x + 20., 20.), 0.)
                .contains(&ObjectKey::Node(n.id))
        );
    }
    Ok(())
}
