//! Release acceptance workloads; run each workload in a fresh process to
//! measure its independent OS peak working set.
use std::{hint::black_box, io, time::Instant};
use wenlan_canvas::{
    Scene,
    router::RoutingIndex,
    spatial::{ObjectKey, SpatialIndex},
    tools::{Editor, Item},
};
use wenlan_model::{
    board::{Board, Edge, Endpoint, Node, Shape},
    drawing::{Point, Rect},
    id::{EdgeId, NodeId},
};

const ROUNDS: usize = 30;
fn nodes(n: usize, cols: usize) -> Board {
    let mut board = Board::default();
    for i in 0..n {
        let bounds = Rect {
            x: (i % cols) as f64 * 192.,
            y: (i / cols) as f64 * 112.,
            width: 64.,
            height: 40.,
        };
        board.nodes.push(Node {
            id: NodeId::from_u128(i as u128 + 1).unwrap(),
            shape: if i % 8 == 0 {
                Shape::Decision
            } else {
                Shape::Process
            },
            label: format!("步骤 {i}"),
            bounds,
            ports: vec![],
            lane: None,
            group: None,
            locked: false,
            fill: None,
        });
    }
    board
}
fn add_edge(board: &mut Board, a: usize, b: usize) {
    let point = |i: usize| Endpoint {
        node: board.nodes[i].id,
        port: None,
    };
    let id = EdgeId::from_u128(1_000_000 + board.edges.len() as u128).unwrap();
    board.edges.push(Edge {
        id,
        from: point(a),
        to: point(b),
        label: "".into(),
        waypoints: vec![],
        group: None,
        locked: false,
    });
}
fn stats(name: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    let quantile = |pct: usize| values[(pct * values.len()).div_ceil(100) - 1];
    println!(
        "{name} samples={} p50_ms={:.5} p95_ms={:.5} max_ms={:.5}",
        values.len(),
        quantile(50),
        quantile(95),
        values.last().unwrap()
    );
}
fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}
fn drag() -> io::Result<()> {
    let mut b = nodes(1000, 40);
    for i in 0..1000 {
        if i % 40 != 39 {
            add_edge(&mut b, i, i + 1);
        }
    }
    // Spread vertical edges over every row/column, not only the upper half.
    for j in 0..525 {
        let i = j * 959 / 524;
        add_edge(&mut b, i, i + 40);
    }
    assert_eq!((b.nodes.len(), b.edges.len()), (1000, 1500));
    let build_start = Instant::now();
    let mut derived = RoutingIndex::build(&b, Default::default())?;
    let initial = ms(build_start);
    let mut editor = Editor::new(Scene {
        board: b,
        ..Default::default()
    })?;
    let (mut preview, mut finalize, mut total) = (vec![], vec![], vec![]);
    let mut affected = 0usize;
    let mut foreign = 0usize;
    let mut degraded = 0usize;
    for k in 0..ROUNDS {
        let i = (3 + k % 17) * 40 + 2 + k % 32;
        let id = editor.scene().board.nodes[i].id;
        // Drop the node into a horizontal gap one row above. This obstructs
        // an edge that has neither endpoint on the moving node.
        let start = Instant::now();
        let mut drag = editor.drag(&mut derived, Item::Node(id))?;
        let dragged = drag.preview(Point { x: 96., y: -112. })?;
        let wall = ms(start);
        preview.push(wall);
        let release = Instant::now();
        let finish = drag.finish()?;
        finalize.push(ms(release));
        total.push(ms(start));
        affected += dragged.rerouted.len();
        degraded += finish.degraded;
        for e in &dragged.rerouted {
            let e = &editor.scene().board.edges[(e.get() - 1_000_000) as usize];
            if e.from.node != id && e.to.node != id {
                foreign += 1;
            }
        }
        black_box(&derived);
        let mut undo_move = editor.drag(&mut derived, Item::Node(id))?;
        undo_move.preview(Point { x: -96., y: 112. })?;
        undo_move.finish()?;
    }
    assert!(foreign >= ROUNDS);
    assert!(affected < ROUNDS * 30);
    assert_eq!(
        degraded, 0,
        "the drag performance sample has room for clear routes"
    );
    println!(
        "drag nodes=1000 edges=1500 initial_index_ms={initial:.3} preview_reroutes={affected} nonincident_reroutes={foreign} degraded_on_release={degraded}"
    );
    stats("drag_preview", &mut preview);
    stats("release_finalize", &mut finalize);
    stats("drag_and_release", &mut total);
    if total[(ROUNDS * 95).div_ceil(100) - 1] > 50. {
        return Err(io::Error::other("drag P95 exceeds 50 ms"));
    }
    Ok(())
}
fn spatial() -> io::Result<()> {
    let b = nodes(5000, 100);
    let (mut build, mut query) = (vec![], vec![]);
    let mut selected = 0usize;
    for k in 0..ROUNDS {
        let t = Instant::now();
        let index = SpatialIndex::build(&b)?;
        build.push(ms(t));
        let t = Instant::now();
        // Each sample executes 64 point hits and 64 viewport queries.
        for j in 0..64 {
            let n = &b.nodes[(k * 131 + j * 79) % 5000];
            let bounds = n.bounds;
            let point = Point {
                x: bounds.x + 32.,
                y: bounds.y + 20.,
            };
            let hit = index.hit(point, 2.);
            assert!(hit.contains(&ObjectKey::Node(n.id)));
            selected += black_box(index.viewport(Rect {
                x: point.x - 200.,
                y: point.y - 120.,
                width: 400.,
                height: 240.,
            }))
            .len();
        }
        query.push(ms(t));
        black_box(index);
    }
    println!("spatial nodes=5000 queried_objects={selected} batch=64hit+64viewport");
    stats("build", &mut build);
    stats("query_batch", &mut query);
    Ok(())
}
fn main() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("drag") => drag(),
        Some("spatial") => spatial(),
        _ => Err(io::Error::other("usage: routing_bench drag|spatial")),
    }
}
