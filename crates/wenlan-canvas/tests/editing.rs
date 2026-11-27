use std::io;
use wenlan_canvas::{
    Ids, LaneOrientation, Scene, View,
    exchange::{read_json, write_json},
    ports, shapes,
    spatial::ObjectKey,
    templates::{self, Template},
    tools::{Axis, Canvas, Command, Editor, Guide, Item, simplify, snap},
};
use wenlan_model::{
    board::{Group, Shape, Stroke},
    drawing::{ColorToken, Paint, Point, Rect, Rgba},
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
fn reopened(s: &Scene) -> io::Result<Scene> {
    let mut out = vec![];
    write_json(s, &mut out)?;
    read_json(out.as_slice())
}

#[test]
fn source_canvas_1_live_routes_no_duplicate_and_node_deletion_undo() -> io::Result<()> {
    let mut ids = Ids::new(42)?;
    let from = shapes::centered(&mut ids, Shape::Process, p(120., 160.))?;
    let to = shapes::centered(&mut ids, Shape::Decision, p(420., 160.))?;
    let edge = shapes::edge(&mut ids, from.id, to.id, "")?;
    let mut app = Canvas::new(Scene::default(), Default::default())?;
    app.transact([
        Command::AddNode(from.clone()),
        Command::AddNode(to.clone()),
        Command::Connect(edge.clone()),
    ])?;
    assert!(!app.transact([Command::Connect(shapes::edge(
        &mut ids, from.id, to.id, ""
    )?)])?);
    let path = app.routes().route(edge.id).unwrap();
    assert_eq!(path.points.first(), Some(&p(198., 160.)));
    assert_eq!(path.points.last(), Some(&p(330., 160.)));
    let before = app.scene().clone();
    {
        let mut drag = app.drag(Item::Node(to.id))?;
        drag.preview(p(70., 0.))?;
        drag.preview(p(100., 0.))?;
        drag.finish()?;
    }
    let moved = app.scene().clone();
    assert_eq!(reopened(&moved)?, moved);
    assert_eq!(
        app.routes().route(edge.id).unwrap().points.last(),
        Some(&p(430., 160.))
    );
    app.transact([Command::Delete(Item::Node(to.id))])?;
    assert!(app.routes().route(edge.id).is_none());
    assert_eq!(app.scene().board.nodes.len(), 1);
    app.undo()?;
    assert_eq!(app.scene(), &moved);
    app.undo()?;
    assert_eq!(app.scene(), &before);
    app.redo()?;
    assert_eq!(app.scene(), &moved);
    {
        let mut drag = app.drag(Item::Node(to.id))?;
        drag.preview(p(-85., 10.))?;
    }
    assert_eq!(app.scene(), &moved);
    assert_eq!(
        app.routes().route(edge.id).unwrap().points.last(),
        Some(&p(430., 160.))
    );
    Ok(())
}
#[test]
fn source_canvas_2_bounds_fit_ink_segment_erase_and_bad_refs() -> io::Result<()> {
    let mut ids = Ids::new(8)?;
    let ink = Stroke {
        id: ids.stroke()?,
        points: vec![p(-900., -120.), p(250., 410.)],
        width: 2.,
        ink: Paint::Theme(ColorToken::Text),
        locked: false,
        group: None,
    };
    let mut app = Canvas::new(Scene::default(), Default::default())?;
    app.transact([Command::AddStroke(ink.clone())])?;
    assert_eq!(shapes::bounds(app.scene()).width, 1198.);
    assert!(shapes::fit_view(app.scene(), 400., 360.)?.zoom < 1.);
    app.transact([Command::Move(Item::Stroke(ink.id), p(20., 30.))])?;
    assert_eq!(
        app.scene().board.strokes[0].points,
        vec![p(-880., -90.), p(270., 440.)]
    );
    let mid = p(-305., 175.);
    assert!(
        app.routes()
            .spatial()
            .hit(mid, 0.)
            .contains(&ObjectKey::Stroke(ink.id))
    );
    app.transact([Command::Erase {
        at: mid,
        radius: 2.,
    }])?;
    assert!(app.scene().board.strokes.is_empty());
    app.undo()?;
    assert_eq!(app.scene().board.strokes[0].id, ink.id);
    assert_eq!(
        simplify(
            &[p(0., 0.), p(0.5, 0.01), p(1., 0.), p(2., 0.), p(2., 1.)],
            0.02
        )?,
        vec![p(0., 0.), p(2., 0.), p(2., 1.)]
    );
    let bad=br#"{"version":1,"nodes":[],"edges":[{"id":"bad","from":"a","to":"b","label":""}],"strokes":[],"view":{"x":0,"y":0,"zoom":1}}"#;
    assert!(read_json(&bad[..]).is_err());
    Ok(())
}
#[test]
fn source_canvas_4_templates_append_and_lanes_carry_only_owned_geometry() -> io::Result<()> {
    let mut ids = Ids::new(156)?;
    let mut e = Editor::new(Scene::default())?;
    let original = shapes::centered(&mut ids, Shape::Note, p(900., 100.))?;
    e.transact([Command::AddNode(original.clone())])?;
    let first = templates::insert(&mut e, &mut ids, Template::Handoff)?;
    let full = e.scene().clone();
    assert_eq!(full.board.nodes[0], original);
    assert!(full.board.nodes[1].bounds.x > original.bounds.x + original.bounds.width);
    assert_eq!(full.board.edges.len(), 2);
    assert_eq!(reopened(&full)?, full);
    let mut authored = full.board.edges[1].clone();
    authored.waypoints = vec![p(1430., 300.)];
    let ink = Stroke {
        id: ids.stroke()?,
        points: vec![p(
            full.board.nodes[2].bounds.x + 5.,
            full.board.nodes[2].bounds.y + 8.,
        )],
        width: 4.,
        ink: Paint::Theme(ColorToken::Primary),
        group: None,
        locked: false,
    };
    e.transact([
        Command::EditEdge(authored.clone()),
        Command::AddStroke(ink.clone()),
    ])?;
    e.transact([Command::Move(Item::Node(first[0]), p(42., 56.))])?;
    assert_eq!(
        e.scene().board.nodes[3].bounds.x,
        full.board.nodes[3].bounds.x + 42.
    );
    assert_eq!(
        e.scene().board.nodes[4].bounds.y,
        full.board.nodes[4].bounds.y
    );
    e.transact([Command::Move(Item::Node(first[1]), p(-5., 8.))])?;
    assert_eq!(e.scene().board.edges[1].waypoints, vec![p(1425., 308.)]);
    assert_eq!(e.scene().board.strokes[0].points[0].y, ink.points[0].y + 8.);
    let second = templates::insert(&mut e, &mut ids, Template::VerticalHandoff)?;
    assert!(first.iter().all(|n| !second.contains(n)));
    assert_eq!(
        e.scene().lane_orientation[&second[0]],
        LaneOrientation::Vertical
    );
    templates::insert(&mut e, &mut ids, Template::BpmnApproval)?;
    templates::insert(&mut e, &mut ids, Template::Basic)?;
    assert_eq!(reopened(e.scene())?, *e.scene());
    Ok(())
}
#[test]
fn stable_custom_ports_and_nested_group_locks_atomicity() -> io::Result<()> {
    let mut ids = Ids::new(4)?;
    let top = Group {
        id: ids.group()?,
        parent: None,
        label: "团队".into(),
        locked: false,
    };
    let child = Group {
        id: ids.group()?,
        parent: Some(top.id),
        label: "审批".into(),
        locked: false,
    };
    let mut a = shapes::node(&mut ids, Shape::Database, "归档", r(100., 50., 100., 80.))?;
    a.group = Some(child.id);
    let extra = ports::custom(&mut ids, p(0.3, 0.))?;
    let port = extra.id;
    a.ports.push(extra);
    a.fill = Some(Paint::Authored(Rgba {
        r: 27,
        g: 110,
        b: 114,
        a: 210,
    }));
    let mut b = shapes::node(
        &mut ids,
        Shape::BpmnDataObject,
        "资料",
        r(300., 50., 80., 60.),
    )?;
    b.group = Some(top.id);
    let mut e = shapes::edge(&mut ids, a.id, b.id, "备份")?;
    e.from.port = Some(port);
    e.to.port = Some(b.ports[3].id);
    e.waypoints = vec![p(130., 10.), p(280., 10.)];
    e.group = Some(child.id);
    let mut c = Canvas::new(Scene::default(), Default::default())?;
    c.transact([
        Command::AddGroup(top.clone()),
        Command::AddGroup(child.clone()),
        Command::AddNode(a.clone()),
        Command::AddNode(b.clone()),
        Command::Connect(e.clone()),
        Command::SetLabelPosition(e.id, 0.72),
    ])?;
    assert_eq!(c.snap_port(p(131., 48.), 4.)?.unwrap().endpoint, e.from);
    let original = c.scene().clone();
    assert_eq!(reopened(&original)?, original);
    c.transact([Command::Move(Item::Node(a.id), p(18., 28.))])?;
    assert_eq!(c.scene().board.nodes[1].bounds.x, 318.);
    assert_eq!(c.scene().board.edges[0].waypoints[0], p(148., 38.));
    c.undo()?;
    assert_eq!(c.scene(), &original);
    c.transact([Command::SetLock(Item::Group(top.id), true)])?;
    let locked = c.scene().clone();
    let depth = c.history_depth();
    assert!(
        c.transact([
            Command::SetTitle("should roll back".into()),
            Command::Delete(Item::Node(a.id))
        ])
        .is_err()
    );
    assert_eq!(c.history_depth(), depth);
    assert_eq!(c.scene(), &locked);
    assert!(c.drag(Item::Group(child.id)).is_err());
    assert!(
        c.transact([Command::SetLock(Item::Node(a.id), false)])
            .is_err()
    );
    c.undo()?;
    let mut broken = e.clone();
    broken.from.port = e.to.port;
    assert!(c.transact([Command::EditEdge(broken)]).is_err());
    assert_eq!(c.scene(), &original);
    c.transact([Command::Delete(Item::Group(top.id))])?;
    assert_eq!(c.scene().board.groups[0].parent, None);
    c.undo()?;
    assert_eq!(c.scene(), &original);
    Ok(())
}
#[test]
fn alignment_guides_equal_gaps_and_distribution_are_repeatable() -> io::Result<()> {
    let mut ids = Ids::new(93)?;
    let mut make = |x, y| shapes::node(&mut ids, Shape::Process, "", r(x, y, 20., 20.));
    let (a, b, c) = (make(0., 0.)?, make(80., 0.)?, make(173., 2.)?);
    let result = snap(r(39., 1., 20., 20.), [&b, &a], 3.)?;
    assert_eq!(result.delta, p(1., -1.));
    assert!(
        result
            .guides
            .iter()
            .any(|g| matches!(g,Guide::EqualGap{axis:Axis::Horizontal,gap,..} if *gap==20.))
    );
    let anchor = snap(r(2., 50., 20., 20.), [&a], 3.)?;
    assert_eq!(anchor.delta.x, -2.);
    let mut editor = Editor::new(Scene::default())?;
    editor.transact([
        Command::AddNode(a.clone()),
        Command::AddNode(b.clone()),
        Command::AddNode(c.clone()),
    ])?;
    editor.transact([Command::Distribute(
        vec![c.id, a.id, b.id],
        Axis::Horizontal,
    )])?;
    assert_eq!(editor.scene().board.nodes[1].bounds.x, 86.5);
    editor.undo();
    assert_eq!(editor.scene().board.nodes[1], b);
    Ok(())
}
#[test]
fn legacy_stable_id_upgrade_and_versioned_diagnostics() -> io::Result<()> {
    let json = r##"{"version":1,"nodes":[{"id":"lane","type":"lane","label":"泳道","x":0,"y":0,"w":420,"h":200,"fill":"#ffffff"},{"id":"db","type":"process","label":"流程","x":50,"y":60,"w":156,"h":64,"fill":"#e6f1e8"}],"edges":[],"strokes":[{"id":"ink","points":[[-3,4],[7,8]]}],"view":{"x":25,"y":-7,"zoom":2}}"##;
    let s = read_json(json.as_bytes())?;
    assert_eq!(s, read_json(json.as_bytes())?);
    assert_eq!(s.board.nodes[1].lane, Some(s.board.nodes[0].id));
    assert_eq!(
        s.view,
        View {
            x: 25.,
            y: -7.,
            zoom: 2.
        }
    );
    assert_eq!(reopened(&s)?, s);
    let mut bytes = vec![];
    write_json(&s, &mut bytes)?;
    let v: serde_json::Value = serde_json::from_slice(&bytes)?;
    for (pointer, bad) in [
        ("/version", serde_json::json!(99)),
        ("/nodes/1/id", v["nodes"][0]["id"].clone()),
        (
            "/nodes/1/lane",
            serde_json::json!("00000000000000000000000000000009"),
        ),
        ("/nodes/1/ports/0/anchor", serde_json::json!([2., 0.])),
        ("/nodes/0/locked", serde_json::json!(1)),
        ("/strokes/0/ink", serde_json::json!("unknown")),
        ("/nodes/0/bounds", serde_json::json!([0, 0, 0, 100])),
    ] {
        let mut copy = v.clone();
        *copy.pointer_mut(pointer).unwrap() = bad;
        assert!(
            read_json(serde_json::to_vec(&copy)?.as_slice()).is_err(),
            "{pointer}"
        );
    }
    assert!(read_json(&bytes[..20]).is_err());
    Ok(())
}
