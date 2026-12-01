//! Native OOXML regression fixtures are produced in memory and reopened through OPC.
use std::io::{self, Cursor};
use wenlan_calc::{
    Scalar,
    style::{Border, Horizontal, Side},
};
use wenlan_model::id::SheetId;
use wenlan_ooxml::{
    docx::{self, Document, Element},
    opc::{Package, Parts},
    xlsx::{Cell, Spreadsheet, Worksheet},
};
const SHEET: &str = "xl/worksheets/sheet1.xml";
fn stage() -> io::Result<Vec<u8>> {
    let mut sheet = Worksheet::new(SheetId::from_u128(1).unwrap(), "财报", SHEET);
    sheet.set("A1", Cell::new(Scalar::Number(1.)))?;
    sheet.set("D2", Cell::new(Scalar::Number(2.)))?;
    let mut bytes = vec![];
    Spreadsheet::new(sheet).write(&mut bytes)?;
    Ok(bytes)
}
fn rewrite(
    bytes: &[u8],
    edits: impl FnOnce(&mut Package<Cursor<&[u8]>>, &mut Parts) -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    let mut p = Package::open(Cursor::new(bytes), Default::default())?;
    let mut parts = Parts::new();
    edits(&mut p, &mut parts)?;
    let mut out = vec![];
    p.rewrite(parts, &mut out)?;
    Ok(out)
}
#[test]
fn metadata_cells_survive_regular_edit_and_protected_target_is_rejected() -> io::Result<()> {
    let bytes = rewrite(&stage()?, |p, parts| {
        let raw = String::from_utf8(p.bytes(SHEET)?)
            .unwrap()
            .replace("r=\"D2\"", "r=\"D2\" cm=\"1\" vm=\"3\"");
        parts.put(SHEET, raw.into_bytes())
    })?;
    let mut p = Package::open(Cursor::new(&bytes), Default::default())?;
    let mut book = Spreadsheet::read(&mut p)?;
    book.sheets[0].set("A1", Cell::new(Scalar::Number(88.)))?;
    let mut out = vec![];
    book.save(&mut p, &mut out)?;
    let mut saved = Package::open(Cursor::new(out), Default::default())?;
    let xml = String::from_utf8(saved.bytes(SHEET)?).unwrap();
    assert!(xml.contains(r#"r="D2" cm="1" vm="3""#));
    assert!(xml.contains(">88<"));
    book.sheets[0].set("D2", Cell::new(Scalar::Number(99.)))?;
    assert!(book.save(&mut p, vec![]).is_err());
    Ok(())
}
#[test]
fn theme_index_order_tint_fill_patterns_alignment_and_border() -> io::Result<()> {
    let bytes = rewrite(&stage()?, |p, parts| {
        parts.content_type(
            "xl/theme/theme1.xml",
            "application/vnd.openxmlformats-officedocument.theme+xml",
        )?;
        parts.rel(
            "xl/workbook.xml",
            "rTheme",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
            "xl/theme/theme1.xml",
        )?;
        let theme = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="测试"><a:themeElements><a:clrScheme name="报表"><a:dk1><a:sysClr val="windowText" lastClr="102030"/></a:dk1><a:lt1><a:srgbClr val="F7F8F9"/></a:lt1><a:accent1><a:srgbClr val="0000FF"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#;
        parts.put("xl/theme/theme1.xml", theme.as_bytes().to_vec())?;
        let s = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><color theme="0"/></font><font><color theme="1"/></font></fonts><fills count="4"><fill><patternFill patternType="none"><fgColor rgb="FFFF0000"/></patternFill></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor theme="4" tint="0.5"/></patternFill></fill><fill><gradientFill><stop position="0"><color indexed="0"/></stop></gradientFill></fill></fills><borders count="1"><border><bottom style="dashed"><color indexed="0"/></bottom></border></borders><cellXfs count="4"><xf fontId="0" fillId="0"/><xf fontId="1" fillId="1"/><xf fontId="0" fillId="2" borderId="0"><alignment horizontal="justify" wrapText="1" indent="2" textRotation="45" shrinkToFit="1"/></xf><xf fontId="0" fillId="3"/></cellXfs><colors><indexedColors><rgbColor rgb="FF123456"/></indexedColors></colors></styleSheet>"#;
        parts.put("xl/styles.xml", s.as_bytes().to_vec())?;
        let raw=String::from_utf8(p.bytes("xl/workbook.xml")?).unwrap().replace("<sheets>",r#"<workbookPr date1904="1"/><sheets>"#).replace("</workbook>",r#"<definedNames><definedName name="金额">财报!$A$1</definedName></definedNames></workbook>"#);
        parts.put("xl/workbook.xml", raw.into_bytes())
    })?;
    let mut p = Package::open(Cursor::new(bytes), Default::default())?;
    let book = Spreadsheet::read(&mut p)?;
    assert!(book.date1904);
    assert!(book.defined_names.iter().any(|(_, n, _)| n == "金额"));
    let styles = &book.styles;
    assert_eq!(styles[0].style.fill, None);
    assert_eq!(styles[1].style.fill, None);
    assert_eq!(styles[0].style.color, Some([247, 248, 249]));
    assert_eq!(styles[1].style.color, Some([16, 32, 48]));
    let st = &styles[2].style;
    assert_eq!(st.fill, Some([128, 128, 255]));
    assert_eq!(st.wrap_text, Some(true));
    assert_eq!(st.rotation, Some(45));
    assert_eq!(st.indent, Some(2));
    assert_eq!(st.horizontal, Some(Horizontal::Justify));
    assert_eq!(st.shrink_to_fit, Some(true));
    assert_eq!(st.borders.as_ref().unwrap()[&Side::Bottom], Border::Dashed);
    assert_eq!(
        st.border_colors.as_ref().unwrap()[&Side::Bottom],
        [18, 52, 86]
    );
    assert_eq!(styles[3].style.fill, Some([18, 52, 86]));
    Ok(())
}
#[test]
fn word_splice_and_split_preserve_styles_and_bookmarks_and_tracking() -> io::Result<()> {
    let mut doc = Document::new();
    let mut p = Element::word("p");
    p.push(
        Element::word("bookmarkStart")
            .with_attr("w:id", "31")
            .with_attr("w:name", "amt"),
    );
    let mut first = docx::run("甲方");
    first.children.insert(
        0,
        docx::Content::Element(Element::word("rPr").with(Element::word("b"))),
    );
    p.push(first);
    p.push(docx::run("乙方"));
    p.push(Element::word("bookmarkEnd").with_attr("w:id", "31"));
    *doc.body_mut().child_mut("w", "p").unwrap() = p;
    assert_eq!(doc.replace_text_in_body("方乙", "公司", true, true)?, 1);
    let xml = doc.main.xml();
    assert!(xml.contains("甲公司") && xml.contains("bookmarkStart") && xml.contains("w:b"));
    let p = doc.body_mut().elements_mut().next().unwrap();
    let mut tail = p.clone();
    Document::divide_paragraph(p, &mut tail, 3..3)?;
    doc.insert_block_at(1, tail)?;
    doc.merge_paragraphs(0)?;
    assert_eq!(doc.main.descendants("w", "bookmarkStart").len(), 1);
    assert_eq!(doc.main.descendants("w", "bookmarkEnd").len(), 1);
    let mut tracked = Document::new();
    tracked.insert_block(docx::paragraph("A增减B"))?;
    tracked.set_tracking(true)?;
    assert_eq!(tracked.replace_text_in_body("增减", "增长", true, true)?, 1);
    assert!(!tracked.main.descendants("w", "ins").is_empty());
    assert!(!tracked.main.descendants("w", "del").is_empty());
    Ok(())
}

#[test]
fn modern_excel_array_caches_are_read_only_results_and_preserve_other_parts() -> io::Result<()> {
    use wenlan_calc::GridRead;
    let mut sheet = Worksheet::new(SheetId::from_u128(88).unwrap(), "财报", SHEET);
    sheet.set("A1", Cell::formula("=SEQUENCE(1,3)", Scalar::Number(1.)))?;
    sheet.set("B1", Cell::new(Scalar::Number(2.)))?;
    sheet.set("C1", Cell::new(Scalar::Number(3.)))?;
    sheet.set("E1", Cell::new(Scalar::Number(4.)))?;
    let mut bytes = vec![];
    Spreadsheet::new(sheet).write(&mut bytes)?;
    let bytes = rewrite(&bytes, |p, parts| {
        let xml = String::from_utf8(p.bytes(SHEET)?).unwrap();
        assert!(xml.contains("_xlfn.SEQUENCE"));
        parts.put(
            SHEET,
            xml.replace(
                r#"ref="A1">_xlfn.SEQUENCE"#,
                r#"ref="A1:C1">_xlfn.SEQUENCE"#,
            )
            .into_bytes(),
        )
    })?;
    let mut pkg = Package::open(Cursor::new(&bytes), Default::default())?;
    let metadata = pkg.bytes("xl/metadata.xml")?;
    let mut data = Spreadsheet::read(&mut pkg)?;
    let calc = data.formula_book()?;
    let id = data.sheets[0].id;
    assert_eq!(calc.cell(id, 0, 2), Scalar::Number(3.));
    assert_eq!(calc.spill_owner(id, 0, 1), Some((0, 0)));
    data.sheets[0].set("E1", Cell::new(Scalar::Number(5.)))?;
    let mut copy = vec![];
    data.save(&mut pkg, &mut copy)?;
    let mut saved = Package::open(Cursor::new(copy), Default::default())?;
    assert_eq!(metadata, saved.bytes("xl/metadata.xml")?);
    let raw = String::from_utf8(saved.bytes(SHEET)?).unwrap();
    assert!(raw.contains(r#"ref="A1:C1">_xlfn.SEQUENCE"#));
    let again = Spreadsheet::read(&mut saved)?;
    assert_eq!(again.formula_book()?.cell(id, 0, 4), Scalar::Number(5.));
    Ok(())
}
#[test]
fn tracked_and_plain_multiline_replacement_keep_unrelated_paragraph_content() -> io::Result<()> {
    for tracked in [false, true] {
        let mut doc = Document::new();
        *doc.body_mut().child_mut("w", "p").unwrap() = Element::from_xml(
            r#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:r><w:rPr><w:b/></w:rPr><w:t>甲X</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>乙X丙</w:t></w:r></w:p>"#,
        )?;
        doc.set_tracking(tracked)?;
        assert_eq!(doc.replace_text_in_body("X", "财\r\n报", true, true)?, 2);
        let current = doc
            .body()
            .children_named("w", "p")
            .map(|p| {
                p.descendants("w", "t")
                    .into_iter()
                    .map(Element::text)
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        assert_eq!(current, ["甲财", "报乙财", "报丙"]);
        assert!(
            doc.body()
                .children_named("w", "p")
                .last()
                .unwrap()
                .descendants("w", "i")
                .len()
                > 0
        );
    }
    Ok(())
}

#[test]
fn standard_spreadsheet_entry_points_preserve_epoch_scoped_names_and_color_stops() -> io::Result<()>
{
    use wenlan_calc::{
        GridRead, Rect,
        color_scale::{ColorScale, Threshold},
    };
    use wenlan_ooxml::xlsx::Conditional;
    let id = SheetId::from_u128(818).unwrap();
    let mut s = Worksheet::new(id, "财 报", SHEET);
    s.set("A1", Cell::new(Scalar::Number(0.)))?;
    s.set("A2", Cell::new(Scalar::Number(3.)))?;
    s.set("B1", Cell::formula("=YEAR(日初)+SUM(费率)", Scalar::Blank))?;
    s.set(
        "C1",
        Cell::formula("=DATE(1904,1,1)+WEEKDAY(日初,2)", Scalar::Blank),
    )?;
    s.conditions.push(Conditional {
        ranges: vec![Rect::new(0, 0, 1, 0).unwrap()],
        kind: "colorScale".into(),
        operator: None,
        dxf: None,
        priority: 7,
        formulas: vec![],
        stop_if_true: false,
    });
    let stops = vec![
        (Threshold::Minimum, [5, 38, 97]),
        (Threshold::Percentile(60.), [80, 160, 210]),
        (Threshold::Maximum, [130, 0, 0]),
    ];
    s.color_scales.insert(
        7,
        ColorScale {
            distribution: Default::default(),
            resolved: vec![],
            stops: stops.clone(),
        },
    );
    let mut b = Spreadsheet::new(s);
    b.date1904 = true;
    b.iteration = Some((125, 0.0001));
    b.defined_names = vec![
        (None, "日初".into(), "'财 报'!$A$1".into()),
        (Some(id), "费率".into(), "'财 报'!$A$1:$A$2".into()),
    ];
    let mut bytes = Vec::new();
    b.write(&mut bytes)?;
    for pass in 0..2 {
        let mut pkg = Package::open(Cursor::new(&bytes), Default::default())?;
        let book = Spreadsheet::read(&mut pkg)?;
        let calc = book.formula_book()?;
        assert_eq!(calc.cell(id, 0, 1), Scalar::Number(1907.));
        assert_eq!(calc.cell(id, 0, 2), Scalar::Number(5.));
        assert!(book.date1904);
        assert_eq!(book.iteration, b.iteration);
        assert_eq!(book.defined_names, b.defined_names);
        assert_eq!(book.sheets[0].color_scales[&7].stops, stops);
        if pass == 0 {
            let mut new = vec![];
            book.export_new(&mut new)?;
            bytes = new;
        }
    }
    Ok(())
}

#[test]
fn rich_run_offsets_after_tabs_and_breaks_retain_native_objects() -> io::Result<()> {
    let mut p = Element::from_xml(
        r#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:r><w:rPr><w:i/></w:rPr><w:t>甲</w:t><w:tab/><w:t>乙</w:t><w:br/><w:t>丙</w:t></w:r></w:p>"#,
    )?;
    assert_eq!(Document::paragraph_text(&p), "甲\t乙\n丙");
    Document::style_range(&mut p, 4..7, &mut |r| {
        r.child_mut("w", "rPr").unwrap().push(Element::word("b"));
        Ok(())
    })?;
    let bold = p
        .children_named("w", "r")
        .find(|r| r.child("w", "rPr").unwrap().child("w", "b").is_some())
        .unwrap();
    assert_eq!(Document::paragraph_text(bold), "乙");
    Document::splice_text(&mut p, 8..11, "新\t段")?;
    assert_eq!(Document::paragraph_text(&p), "甲\t乙\n新\t段");
    assert_eq!(p.descendants("w", "tab").len(), 2);
    assert_eq!(p.descendants("w", "br").len(), 1);
    let mut tail = p.clone();
    Document::divide_paragraph(&mut p, &mut tail, 8..8)?;
    assert_eq!(Document::paragraph_text(&p), "甲\t乙\n");
    assert_eq!(Document::paragraph_text(&tail), "新\t段");
    Ok(())
}

#[test]
fn editing_the_visible_compatibility_branch_preserves_unselected_markup() -> io::Result<()> {
    let mut p = Element::from_xml(
        r#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:AlternateContent><mc:Choice Requires="future"><w:r><w:t>原始</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>可见</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>"#,
    )?;
    assert_eq!(Document::paragraph_text(&p), "可见");
    Document::splice_text(&mut p, 0..6, "显示")?;
    assert_eq!(Document::paragraph_text(&p), "显示");
    assert_eq!(
        p.descendants("mc", "Choice")[0].descendants("w", "t")[0].text(),
        "原始"
    );
    Ok(())
}

#[test]
fn cell_story_maps_soft_breaks_and_rejects_edits_through_nested_tables() -> io::Result<()> {
    use wenlan_ooxml::docx::Position;
    let mut tc = Element::from_xml(
        r#"<w:tc xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>甲</w:t><w:br/><w:t>乙</w:t></w:r></w:p><w:tbl/><w:p><w:r><w:t>丙</w:t></w:r></w:p></w:tc>"#,
    )?;
    assert_eq!(
        Document::story_position(&tc, 4)?,
        Position {
            paragraph: 0,
            character: 2
        }
    );
    assert_eq!(
        Document::story_position(&tc, 8)?,
        Position {
            paragraph: 1,
            character: 0
        }
    );
    let before = tc.clone();
    assert!(Document::splice_cell_text(&mut tc, 4..8, "换").is_err());
    assert_eq!(tc, before);
    assert!(Document::splice_cell_text(&mut tc, 1..4, "换").is_err());
    assert_eq!(tc, before);
    Ok(())
}
