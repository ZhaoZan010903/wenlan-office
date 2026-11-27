use std::io;
use wenlan_doc::{display, shaping::Shaper};
use wenlan_model::{Validate, deck::*, document::*, drawing::*, id::*};
fn run(t: &str, p: ColorToken) -> TextRun {
    TextRun {
        text: t.into(),
        bold: p == ColorToken::Primary,
        italic: false,
        underline: false,
        font: None,
        size_millipoints: Some(14_000),
        foreground: Some(Paint::Theme(p)),
        link: None,
    }
}
fn object(id: u128, text: &str) -> SlideObject {
    SlideObject {
        id: SlideObjectId::from_u128(id).unwrap(),
        kind: ObjectKind::Shape(AutoShape::Ellipse),
        bounds: Rect {
            x: id as f64 * 10.,
            y: 32.,
            width: 160.,
            height: 40.,
        },
        rotation_degrees: 15.,
        fill: Some(Paint::Theme(ColorToken::Hover)),
        paragraphs: vec![vec![run(text, ColorToken::Text)]],
    }
}
#[test]
fn slide_master_paint_order_actual_page_and_anchored_local_geometry() -> io::Result<()> {
    let did = DocumentId::from_u128(1).unwrap();
    let master = MasterId::from_u128(2).unwrap();
    let sid = SlideId::from_u128(3).unwrap();
    let deck = Deck {
        width_pt: 500.,
        height_pt: 500.,
        masters: vec![Master {
            id: master,
            name: "main".into(),
            background: Some(Paint::Theme(ColorToken::Paper)),
            objects: vec![object(4, "母版")],
        }],
        slides: vec![Slide {
            id: sid,
            master: Some(master),
            background: None,
            objects: vec![object(5, "本页")],
            notes: String::new(),
            transition: Default::default(),
            effects: vec![],
        }],
    };
    let list = display::slide(&mut Shaper::new(), did, &deck, 0)?;
    list.validate().unwrap();
    assert_eq!((list.page.width, list.page.height), (500., 500.));
    assert!(
        matches!(&list.items[0].command,DrawCommand::Path(p) if p.fill==Some(Paint::Theme(ColorToken::Paper)))
    );
    let glyphs: Vec<_> = list
        .items
        .iter()
        .filter_map(|i| match (&i.command, &i.anchor) {
            (DrawCommand::Glyphs(g), Some(SourceAnchor::Slide(a))) => {
                Some((a.object, g.text.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        glyphs,
        vec![
            (SlideObjectId::from_u128(4).unwrap(), "母版"),
            (SlideObjectId::from_u128(5).unwrap(), "本页")
        ]
    );
    assert!(list.items.iter().any(|i|matches!(&i.command,DrawCommand::Path(p) if p.path.elements.iter().any(|e|matches!(e,PathElement::Cubic{..})))));
    let def = Deck::default();
    assert!((def.width_pt / def.height_pt - 16. / 9.).abs() < 1e-8);
    let mut deck = deck;
    deck.masters[0].objects[0].kind = ObjectKind::Text(TextRole::Title);
    deck.masters[0].objects[0].paragraphs[0][0].foreground =
        Some(Paint::Theme(ColorToken::Primary));
    let local = &mut deck.slides[0].objects[0];
    local.kind = ObjectKind::Text(TextRole::Title);
    local.paragraphs[0][0].foreground = None;
    local.fill = None;
    let list = display::slide(&mut Shaper::new(), did, &deck, 0)?;
    let glyphs = list
        .items
        .iter()
        .filter_map(|i| {
            if let DrawCommand::Glyphs(r) = &i.command {
                Some((r.text.as_str(), r.paint))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(glyphs, vec![("本页", Paint::Theme(ColorToken::Primary))]);
    Ok(())
}
#[test]
fn block_window_preserves_byte_anchor_and_mixed_run_paints() -> io::Result<()> {
    let document = DocumentId::from_u128(6).unwrap();
    let id = BlockId::from_u128(9).unwrap();
    let doc = Document {
        blocks: vec![
            Block {
                id: BlockId::from_u128(8).unwrap(),
                parent: None,
                content: BlockContent::Source("hidden".into()),
            },
            Block {
                id,
                parent: None,
                content: BlockContent::Paragraph(vec![
                    run("中文", ColorToken::Text),
                    run("office", ColorToken::Primary),
                ]),
            },
        ],
    };
    let page = Rect {
        x: 1.,
        y: 2.,
        width: 123.,
        height: 55.,
    };
    let list = display::blocks(&mut Shaper::new(), document, &doc, 1..2, page)?;
    list.validate().unwrap();
    let mut text = String::new();
    let mut paint = vec![];
    for i in &list.items {
        if let DrawCommand::Glyphs(g) = &i.command {
            assert!(matches!(&i.anchor,Some(SourceAnchor::Text(t)) if t.block==id && t.end==12));
            text.push_str(&g.text);
            paint.push(g.paint);
        }
    }
    assert_eq!(text, "中文office");
    assert_eq!(
        paint,
        vec![
            Paint::Theme(ColorToken::Text),
            Paint::Theme(ColorToken::Primary)
        ]
    );
    Ok(())
}
