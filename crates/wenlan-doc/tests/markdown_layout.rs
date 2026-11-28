use std::io;
use wenlan_doc::{
    markdown::{BlockKind, Document},
    shaping::Shaper,
};
use wenlan_model::{
    Validate,
    drawing::{ColorToken, DrawCommand, Paint, SourceAnchor},
    id::{BlockId, DocumentId},
};

#[test]
fn soft_wrapped_code_keeps_logical_numbers_and_color_unicode_anchors() -> io::Result<()> {
    let mut doc =
        Document::open("```rs\r\nlet welcome = \"中文 welcome again\";\r\n// end\r\n```".into())?;
    let mut s = Shaper::new();
    let id = DocumentId::from_u128(10).unwrap();
    let block = BlockId::from_u128(30).unwrap();
    let wrapped = doc.layout_block(0, id, block, &mut s, 48., true)?;
    wrapped.list.validate().map_err(io::Error::other)?;
    assert!(wrapped.logical_lines.iter().filter(|&&n| n == 1).count() > 1);
    assert!(wrapped.logical_lines.contains(&2));
    let source = doc.source();
    assert!(wrapped.list.items.iter().any(|i|matches!(&i.command,DrawCommand::Glyphs(g) if g.paint==Paint::Theme(ColorToken::SyntaxKeyword))));
    assert!(wrapped.list.items.iter().all(|i|matches!(&i.anchor,Some(SourceAnchor::Text(t)) if t.document==id && t.block==block && source.get(t.start as usize..t.end as usize).is_some())));
    doc.view.soft_wrap = false;
    let plain = doc.layout_block(0, id, block, &mut s, 48., true)?;
    assert_eq!(plain.logical_lines, vec![1, 2]);
    let glyphs = plain
        .list
        .items
        .iter()
        .filter_map(|i| match &i.command {
            DrawCommand::Glyphs(g) => Some(g.text.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert_eq!(glyphs, "let welcome = \"中文 welcome again\";// end");
    Ok(())
}
#[test]
fn math_and_diagram_projection_has_vectors_and_caret_exposes_source() -> io::Result<()> {
    let mut d = Document::open(
        "上下 $\\frac{x}{2}$\n\n$$\n\\sqrt{x}\n$$\n\n~~~mermaid\nflowchart LR\nA --> B\n~~~".into(),
    )?;
    let mut s = Shaper::new();
    let id = DocumentId::from_u128(1).unwrap();
    for (i, kind) in d
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, b)| b.kind != BlockKind::Blank)
        .map(|(i, b)| (i, b.kind.clone()))
        .collect::<Vec<_>>()
    {
        let block = BlockId::from_u128(2 + i as u128).unwrap();
        let print = d.layout_block(i, id, block, &mut s, 360., true)?;
        assert!(print.diagnostics.is_empty(), "{:?}", print.diagnostics);
        print.list.validate().map_err(io::Error::other)?;
        assert!(
            print
                .list
                .items
                .iter()
                .any(|i| matches!(i.command, DrawCommand::Path(_))),
            "{kind:?}"
        );
        if matches!(kind, BlockKind::Fence { .. } | BlockKind::Math) {
            let at = d.blocks()[i].body.start;
            d.select(at, at)?;
            let expanded = d.layout_block(i, id, block, &mut s, 360., false)?;
            assert!(expanded.list.page.height > print.list.page.height);
        }
    }
    Ok(())
}
