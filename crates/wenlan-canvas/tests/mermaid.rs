use wenlan_canvas::{
    Ids, Scene,
    mermaid::{
        ArrowHead, DiagnosticKind, Diagram, Direction, FlowShape, Flowchart, Fragment, LinkStyle,
        NoteSide, SequenceEvent, parse, to_mermaid,
    },
    render::DefaultText,
    shapes,
};
use wenlan_model::{
    Validate,
    board::Shape,
    drawing::{DrawCommand, Rect},
};

fn flow(src: &str) -> Flowchart {
    let Diagram::Flowchart(g) = parse("mermaid", src).unwrap() else {
        panic!("expected flowchart")
    };
    g
}
fn rect(x: f64) -> Rect {
    Rect {
        x,
        y: 0.,
        width: 130.,
        height: 75.,
    }
}

#[test]
fn baseline_canvas_5_subgraphs_escape_identifiers_labels_and_all_native_shapes() {
    let mut ids = Ids::new(42).unwrap();
    let mut scene = Scene::default();
    for name in ["工程", "复核"] {
        scene
            .board
            .nodes
            .push(shapes::node(&mut ids, Shape::Lane, name, rect(0.)).unwrap());
    }
    let left = scene.board.nodes[0].id;
    let right = scene.board.nodes[1].id;
    let kinds = [
        Shape::Process,
        Shape::Decision,
        Shape::Terminator,
        Shape::Note,
        Shape::Text,
        Shape::Database,
        Shape::BpmnTask,
        Shape::BpmnGateway,
        Shape::BpmnEvent,
        Shape::BpmnIntermediateEvent,
        Shape::BpmnEndEvent,
        Shape::BpmnDataObject,
    ];
    for (i, k) in kinds.iter().enumerate() {
        let label = if i == 0 {
            "配置\"]\nclick X <tag>|#".into()
        } else {
            format!("审批 {i}")
        };
        let mut node = shapes::node(&mut ids, *k, label, rect(i as f64 * 170.)).unwrap();
        node.lane = Some(if i < 5 { left } else { right });
        scene.board.nodes.push(node);
    }
    scene.board.edges.push(
        shapes::edge(
            &mut ids,
            scene.board.nodes[2].id,
            scene.board.nodes[8].id,
            "是|否",
        )
        .unwrap(),
    );
    let code = to_mermaid(&scene).unwrap();
    assert!(code.starts_with("flowchart LR\n"));
    assert_eq!(code.matches("subgraph ").count(), 2);
    assert!(
        !code.contains(&scene.board.nodes[2].id.to_string())
            && !code.contains("\nclick")
            && !code.contains("<tag>")
    );
    assert!(code.contains("配置#34;#93; click X #60;tag#62;#124;#35;"));
    assert!(code.contains("-->|\"是#124;否\"|"));
    let parsed = flow(&code);
    assert_eq!(parsed.nodes.len(), kinds.len());
    assert_eq!(parsed.edges[0].label, "是|否");
    let reopened = parsed.layout(&mut ids, &DefaultText).unwrap();
    reopened.validate().unwrap();
    for (index, kind) in kinds.iter().enumerate() {
        let label = if index == 0 {
            "配置\"] click X <tag>|#".into()
        } else {
            format!("审批 {index}")
        };
        let node = reopened
            .board
            .nodes
            .iter()
            .find(|node| node.label == label)
            .unwrap();
        assert_eq!(node.shape, *kind);
        let parent = reopened
            .board
            .nodes
            .iter()
            .find(|p| Some(p.id) == node.lane)
            .unwrap();
        assert_eq!(parent.label, if index < 5 { "工程" } else { "复核" });
    }
    assert_eq!(reopened.board.edges.len(), 1);
}

#[test]
fn four_directions_nested_lane_membership_dag_ranks_and_cycles() {
    for (direction, reverse, horizontal) in [
        ("TD", false, false),
        ("BT", true, false),
        ("LR", false, true),
        ("RL", true, true),
    ] {
        let g = flow(&format!("graph {direction}\nA[甲] --> B[乙] --> C[丙]"));
        let scene = g.layout(&mut Ids::new(2).unwrap(), &DefaultText).unwrap();
        let coordinate = |label| {
            let b = scene
                .board
                .nodes
                .iter()
                .find(|n| n.label == label)
                .unwrap()
                .bounds;
            if horizontal { b.x } else { b.y }
        };
        assert_eq!(coordinate("甲") > coordinate("乙"), reverse);
        assert_eq!(coordinate("乙") > coordinate("丙"), reverse);
    }
    let g = flow(
        "flowchart LR\nA[外]\nsubgraph G[\"内组\"]\n direction TB\n subgraph H[子组]\n B[(库)] --> C{判}\n end\n D((事件))\nend\nA --> B --> A; D -.->|消息| C\nC ==> Z([结束])",
    );
    assert_eq!(g.lanes["H"].parent.as_deref(), Some("G"));
    assert_eq!(g.nodes["A"].lane, None);
    assert_eq!(g.nodes["B"].shape, FlowShape::Database);
    let s = g.layout(&mut Ids::new(3).unwrap(), &DefaultText).unwrap();
    for node in &s.board.nodes {
        if let Some(id) = node.lane {
            let r = s.board.nodes.iter().find(|p| p.id == id).unwrap().bounds;
            let n = node.bounds;
            assert!(
                n.x >= r.x
                    && n.y >= r.y
                    && n.x + n.width <= r.x + r.width
                    && n.y + n.height <= r.y + r.height
            );
        }
    }
    let display = Diagram::Flowchart(g).display_list(&DefaultText).unwrap();
    assert!(display.items.len() > 20);
    display.validate().unwrap();
}

#[test]
fn flow_branches_chain_rich_arrow_semantics_and_escaped_label_delimiters() {
    let g = flow(
        "graph TB; A[\"合并;条件\"] & B -- 通过 --> C & D; C <-->|双向| D; C -. 虚线 .-> X; X === Y; Y --> Z[\"#60;br#62;\"]",
    );
    assert_eq!(g.direction, Direction::TopDown);
    assert_eq!(g.nodes["A"].label, "合并;条件");
    assert_eq!(g.nodes["Z"].label, "<br>");
    assert_eq!(g.edges.len(), 8);
    assert_eq!(g.edges.iter().filter(|e| e.label == "通过").count(), 4);
    assert!(g.edges[4].arrow_start && g.edges[4].arrow_end);
    assert_eq!(g.edges[5].style, LinkStyle::Dotted);
    assert_eq!(g.edges[6].style, LinkStyle::Thick);
    assert!(!g.edges[6].arrow_end);
}

#[test]
fn sequence_aliases_returns_self_calls_activation_notes_and_nested_frames() {
    let src = "sequenceDiagram\r\nactor A as 作者\r\nparticipant Q as 校对员\r\nloop 每轮\nA->>+Q: 初稿\nalt 已批准\nQ-->>-A: 确认\nelse 修订\nopt 解释\nQ->>Q: 校验\nNote left of Q: 意见\nNote over A,Q: 下一轮\nend\nend\nend";
    let Diagram::Sequence(seq) = parse("mermaid", src).unwrap() else {
        panic!()
    };
    assert!(seq.participants[0].actor);
    assert_eq!(seq.participants[1].label, "校对员");
    assert!(seq.events.contains(&SequenceEvent::Begin {
        kind: Fragment::Alt,
        label: "已批准".into()
    }));
    assert!(
        seq.events.contains(&SequenceEvent::Activation {
            actor: 1,
            open: true
        }) && seq.events.contains(&SequenceEvent::Activation {
            actor: 1,
            open: false
        })
    );
    assert!(seq.events.contains(&SequenceEvent::Message {
        from: 1,
        to: 0,
        label: "确认".into(),
        dashed: true,
        head: ArrowHead::Filled
    }));
    assert!(seq.events.contains(&SequenceEvent::Note {
        from: 0,
        to: 1,
        side: NoteSide::Over,
        label: "下一轮".into()
    }));
    let display = seq.display_list(&DefaultText).unwrap();
    if let Some(dir) = std::env::var_os("WENLAN_CANVAS_EVIDENCE") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let theme = wenlan_model::drawing::Theme::corporate_clean_light();
        let mut png = Vec::new();
        wenlan_canvas::render::write_png(&display, &theme, 1, &mut png).unwrap();
        std::fs::write(dir.join("sequence-review-1x.png"), png).unwrap();
    }
    display.validate().unwrap();
    assert!(display.page.width > 180. && display.page.height > 400.);
    assert!(
        display
            .items
            .iter()
            .filter(|cmd| matches!(cmd.command, DrawCommand::Path(_)))
            .count()
            > 40
    );
}

#[test]
fn independent_flow_and_sequence_fences_match_fixed_markdown_fixtures() {
    let f = parse(
        "flow",
        "st=>start: 初稿\r\nreview=>operation: 编辑复核\r\nst->review",
    )
    .unwrap();
    let Diagram::Flowchart(g) = &f else { panic!() };
    assert_eq!(g.nodes["st"].shape, FlowShape::Stadium);
    assert_eq!(g.edges[0].to, "review");
    f.display_list(&DefaultText).unwrap().validate().unwrap();
    let f = parse("flow", "d=>condition: 合格\ne=>end: 完成\nd(yes,right)->e").unwrap();
    let Diagram::Flowchart(g) = f else { panic!() };
    assert_eq!(g.edges[0].label, "yes");
    let f = parse(
        "sequence",
        "participant 校对员 as B\n作者-->>B: 初稿：第二版\nNote right of B: 复核",
    )
    .unwrap();
    let Diagram::Sequence(s) = &f else { panic!() };
    assert_eq!(
        (&s.participants[0].key, &s.participants[0].label),
        (&"B".to_owned(), &"校对员".to_owned())
    );
    assert_eq!(
        s.events[1],
        SequenceEvent::Note {
            from: 0,
            to: 0,
            side: NoteSide::Right,
            label: "复核".into()
        }
    );
    f.display_list(&DefaultText).unwrap().validate().unwrap();
}

#[test]
fn unknown_and_malformed_input_reports_original_utf8_ranges_and_resource_limits() {
    for (src, kind, word) in [
        ("\r\ngantt\r\n 日期", DiagnosticKind::Unsupported, "gantt"),
        (
            "flowchart TD\r\n甲[审核]\r\n  click A \"x\"",
            DiagnosticKind::Unsupported,
            "click",
        ),
        (
            "%% 注释\r\n%%{init: {}}%%\r\nsequenceDiagram",
            DiagnosticKind::Unsupported,
            "%%{",
        ),
        (
            "sequenceDiagram\r\nparticipant 审批\r\n else 分支",
            DiagnosticKind::Syntax,
            "else",
        ),
        (
            "sequenceDiagram\nparticipant A\ndeactivate A",
            DiagnosticKind::Syntax,
            "deactivate",
        ),
        (
            "flowchart LR\nA --> B[未结束",
            DiagnosticKind::Syntax,
            "未结束",
        ),
        (
            "graph LR\nsubgraph S[组]\nA[点]",
            DiagnosticKind::Syntax,
            "A[点]",
        ),
    ] {
        let e = parse("mermaid", src).unwrap_err();
        assert_eq!(e.kind, kind);
        assert!(src[e.range].contains(word));
    }
    let deep = format!(
        "graph LR\n{}A\n{}",
        (0..33)
            .map(|i| format!("subgraph G{i}\n"))
            .collect::<String>(),
        "end\n".repeat(33)
    );
    assert_eq!(
        parse("mermaid", &deep).unwrap_err().kind,
        DiagnosticKind::Limit
    );
    assert!(parse("flow", "A=>start: 起\nA->unknown").is_err());
    assert!(parse("mermaid", "sequenceDiagram\nA->>B: msg\nopt 未闭合").is_err());
}

#[test]
fn both_native_interchange_fences_keep_reference_branches_title_and_return() {
    // test/fixtures/markdown-interop.md at the fixed YanYe commit.
    let Diagram::Flowchart(g) = parse("flow", "st=>start: 起草\nop=>operation: 校对正文\ncond=>condition: 通过？\ne=>end: 归档\nst->op->cond\ncond(yes)->e\ncond(no)->op").unwrap() else { panic!() };
    assert_eq!((g.nodes.len(), g.edges.len()), (4, 4));
    assert_eq!(
        (&g.edges[2].label, &g.edges[2].to),
        (&"yes".to_owned(), &"e".to_owned())
    );
    assert_eq!(
        (&g.edges[3].label, &g.edges[3].to),
        (&"no".to_owned(), &"op".to_owned())
    );
    let Diagram::Sequence(s) = parse("sequence", "Title: 稿件复核\n作者->编辑: 提交初稿\nNote right of 编辑: 对照原文\n编辑-->作者: 返回意见").unwrap() else { panic!() };
    assert_eq!(s.title, "稿件复核");
    assert!(
        matches!(&s.events[2],SequenceEvent::Message{from:1,to:0,dashed:true,label,..} if label=="返回意见")
    );
    for diagram in [Diagram::Flowchart(g), Diagram::Sequence(s)] {
        let list = diagram.display_list(&DefaultText).unwrap();
        assert!(list.page.width > 40. && list.page.height > 40.);
        list.validate().unwrap();
    }
}

#[test]
fn canvas_json_and_mermaid_share_native_geometry_ids_and_literal_labels() {
    use wenlan_canvas::exchange::{read_json, write_json};
    let source = "graph RL\nsubgraph L[归档]\ndirection TB\nA[(发件)] -->|是| B@{label: \"#35;123;与#34;,#60;br#62;\", shape: doc}\nend";
    let graph = flow(source);
    assert_eq!(graph.nodes["B"].label, "#123;与\",<br>");
    let scene = graph
        .layout(&mut Ids::new(9).unwrap(), &DefaultText)
        .unwrap();
    let mut bytes = vec![];
    write_json(&scene, &mut bytes).unwrap();
    let restored = read_json(bytes.as_slice()).unwrap();
    assert_eq!(restored, scene);
    let copy = flow(&to_mermaid(&restored).unwrap())
        .layout(&mut Ids::new(10).unwrap(), &DefaultText)
        .unwrap();
    assert_eq!(copy.board.edges[0].label, "是");
    let target = copy
        .board
        .nodes
        .iter()
        .find(|n| n.id == copy.board.edges[0].to.node)
        .unwrap();
    assert_eq!(target.label, graph.nodes["B"].label);
    assert_eq!(target.shape, Shape::BpmnDataObject);
}

#[test]
fn classic_slanted_contours_and_extended_properties_render_or_report_diagnostics() {
    let source = r#"graph LR
A[/右/] --> B[\左\] --> C[/底宽\] --> D[\顶宽/] --> E>异形]
F@{ shape: cyl }; E --> F"#;
    let graph = flow(source);
    for (key, shape) in [
        ("A", FlowShape::SlantRight),
        ("B", FlowShape::SlantLeft),
        ("C", FlowShape::Trapezoid),
        ("D", FlowShape::InvertedTrapezoid),
        ("E", FlowShape::Flag),
    ] {
        assert_eq!(graph.nodes[key].shape, shape);
    }
    assert_eq!(graph.nodes["F"].label, "F");
    Diagram::Flowchart(graph)
        .display_list(&DefaultText)
        .unwrap()
        .validate()
        .unwrap();
    for src in [
        "graph LR\nA[/bad]",
        "graph LR\nsubgraph \"半句\nA\nend",
        "graph LR\nA@{shape: rect, label: \"ok\", plugin: external}",
        "graph LR\nA@{shape: icon}",
        "graph LR\nA@{shape: rect, shape: doc}",
    ] {
        let e = parse("mermaid", src).unwrap_err();
        assert!(
            src.is_char_boundary(e.range.start)
                && src.is_char_boundary(e.range.end)
                && !e.range.is_empty()
        );
    }
    for src in [
        "A=>start: 起:>unused",
        "A=>operation: 状态|style",
        "A=>start: 起\nB=>end: 止\nA(unhandled)->B",
    ] {
        assert_eq!(
            parse("flow", src).unwrap_err().kind,
            DiagnosticKind::Unsupported
        );
    }
    let ids = (0..65)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(" & ");
    assert_eq!(
        parse("mermaid", &format!("graph LR\n{ids} --> {ids}"))
            .unwrap_err()
            .kind,
        DiagnosticKind::Limit
    );
    assert_eq!(
        parse("sequence", &format!("participant {}", "长".repeat(100)))
            .unwrap_err()
            .kind,
        DiagnosticKind::Limit
    );
}
