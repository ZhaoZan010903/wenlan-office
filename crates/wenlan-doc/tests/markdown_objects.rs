use std::io;
use wenlan_doc::{markdown::Document, shaping::Shaper};
use wenlan_model::{
    Validate,
    drawing::DrawCommand,
    id::{AssetId, BlockId, DocumentId},
};

#[test]
fn local_image_has_exact_bounds_and_even_empty_alt_breaks_search() -> io::Result<()> {
    let raw = "# h\n\nA![](fig.png)B ~~删~~";
    let mut doc = Document::open(raw.into())?;
    assert!(doc.search("AB", true).is_empty());
    let i = doc.block_at(raw.find('A').unwrap());
    let art = AssetId::from_u128(5).unwrap();
    doc.bind_image("fig.png", art, 800., 400.)?;
    let mut shaper = Shaper::new();
    let laid = doc.layout_block(
        i,
        DocumentId::from_u128(1).unwrap(),
        BlockId::from_u128(2).unwrap(),
        &mut shaper,
        240.,
        true,
    )?;
    assert!(laid.diagnostics.is_empty());
    laid.list.validate().map_err(io::Error::other)?;
    assert!(laid.list.items.iter().any(|it|matches!(&it.command,DrawCommand::Image(image) if image.asset==art && image.destination.width==240. && image.destination.height==120.)));
    assert!(
        laid.list
            .items
            .iter()
            .any(|it| matches!(&it.command, DrawCommand::Path(_)))
    );
    let at = raw.find("fig").unwrap();
    doc.select(at, at)?;
    assert!(doc.visible(i..i + 1)?[0].text.contains("![](fig.png)"));
    Ok(())
}
#[test]
fn table_header_insert_and_cjk_width_preserve_delimiter_structure() -> io::Result<()> {
    let raw = "| 名称 | A |\r\n| --- | --- |\n| B | 英文 |";
    let mut d = Document::open(raw.into())?;
    d.select(2, 2)?;
    d.table_insert_below()?;
    assert!(
        d.source()
            .starts_with("| 名称 | A |\r\n| --- | --- |\r\n|   |   |\n")
    );
    d.undo()?;
    let laid = d.layout_block(
        0,
        DocumentId::from_u128(42).unwrap(),
        BlockId::from_u128(333).unwrap(),
        &mut Shaper::new(),
        240.,
        true,
    )?;
    laid.list.validate().map_err(io::Error::other)?;
    assert_eq!(laid.logical_lines, vec![0, 2]);
    assert_eq!(
        laid.list
            .items
            .iter()
            .filter(|it| matches!(it.command, DrawCommand::Path(_)))
            .count(),
        4
    );
    let text = laid
        .list
        .items
        .iter()
        .filter_map(|it| {
            if let DrawCommand::Glyphs(g) = &it.command {
                Some(g.text.as_str())
            } else {
                None
            }
        })
        .collect::<String>();
    assert!(text.contains("名称"));
    assert!(text.contains("英文"));
    d.align_pipes()?;
    assert_eq!(
        d.source(),
        "| 名称 | A    |\r\n| ---  | ---  |\n| B    | 英文 |"
    );
    Ok(())
}
