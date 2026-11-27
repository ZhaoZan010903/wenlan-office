use std::io;
use wenlan_canvas::{
    Ids, Scene, ports, shapes,
    spatial::ObjectKey,
    tools::{Canvas, Command, Item},
};
use wenlan_model::{
    board::{Group, Shape, Stroke},
    drawing::{ColorToken, Paint, Point, Rect},
};

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

#[test]
fn moving_a_lane_preserves_the_whole_group_of_owned_nodes_and_internal_ink() -> io::Result<()> {
    let mut ids = Ids::new(87)?;
    let lane = shapes::node(&mut ids, Shape::Lane, "泳道", r(0., 0., 200., 100.))?;
    let g = Group {
        id: ids.group()?,
        label: "跨泳道组".into(),
        parent: None,
        locked: false,
    };
    let mut child = shapes::node(&mut ids, Shape::Process, "内部", r(15., 20., 40., 30.))?;
    child.group = Some(g.id);
    child.lane = Some(lane.id);
    let mut outside = shapes::node(
        &mut ids,
        Shape::Database,
        "其他成员",
        r(240., 20., 40., 40.),
    )?;
    outside.group = Some(g.id);
    let ink = Stroke {
        id: ids.stroke()?,
        width: 2.,
        group: Some(g.id),
        points: vec![p(310., 20.)],
        ink: Paint::Theme(ColorToken::Text),
        locked: false,
    };
    let mut c = Canvas::new(Scene::default(), Default::default())?;
    c.transact([
        Command::AddGroup(g),
        Command::AddNode(lane.clone()),
        Command::AddNode(child),
        Command::AddNode(outside.clone()),
        Command::AddStroke(ink.clone()),
    ])?;
    c.transact([Command::SetLock(Item::Node(outside.id), true)])?;
    let locked = c.scene().clone();
    let depth = c.history_depth();
    assert!(
        c.transact([
            Command::SetTitle("回滚".into()),
            Command::Move(Item::Node(lane.id), p(12., 8.))
        ])
        .is_err()
    );
    assert!(c.drag(Item::Node(lane.id)).is_err());
    assert_eq!(c.scene(), &locked);
    assert_eq!(c.history_depth(), depth);
    c.transact([Command::SetLock(Item::Node(outside.id), false)])?;
    let before = c.scene().clone();
    let mut d = c.drag(Item::Node(lane.id))?;
    d.preview(p(12., 8.))?;
    d.finish()?;
    let after = c.scene().clone();
    assert_eq!(after.board.nodes[2].bounds.x, 252.);
    assert!(
        c.routes()
            .spatial()
            .hit(p(322., 28.), 0.)
            .contains(&ObjectKey::Stroke(ink.id))
    );
    c.undo()?;
    assert_eq!(c.scene(), &before);
    c.redo()?;
    assert_eq!(c.scene(), &after);
    Ok(())
}
#[test]
fn adding_and_editing_edges_obey_the_same_container_and_port_rules() -> io::Result<()> {
    let mut ids = Ids::new(88)?;
    let lane = shapes::node(&mut ids, Shape::Lane, "L", r(0., -100., 400., 40.))?;
    let a = shapes::node(&mut ids, Shape::Process, "A", r(0., 0., 40., 40.))?;
    let b = shapes::node(&mut ids, Shape::Process, "B", r(150., 0., 40., 40.))?;
    let edge = shapes::edge(&mut ids, a.id, b.id, "原连线")?;
    let mut c = Canvas::new(Scene::default(), Default::default())?;
    c.transact([
        Command::AddNode(lane.clone()),
        Command::AddNode(a),
        Command::AddNode(b),
        Command::Connect(edge.clone()),
    ])?;
    let before = c.scene().clone();
    let depth = c.history_depth();
    let path = c.routes().route(edge.id).unwrap().clone();
    let mut edit = edge.clone();
    edit.to.node = lane.id;
    assert!(c.transact([Command::EditEdge(edit.clone())]).is_err());
    edit.id = ids.edge()?;
    assert!(c.transact([Command::Connect(edit)]).is_err());
    let mut bad = edge.clone();
    bad.to = bad.from.clone();
    assert!(c.transact([Command::EditEdge(bad)]).is_err());
    assert_eq!(c.scene(), &before);
    assert_eq!(c.history_depth(), depth);
    assert_eq!(c.routes().route(edge.id).unwrap(), &path);
    Ok(())
}
#[test]
fn clipped_corner_ports_are_snappable_even_outside_the_painted_diamond() -> io::Result<()> {
    let mut ids = Ids::new(89)?;
    let mut n = shapes::node(&mut ids, Shape::Decision, "D", r(0., 0., 80., 60.))?;
    let port = ports::custom(&mut ids, p(0., 0.))?;
    n.ports.push(port.clone());
    let mut c = Canvas::new(Scene::default(), Default::default())?;
    c.transact([Command::AddNode(n.clone())])?;
    assert!(c.routes().spatial().hit(p(0., 0.), 0.).is_empty());
    assert_eq!(
        c.snap_port(p(1., 0.), 2.)?.unwrap().endpoint.port,
        Some(port.id)
    );
    Ok(())
}
#[test]
fn canceled_and_noop_gestures_restore_previews_without_erasing_redo_or_moving_wires()
-> io::Result<()> {
    let mut ids = Ids::new(90)?;
    let ns = [
        (0., 0.),
        (320., 80.),
        (120., 0.),
        (160., 180.),
        (240., -20.),
    ]
    .into_iter()
    .map(|(x, y)| shapes::node(&mut ids, Shape::Process, "", r(x, y, 40., 40.)))
    .collect::<io::Result<Vec<_>>>()?;
    let mut edges = vec![];
    for (a, b) in [(0, 1), (2, 3), (3, 4), (0, 4)] {
        edges.push(shapes::edge(&mut ids, ns[a].id, ns[b].id, "")?);
    }
    let mut c = Canvas::new(Scene::default(), Default::default())?;
    c.transact(
        ns.iter()
            .cloned()
            .map(Command::AddNode)
            .chain(edges.iter().cloned().map(Command::Connect)),
    )?;
    c.transact([Command::SetTitle("待重做".into())])?;
    c.undo()?;
    let depth = c.history_depth();
    let before = c.scene().clone();
    let path = |c: &Canvas| {
        edges
            .iter()
            .map(|e| c.routes().route(e.id).unwrap().clone())
            .collect::<Vec<_>>()
    };
    let start = path(&c);
    for finish_no_op in [false, true] {
        let mut drag = c.drag(Item::Node(ns[2].id))?;
        drag.preview(p(70., 80.))?;
        drag.preview(p(-55., 90.))?;
        if finish_no_op {
            drag.preview(p(0., 0.))?;
            drag.finish()?;
        } else {
            drag.cancel()?;
        }
        assert_eq!(c.scene(), &before);
        assert_eq!(path(&c), start);
        assert_eq!(c.history_depth(), depth);
    }
    assert!(c.redo()?);
    assert_eq!(c.scene().title, "待重做");
    Ok(())
}
#[test]
fn sparse_history_restores_vector_order_after_deleting_and_reusing_a_key_in_one_batch()
-> io::Result<()> {
    let mut ids = Ids::new(813)?;
    let mut nodes = vec![];
    for i in 0..6 {
        nodes.push(shapes::node(
            &mut ids,
            Shape::Process,
            i.to_string(),
            r(i as f64 * 100., 0., 35., 40.),
        )?);
    }
    let group = Group {
        id: ids.group()?,
        parent: None,
        label: "B".into(),
        locked: false,
    };
    let edge = shapes::edge(&mut ids, nodes[0].id, nodes[2].id, "边")?;
    let mut c = Canvas::new(Scene::default(), Default::default())?;
    c.transact(nodes.iter().cloned().map(Command::AddNode).chain([
        Command::AddGroup(group.clone()),
        Command::Connect(edge.clone()),
        Command::SetLabelPosition(edge.id, 0.8),
    ]))?;
    let before = c.scene().clone();
    let mut moved = nodes[2].clone();
    moved.group = Some(group.id);
    c.transact([
        Command::Delete(Item::Node(moved.id)),
        Command::Delete(Item::Node(nodes[4].id)),
        Command::AddNode(moved),
        Command::SetGroup(Item::Node(nodes[0].id), Some(group.id)),
    ])?;
    let after = c.scene().clone();
    assert!(after.board.edges.is_empty());
    assert_eq!(after.board.nodes.last().unwrap().id, nodes[2].id);
    for _ in 0..3 {
        assert!(c.undo()?);
        assert_eq!(c.scene(), &before);
        assert!(c.routes().route(edge.id).is_some());
        assert!(c.redo()?);
        assert_eq!(c.scene(), &after);
        assert!(c.routes().route(edge.id).is_none());
    }
    Ok(())
}
