use std::{
    cell::Cell,
    io::{self, Cursor},
};
use wenlan_canvas::{
    LaneOrientation, Scene,
    render::{self, DefaultText, Painter, TextLayout, TextService, Viewport},
    router::RoutingIndex,
};
use wenlan_model::{
    board::{Edge, Endpoint, Node, Shape, Stroke},
    drawing::{ColorToken as C, DrawCommand, Paint, Point, Rect, Rgba, Theme},
    id::{EdgeId, NodeId, StrokeId},
};

fn node(id: u128, shape: Shape, label: &str, bounds: Rect) -> Node {
    Node {
        id: NodeId::from_u128(id).unwrap(),
        shape,
        label: label.into(),
        bounds,
        ports: vec![],
        lane: None,
        group: None,
        locked: false,
        fill: None,
    }
}
fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}
fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn default_theme() -> Theme {
    Theme::corporate_clean_light()
}
fn pixels(encoded: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut png = png::Decoder::new(Cursor::new(encoded)).read_info().unwrap();
    let mut buf = vec![0; png.output_buffer_size().unwrap()];
    let frame = png.next_frame(&mut buf).unwrap();
    (
        frame.width,
        frame.height,
        buf[..frame.buffer_size()].to_vec(),
    )
}
fn sample(p: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let n = ((width * y + x) * 4) as usize;
    p[n..n + 4].try_into().unwrap()
}
fn bytes(c: Rgba) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

#[test]
fn baseline_labels_wrap_resize_ellipsis_and_independent_font_injection() -> io::Result<()> {
    let mut note = node(1, Shape::Note, "审批单\n待处理", rect(0., 0., 156., 76.));
    assert_eq!(
        render::shape_lines(&note, LaneOrientation::Horizontal, &DefaultText)?,
        ["审批单", "待处理"]
    );
    note.bounds = rect(0., 0., 36., 24.);
    let resized = render::shape_lines(&note, LaneOrientation::Horizontal, &DefaultText)?;
    assert_eq!(resized.len(), 1);
    assert!(resized[0].ends_with('…'));
    let cjk = DefaultText.layout("审", 16., None)?;
    let latin = DefaultText.layout("A", 16., None)?;
    assert_eq!(cjk.width, 16.);
    assert_eq!(latin.width, 8.);
    assert_ne!(
        cjk.lines[0].outline,
        DefaultText.layout("批", 16., None)?.lines[0].outline
    );
    struct Custom {
        calls: Cell<u32>,
    }
    impl TextService for Custom {
        fn layout(&self, s: &str, size: f64, w: Option<f64>) -> io::Result<TextLayout> {
            self.calls.set(self.calls.get() + 1);
            DefaultText.layout(s, size * 0.8, w)
        }
    }
    let font = Custom {
        calls: Cell::new(0),
    };
    let mut p = Painter::new();
    p.text_center(
        rect(-40., -20., 150., 50.),
        "文澜 A",
        16.,
        Paint::Theme(C::Text),
        &font,
    )?;
    let l = p.finish(Viewport::default(), Paint::Theme(C::Paper))?;
    assert!(font.calls.get() > 0);
    assert!(
        l.items
            .iter()
            .any(|v| matches!(v.command, DrawCommand::Clip(_)))
    );
    Ok(())
}

#[test]
fn identical_vectors_replay_theme_at_two_scales_and_fixed_clip() -> io::Result<()> {
    let theme = default_theme();
    let fill = Rgba::rgb(31, 166, 127);
    let mut p = Painter::new();
    p.rect(
        rect(-10., -5., 30., 15.),
        Some(Paint::Authored(fill)),
        None,
        0.,
    );
    p.polyline(
        &[point(18., -2.), point(28., -2.)],
        Paint::Theme(C::Primary),
        2.,
    );
    p.arrow(
        &[point(14., 12.), point(29., 12.)],
        Paint::Theme(C::Danger),
        2.,
    );
    let list = p.finish(
        Viewport::Fixed(rect(0., -10., 32., 26.)),
        Paint::Theme(C::Paper),
    )?;
    let mut svg = vec![];
    render::write_svg(&list, &theme, "<设计 & \"A\">", &mut svg)?;
    let svg = String::from_utf8(svg).unwrap();
    assert!(svg.contains("viewBox=\"0 -10 32 26\""));
    assert!(svg.contains("&lt;设计 &amp; &quot;A&quot;&gt;"));
    let mut paths = 0;
    for part in svg.split(" d=\"").skip(1) {
        let d = part.split('"').next().unwrap();
        assert!(svgtypes::PathParser::from(d).all(|s| s.is_ok()));
        paths += 1;
    }
    assert_eq!(paths, 5); // paper, rectangle, line, arrow shaft and head
    for scale in [1_u8, 2] {
        let mut encoded = vec![];
        render::write_png(&list, &theme, scale, &mut encoded)?;
        let (w, h, data) = pixels(&encoded);
        let s = u32::from(scale);
        assert_eq!((w, h), (32 * s, 26 * s));
        assert_eq!(sample(&data, w, 0, 7 * s), bytes(fill)); // fixed crop cuts through solid content
        assert_eq!(sample(&data, w, 1, 0), bytes(theme.color(C::Paper)));
        assert_eq!(
            sample(&data, w, 25 * s, 8 * s),
            bytes(theme.color(C::Primary))
        );
        assert_eq!(
            sample(&data, w, 25 * s, 22 * s),
            bytes(theme.color(C::Danger))
        );
    }
    let changed = Theme::try_from_fn(|t| {
        if t == C::Primary {
            Rgba::rgb(93, 78, 137)
        } else {
            theme.color(t)
        }
    })
    .unwrap();
    let mut png = vec![];
    render::write_png(&list, &changed, 1, &mut png)?;
    assert_eq!(
        sample(&pixels(&png).2, 32, 25, 8),
        bytes(changed.color(C::Primary))
    );
    assert!(render::write_png(&list, &theme, 3, vec![]).is_err());
    let mut huge = list.clone();
    huge.page.width = 100_000_000.;
    assert!(render::write_png(&huge, &theme, 1, vec![]).is_err());
    Ok(())
}

#[test]
fn all_builtin_symbols_lane_ink_and_routed_labels_share_svg_and_png() -> io::Result<()> {
    let mut scene = Scene {
        title: "流程 · Operations".into(),
        ..Default::default()
    };
    let lane = node(
        1,
        Shape::Lane,
        "流程 · Operations",
        rect(-30., -35., 830., 310.),
    );
    scene.board.nodes.push(lane);
    let symbols = [
        (Shape::Process, "步骤"),
        (Shape::Decision, "判断"),
        (Shape::Terminator, "开始"),
        (Shape::Note, "便签"),
        (Shape::Text, "文字"),
        (Shape::Database, "数据库"),
        (Shape::BpmnTask, "任务"),
        (Shape::BpmnGateway, "网关"),
        (Shape::BpmnEvent, "开始事件"),
        (Shape::BpmnIntermediateEvent, "中间事件"),
        (Shape::BpmnEndEvent, "结束事件"),
        (Shape::BpmnDataObject, "数据对象"),
    ];
    for (idx, (shape, title)) in symbols.into_iter().enumerate() {
        let r = rect(
            -10. + (idx % 6) as f64 * 134.,
            24. + (idx / 6) as f64 * 115.,
            110.,
            66.,
        );
        let mut n = node(idx as u128 + 2, shape, title, r);
        n.lane = Some(scene.board.nodes[0].id);
        scene.board.nodes.push(n);
    }
    scene.board.edges.push(Edge {
        id: EdgeId::from_u128(100).unwrap(),
        from: Endpoint {
            node: scene.board.nodes[1].id,
            port: None,
        },
        to: Endpoint {
            node: scene.board.nodes[7].id,
            port: None,
        },
        label: "归档".into(),
        waypoints: vec![],
        group: None,
        locked: false,
    });
    scene.board.strokes.push(Stroke {
        id: StrokeId::from_u128(201).unwrap(),
        points: vec![point(0., 242.), point(30., 234.), point(60., 243.)],
        width: 3.,
        ink: Paint::Theme(C::Primary),
        group: None,
        locked: false,
    });
    let routes = RoutingIndex::build(&scene.board, Default::default())?;
    let list = render::project(
        &scene,
        &routes,
        &DefaultText,
        Viewport::Content { margin: 12. },
    )?;
    assert!(list.page.x < -42. && list.page.y < -47.);
    let mut svg = vec![];
    render::write_svg(&list, &default_theme(), &scene.title, &mut svg)?;
    let svg = String::from_utf8(svg).unwrap();
    assert!(svg.contains("clipPathUnits=\"userSpaceOnUse\""));
    assert!(svg.contains("<title>流程 · Operations</title>"));
    if let Some(path) = std::env::var_os("WENLAN_CANVAS_SVG_CHECK") {
        std::fs::write(path, svg.as_bytes())?;
    }
    for scale in [1u8, 2] {
        let mut png = vec![];
        render::write_png(&list, &default_theme(), scale, &mut png)?;
        let (w, h, data) = pixels(&png);
        let s = f64::from(scale);
        assert_eq!(w, (list.page.width * s).ceil() as u32);
        assert_eq!(h, (list.page.height * s).ceil() as u32);
        assert!(data.chunks_exact(4).all(|rgba| rgba[3] == 255));
        assert_eq!(
            sample(&data, w, 0, 0),
            bytes(default_theme().color(C::Paper))
        );
        for n in scene.board.nodes.iter().skip(1) {
            let center = n.bounds;
            let x = ((center.x - list.page.x) * s) as u32;
            let y = ((center.y - list.page.y) * s) as u32;
            let dark = (y..y + (center.height * s) as u32).any(|yy| {
                (x..x + (center.width * s) as u32).any(|xx| {
                    let col = sample(&data, w, xx, yy);
                    col[0] < 60 && col[1] < 60 && col[2] < 65
                })
            });
            assert!(dark, "no label ink in {:?}", n.shape);
        }
        if let Some(dir) = std::env::var_os("WENLAN_CANVAS_EVIDENCE") {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join(format!("canvas-symbols-{scale}x.png")), png)?;
        }
    }
    Ok(())
}

#[test]
fn fixed_viewport_skips_offscreen_text_but_keeps_protruding_edge_caption() -> io::Result<()> {
    struct Recorder(std::cell::RefCell<Vec<String>>);
    impl TextService for Recorder {
        fn layout(&self, s: &str, size: f64, w: Option<f64>) -> io::Result<TextLayout> {
            self.0.borrow_mut().push(s.to_owned());
            DefaultText.layout(s, size, w)
        }
    }
    let mut scene = Scene::default();
    scene.board.nodes = vec![
        node(1, Shape::Process, "", rect(0., 0., 30., 20.)),
        node(2, Shape::Process, "", rect(0., 160., 30., 20.)),
        node(3, Shape::Note, "远端", rect(2000., 3000., 120., 60.)),
    ];
    scene.board.edges.push(Edge {
        id: EdgeId::from_u128(4).unwrap(),
        from: Endpoint {
            node: scene.board.nodes[0].id,
            port: None,
        },
        to: Endpoint {
            node: scene.board.nodes[1].id,
            port: None,
        },
        label: "跨越边界的标签".into(),
        waypoints: vec![],
        locked: false,
        group: None,
    });
    let routes = RoutingIndex::build(&scene.board, Default::default())?;
    let recorder = Recorder(Default::default());
    let view = Viewport::Fixed(rect(30., 83., 20., 10.));
    let list = render::project(&scene, &routes, &recorder, view)?;
    let mut png = vec![];
    render::write_png(&list, &default_theme(), 1, &mut png)?;
    assert!(pixels(&png).2.chunks_exact(4).any(|p| p[0] < 140));
    assert!(recorder.0.borrow().iter().any(|s| s == "跨越边界的标签"));
    assert!(!recorder.0.borrow().iter().any(|s| s == "远端"));
    Ok(())
}

#[test]
fn auto_fit_centers_the_same_routed_caption_bounds_as_the_exported_svg() -> io::Result<()> {
    let mut scene = Scene::default();
    scene.board.nodes = vec![
        node(1, Shape::Process, "A", rect(0., 0., 32., 24.)),
        node(2, Shape::Process, "B", rect(0., 100., 32., 24.)),
    ];
    let id = EdgeId::from_u128(3).unwrap();
    scene.board.edges.push(Edge {
        id,
        from: Endpoint {
            node: scene.board.nodes[0].id,
            port: None,
        },
        to: Endpoint {
            node: scene.board.nodes[1].id,
            port: None,
        },
        label: "签核入库后给申请人回执".into(),
        waypoints: vec![point(300., 12.), point(300., 112.)],
        group: None,
        locked: false,
    });
    let canvas = wenlan_canvas::tools::Canvas::new(scene, Default::default())?;
    let anchor = canvas.routes().route(id).unwrap().label_at(0.5);
    assert!(anchor.x >= 299.);
    struct Larger;
    impl TextService for Larger {
        fn layout(&self, s: &str, size: f64, width: Option<f64>) -> io::Result<TextLayout> {
            DefaultText.layout(s, size * 1.45, width)
        }
    }
    let mut zooms = vec![];
    for service in [&DefaultText as &dyn TextService, &Larger] {
        let list = render::project(
            canvas.scene(),
            canvas.routes(),
            service,
            Viewport::default(),
        )?;
        let page = list.page;
        let extent = service
            .layout(&canvas.scene().board.edges[0].label, 12., Some(270.))?
            .width;
        assert!(page.x + page.width >= anchor.x + extent / 2. + 24.);
        let view = canvas.fit_view(220., 180., service)?;
        zooms.push(view.zoom);
        assert!((view.zoom - 220. / page.width).abs() < 1e-9);
        assert!((view.x + (page.x + page.width / 2.) * view.zoom - 110.).abs() < 1e-9);
        assert!((view.y + (page.y + page.height / 2.) * view.zoom - 90.).abs() < 1e-9);
        assert!(view.x + (anchor.x + extent / 2.) * view.zoom <= 220.);
        let mut svg = vec![];
        render::write_svg(&list, &default_theme(), "fit", &mut svg)?;
        assert!(String::from_utf8(svg).unwrap().contains(&format!(
            "viewBox=\"{} {} {} {}\"",
            page.x, page.y, page.width, page.height
        )));
    }
    assert!(zooms[1] < zooms[0]);
    assert!(canvas.fit_view(0., 180., &DefaultText).is_err());
    Ok(())
}
