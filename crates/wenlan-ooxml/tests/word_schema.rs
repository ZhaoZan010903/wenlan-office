use std::{
    fs,
    io::{Cursor, Result},
};
use wenlan_ooxml::{
    docx::*,
    opc::{Limits, Package},
};

fn w(local: &str) -> Element {
    Element::word(local)
}
fn pos(paragraph: usize, character: usize) -> Position {
    Position {
        paragraph,
        character,
    }
}
#[test]
fn schema_order_settings_native_notes_numbering_tables_and_revisions() -> Result<()> {
    let mut d = Document::new();
    let settings = d.parts.get_mut("word/settings.xml").unwrap();
    settings.push(w("zoom").with_attr("w:percent", "100"));
    settings.push(w("evenAndOddHeaders"));
    settings.push(w("compat"));
    d.set_tracking(true)?;
    let body = d.body_mut();
    *body.child_mut("w", "p").unwrap() = paragraph("甲乙丙");
    d.insert_block(paragraph("丁戊己"))?;
    d.track_replace(
        pos(0, 1),
        pos(1, 1),
        "原生\n测试",
        Reviewer {
            author: "文澜",
            date: "2026-11-27T00:00:00Z",
        },
    )?;
    let mut prop = w("pPrChange")
        .with_attr("w:id", "90")
        .with_attr("w:author", "文澜")
        .with_attr("w:date", "2026-11-27T00:00:00Z");
    prop.push(w("pPr").with(w("jc").with_attr("w:val", "left")));
    d.insert_block(
        w("p")
            .with(
                w("pPr")
                    .with(w("jc").with_attr("w:val", "center"))
                    .with(prop),
            )
            .with(run("段落属性变更")),
    )?;
    let list = d.add_numbering(3, "decimal")?;
    d.insert_block(numbered_paragraph("编号从三开始", list, 0)?)?;
    let mut a = TableCell::text("跨两行");
    a.row_span = 2;
    let mut b = TableCell::text("跨两列");
    b.column_span = 2;
    d.insert_block(table(&[
        vec![a, b],
        vec![TableCell::text("甲"), TableCell::text("乙")],
    ])?)?;
    let foot = d.add_note(false, "脚注内容")?;
    let end = d.add_note(true, "尾注内容")?;
    d.insert_block(w("p").with(run("正文")).with(foot).with(end))?;
    let mut buf = vec![];
    d.write_new(&mut buf)?;
    if let Some(path) = std::env::var_os("WENLAN_TEST_WORD_SCHEMA_OUTPUT") {
        fs::write(path, &buf)?;
    }
    let mut package = Package::open(Cursor::new(buf), Limits::default())?;
    let d = Document::read(&mut package)?;
    let settings = d
        .parts
        .values()
        .find(|s| s.is("w", "settings"))
        .unwrap()
        .elements()
        .map(Element::local)
        .collect::<Vec<_>>();
    assert_eq!(
        settings,
        ["zoom", "trackRevisions", "evenAndOddHeaders", "compat"]
    );
    assert_eq!(d.main.descendants("w", "pPrChange").len(), 1);
    assert_eq!(d.main.descendants("w", "gridSpan").len(), 1);
    assert_eq!(d.main.descendants("w", "vMerge").len(), 2);
    assert_eq!(
        d.main.descendants("w", "tbl")[0]
            .elements()
            .take(2)
            .map(Element::local)
            .collect::<Vec<_>>(),
        ["tblPr", "tblGrid"]
    );
    assert_eq!(d.main.descendants("w", "footnoteReference").len(), 1);
    assert_eq!(d.main.descendants("w", "endnoteReference").len(), 1);
    assert_eq!(d.main.descendants("w", "ins").len(), 3);
    assert_eq!(d.main.descendants("w", "del").len(), 3);
    Ok(())
}

#[test]
fn malformed_field_stories_keep_the_opaque_original_and_block_partial_write() -> Result<()> {
    use wenlan_ooxml::opc::Parts;
    let mut fresh = Document::new();
    fresh.add_xml(
        "header",
        "word/header.xml",
        w("hdr").with(paragraph("header")),
    )?;
    let mut bytes = vec![];
    fresh.write_new(&mut bytes)?;
    let original = bytes;
    for sequence in [
        vec!["begin", "separate", "separate", "end"],
        vec!["separate"],
        vec!["end"],
        vec!["begin"],
    ] {
        let mut p = w("p");
        for tag in sequence {
            p.push(w("r").with(w("fldChar").with_attr("w:fldCharType", tag)))
        }
        let mut base = Package::open(Cursor::new(original.clone()), Limits::default())?;
        let mut parts = Parts::new();
        parts.put(
            "word/header.xml",
            w("hdr")
                .with_attr("xmlns:w", WORD)
                .with(p)
                .xml()
                .into_bytes(),
        )?;
        let mut invalid = vec![];
        base.rewrite(parts, &mut invalid)?;
        let mut source = Package::open(Cursor::new(&invalid), Limits::default())?;
        let mut doc = Document::read(&mut source)?;
        let mut copy = vec![];
        doc.save(&mut source, &mut copy)?;
        assert_eq!(copy, invalid);
        doc.insert_block(paragraph("unrelated edit"))?;
        let mut out = vec![];
        assert!(doc.save(&mut source, &mut out).is_err());
        assert!(out.is_empty());
    }
    Ok(())
}
