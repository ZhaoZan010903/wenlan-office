use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{Cursor, Result},
    path::PathBuf,
};
use wenlan_ooxml::{
    docx::*,
    opc::{Limits, Package, verify_unchanged},
};

fn new_package(d: &Document) -> Result<Package<Cursor<Vec<u8>>>> {
    let mut bytes = vec![];
    d.write_new(&mut bytes)?;
    Package::open(Cursor::new(bytes), Limits::default())
}
fn empty() -> Document {
    let mut d = Document::new();
    d.body_mut()
        .children
        .retain(|c| !c.as_element().is_some_and(|p| p.is("w", "p")));
    d
}
fn w(l: &str) -> Element {
    Element::word(l)
}
fn pos(p: usize, c: usize) -> Position {
    Position {
        paragraph: p,
        character: c,
    }
}
fn reviewer() -> Reviewer<'static> {
    Reviewer {
        author: "审阅人",
        date: "2026-11-26T10:00:00Z",
    }
}
fn texts(root: &Element) -> Vec<String> {
    root.descendants("w", "t")
        .iter()
        .map(|n| n.text())
        .collect()
}
fn normal<'a>(d: &'a Document, n: &str) -> &'a Element {
    d.parts.values().find(|p| p.is("w", n)).unwrap()
}
#[test]
fn word1_tracked_hyperlink_keeps_single_revision_multiple_formats() -> Result<()> {
    let mut d = empty();
    let link = d.add_hyperlink("https://example.org/")?;
    let mut deleted = w("del")
        .with_attr("w:id", "82")
        .with_attr("w:author", "作者");
    deleted.push(w("r").with(w("delText").with_text("甲")));
    deleted.push(
        w("r")
            .with(w("rPr").with(w("b")))
            .with(w("delText").with_text("乙")),
    );
    d.insert_block(w("p").with(hyperlink(&link, [deleted])))?;
    d.set_tracking(true)?;
    let mut p = new_package(&d)?;
    let mut result = Document::read(&mut p)?;
    let h = result.main.descendants("w", "hyperlink")[0];
    assert_eq!(
        result.relation(h.attr("r:id").unwrap()).unwrap().target,
        "https://example.org/"
    );
    assert_eq!(h.descendants("w", "del").len(), 1);
    assert_eq!(h.child("w", "del").unwrap().attr("w:id"), Some("82"));
    assert_eq!(
        h.descendants("w", "delText")
            .iter()
            .map(|v| v.text())
            .collect::<Vec<_>>(),
        ["甲", "乙"]
    );
    assert!(
        h.descendants("w", "r")[1]
            .child("w", "rPr")
            .unwrap()
            .child("w", "b")
            .is_some()
    );
    assert!(
        normal(&result, "settings")
            .child("w", "trackRevisions")
            .is_some()
    );
    result.resolve_revisions(Decision::Reject)?;
    assert_eq!(texts(&result.main), ["甲", "乙"]);
    assert_eq!(result.main.descendants("w", "b").len(), 1);
    result.track_replace(pos(0, 0), pos(0, 2), "", reviewer())?;
    let link = result.main.descendants("w", "hyperlink")[0];
    assert_eq!(link.descendants("w", "del").len(), 1);
    assert_eq!(
        link.descendants("w", "delText")
            .iter()
            .map(|e| e.text())
            .collect::<Vec<_>>(),
        ["甲", "乙"]
    );
    assert_eq!(link.descendants("w", "b").len(), 1);
    Ok(())
}
#[test]
fn word2_overlapping_comment_ranges_span_run_styles() -> Result<()> {
    let mut d = empty();
    d.insert_block(
        w("p")
            .with(run("第一"))
            .with(
                w("r")
                    .with(w("rPr").with(w("b")))
                    .with(w("t").with_text("二")),
            )
            .with(run("三")),
    )?;
    assert_eq!(
        d.add_comment(pos(0, 0), pos(0, 3), reviewer(), "批注 a")?,
        0
    );
    assert_eq!(
        d.add_comment(pos(0, 2), pos(0, 4), reviewer(), "批注 b")?,
        1
    );
    let mut pkg = new_package(&d)?;
    let d = Document::read(&mut pkg)?;
    let root = d.body().child("w", "p").unwrap();
    let order = root
        .elements()
        .map(|n| (n.local(), n.attr("w:id").unwrap_or(""), n.text()))
        .collect::<Vec<_>>();
    let events = order
        .iter()
        .filter(|(l, _, _)| l.starts_with("comment"))
        .map(|(a, b, _)| (*a, *b))
        .collect::<Vec<_>>();
    assert_eq!(
        events,
        [
            ("commentRangeStart", "0"),
            ("commentRangeStart", "1"),
            ("commentRangeEnd", "0"),
            ("commentRangeEnd", "1")
        ]
    );
    assert_eq!(texts(root), ["第一", "二", "三"]);
    let c = normal(&d, "comments");
    assert_eq!(texts(c), ["批注 a", "批注 b"]);
    assert!(
        c.children_named("w", "comment")
            .all(|n| n.attr("w:author") == Some("审阅人"))
    );
    Ok(())
}
#[test]
fn word3_header_footer_variants_page_fields_sections_and_linking() -> Result<()> {
    let mut d = empty();
    let mut s = Section {
        first_page: true,
        width: Some(Twips(16838)),
        height: Some(Twips(23811)),
        ..Section::default()
    };
    for (kind, variant, text) in [
        ("header", "default", "项目 & 审核"),
        ("header", "first", "封面"),
        ("footer", "default", ""),
        ("footer", "even", "双页"),
    ] {
        let mut p = paragraph(text);
        if text.is_empty() {
            p.push(simple_field(" PAGE ", true, "1"));
            p.push(run(" / "));
            p.push(simple_field(" NUMPAGES ", false, "2"))
        }
        let root = w(if kind == "header" { "hdr" } else { "ftr" }).with(p);
        let id = d.add_xml(kind, &format!("word/{kind}-{variant}.xml"), root)?;
        s.bands.insert((kind.into(), variant.into()), id);
    }
    d.parts
        .get_mut("word/settings.xml")
        .unwrap()
        .push(w("evenAndOddHeaders"));
    d.insert_block(w("p").with(w("pPr").with(s.element())))?;
    let second = Section {
        break_type: Some("evenPage".into()),
        orientation: Some("landscape".into()),
        width: s.height,
        height: s.width,
        column_count: Some(2),
        equal_width: Some(false),
        columns: vec![
            Column {
                width: Some(Twips(2201)),
                space: Some(Twips(210)),
            },
            Column {
                width: Some(Twips(3511)),
                space: None,
            },
        ],
        ..Section::default()
    };
    *d.body_mut().child_mut("w", "sectPr").unwrap() = second
        .element()
        .with(w("lnNumType").with_attr("w:countBy", "3"))
        .with(w("pgBorders").with(w("top").with_attr("w:val", "single")));
    d.main.children.insert(
        0,
        Content::Element(w("background").with_attr("w:color", "CDDDFF")),
    );
    let mut p = new_package(&d)?;
    let doc = Document::read(&mut p)?;
    let ss = doc.sections()?;
    assert_eq!(ss.len(), 2);
    assert!(ss[0].first_page);
    assert!(!ss[0].link_to_previous("header", "first"));
    assert!(ss[1].link_to_previous("header", "first"));
    assert_eq!(
        Section::effective_band(&ss, 1, "header", "first"),
        Section::effective_band(&ss, 0, "header", "first")
    );
    assert_eq!(ss[1].break_type.as_deref(), Some("evenPage"));
    assert_eq!(ss[1].columns, second.columns);
    assert_eq!(
        doc.main.descendants("w", "lnNumType")[0].attr("w:countBy"),
        Some("3")
    );
    assert_eq!(doc.main.descendants("w", "pgBorders").len(), 1);
    assert_eq!(
        doc.main.child("w", "background").unwrap().attr("w:color"),
        Some("CDDDFF")
    );
    let fs = doc.fields()?;
    assert_eq!(fs.len(), 2);
    assert!(
        fs.iter()
            .any(|f| f.instruction == " PAGE " && f.cached == "1" && f.locked)
    );
    assert!(
        fs.iter()
            .any(|f| f.instruction == " NUMPAGES " && f.cached == "2")
    );
    assert!(
        normal(&doc, "settings")
            .child("w", "evenAndOddHeaders")
            .is_some()
    );
    Ok(())
}
#[test]
fn word4_new_defaults_word_package_and_exact_integer_units() -> Result<()> {
    let mut p = new_package(&Document::new())?;
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/document.xml",
        "word/_rels/document.xml.rels",
        "word/styles.xml",
        "word/numbering.xml",
    ] {
        assert!(p.names().any(|n| n == name));
    }
    let d = Document::read(&mut p)?;
    let s = &d.sections()?[0];
    assert_eq!(
        (s.width, s.height),
        (Some(Twips(11906)), Some(Twips(16838)))
    );
    assert_eq!(
        s.margins,
        [
            Some(Twips(1440)),
            Some(Twips(1803)),
            Some(Twips(1440)),
            Some(Twips(1803))
        ]
    );
    let st = d.resolved_style(&paragraph(""), &run(""))?;
    assert_eq!(st.east_asia.as_deref(), Some("宋体"));
    assert_eq!(st.size, Some(HalfPoints(21)));
    assert_eq!(HalfPoints(21).emu(), Some(Emu(133350)));
    assert_eq!(Twips(-20).emu(), Some(Emu(-12700)));
    assert!(Twips(i64::MAX).emu().is_none());
    Ok(())
}
#[test]
fn word5_editable_styles_numbering_image_merges_and_break() -> Result<()> {
    let mut d = empty();
    let st = d.parts.get_mut("word/styles.xml").unwrap();
    st.push(
        w("style")
            .with_attr("w:type", "paragraph")
            .with_attr("w:styleId", "Heading2")
            .with(w("basedOn").with_attr("w:val", "Normal"))
            .with(w("pPr").with(w("jc").with_attr("w:val", "center"))),
    );
    st.push(
        w("style")
            .with_attr("w:type", "character")
            .with_attr("w:styleId", "Emphasis")
            .with(w("rPr").with(w("i"))),
    );
    let rp = w("rPr")
        .with(w("rStyle").with_attr("w:val", "Emphasis"))
        .with(w("b"))
        .with(w("color").with_attr("w:val", "234567"))
        .with(w("sz").with_attr("w:val", "28"))
        .with(
            w("rFonts")
                .with_attr("w:eastAsia", "SimSun")
                .with_attr("w:ascii", "Calibri"),
        );
    d.insert_block(
        w("p")
            .with(
                w("pPr")
                    .with(w("pStyle").with_attr("w:val", "Heading2"))
                    .with(w("spacing").with_attr("w:line", "360")),
            )
            .with(w("r").with(rp).with(w("t").with_text("砚页 & Word"))),
    )?;
    let id = d.add_numbering(3, "decimal")?;
    d.insert_block(numbered_paragraph("收集凭证", id, 0)?)?;
    let mut a = TableCell::text("项目");
    a.row_span = 2;
    let mut b = TableCell::text("合计");
    b.column_span = 2;
    d.insert_block(table(&[
        vec![a, b],
        vec![TableCell::text("一"), TableCell::text("二")],
    ])?)?;
    d.insert_block(w("p").with(page_break()))?;
    let id = d.add_image(
        "word/media/image1.png",
        "image/png",
        vec![137, 80, 78, 71, 13, 10, 26, 10],
    )?;
    d.insert_block(w("p").with(image_run(&id, 1, Emu(95250), Emu(95250), "小图")?))?;
    let section = Section {
        orientation: Some("landscape".into()),
        width: Some(Twips(15840)),
        height: Some(Twips(12240)),
        ..Section::default()
    };
    *d.body_mut().child_mut("w", "sectPr").unwrap() = section.element();
    let mut p = new_package(&d)?;
    assert_eq!(
        p.bytes("word/media/image1.png")?,
        [137, 80, 78, 71, 13, 10, 26, 10]
    );
    let d = Document::read(&mut p)?;
    let para = d.body().child("w", "p").unwrap();
    let st = d.resolved_style(para, para.child("w", "r").unwrap())?;
    assert_eq!(st.size, Some(HalfPoints(28)));
    assert_eq!(st.color.as_deref(), Some("234567"));
    assert_eq!(st.east_asia.as_deref(), Some("SimSun"));
    assert_eq!(st.ascii.as_deref(), Some("Calibri"));
    assert_eq!(st.alignment.as_deref(), Some("center"));
    assert!(st.bold && st.italic);
    assert_eq!(para.text(), "砚页 & Word");
    assert_eq!(
        para.descendants("w", "spacing")[0].attr("w:line"),
        Some("360")
    );
    assert_eq!(d.main.descendants("w", "numPr").len(), 1);
    assert_eq!(
        normal(&d, "numbering").descendants("w", "startOverride")[0].attr("w:val"),
        Some("3")
    );
    assert_eq!(d.main.descendants("w", "vMerge").len(), 2);
    assert_eq!(
        d.main.descendants("w", "gridSpan")[0].attr("w:val"),
        Some("2")
    );
    assert_eq!(
        d.main.descendants("w", "br")[0].attr("w:type"),
        Some("page")
    );
    assert_eq!(
        d.main.descendants("a", "blip")[0].attr("r:embed"),
        Some(id.as_str())
    );
    assert_eq!(d.sections()?[0].orientation, section.orientation);
    Ok(())
}
#[test]
fn word6_search_across_character_styles_stops_at_objects_and_paragraphs() {
    let p = w("p")
        .with(run("预算"))
        .with(
            w("r")
                .with(w("rPr").with(w("b")))
                .with(w("t").with_text("说明")),
        )
        .with(w("r").with(w("br")))
        .with(run("说明"));
    let body = w("body").with(p.clone()).with(p);
    assert_eq!(find_body_text(&body, "算说"), [2..4, 11..13]);
    assert!(find_body_text(&body, "明说").is_empty());
    assert_eq!(find_body_text(&body, "说明").len(), 4);
    let mut section = Section::default();
    section.set_authoring_margins([Twips(-20); 4]);
    assert_eq!(section.margins[0], Some(Twips(0)));
}
#[test]
fn style_chain_toggle_false_inheritance_and_direct_overrides() -> Result<()> {
    let mut d = empty();
    let styles = d.parts.get_mut("word/styles.xml").unwrap();
    styles.push(
        w("style")
            .with_attr("w:type", "paragraph")
            .with_attr("w:styleId", "Base")
            .with(w("rPr").with(w("b")).with(w("i"))),
    );
    styles.push(
        w("style")
            .with_attr("w:type", "paragraph")
            .with_attr("w:styleId", "Child")
            .with(w("basedOn").with_attr("w:val", "Base"))
            .with(w("rPr").with(w("b")).with(w("i").with_attr("w:val", "0"))),
    );
    let paragraph = w("p").with(w("pPr").with(w("pStyle").with_attr("w:val", "Child")));
    let a = d.resolved_style(&paragraph, &run("x"))?;
    assert!(!a.bold && a.italic);
    let b = d.resolved_style(
        &paragraph,
        &w("r").with(w("rPr").with(w("b")).with(w("i").with_attr("w:val", "0"))),
    )?;
    assert!(b.bold && !b.italic);
    let styles = d.parts.get_mut("word/styles.xml").unwrap();
    let base = styles
        .elements_mut()
        .find(|s| s.attr("w:styleId") == Some("Base"))
        .unwrap();
    base.push(w("basedOn").with_attr("w:val", "Child"));
    assert!(d.resolved_style(&paragraph, &run("")).is_err());
    Ok(())
}
#[test]
fn protected_bound_package_cannot_be_reconstructed_or_edited_against_wrong_source() -> Result<()> {
    let mut src = Document::new();
    src.parts.get_mut("word/settings.xml").unwrap().push(
        w("documentProtection")
            .with_attr("w:enforcement", "1")
            .with_attr("w:edit", "readOnly"),
    );
    let mut source = new_package(&src)?;
    let mut bound = Document::read(&mut source)?;
    assert!(bound.insert_block(paragraph("变更")).is_err());
    let mut out = vec![];
    assert!(bound.write_new(&mut out).is_err());
    bound
        .parts
        .get_mut("word/settings.xml")
        .unwrap()
        .children
        .clear();
    assert!(bound.save(&mut source, &mut out).is_err());
    assert!(out.is_empty());
    let mut different = new_package(&Document::new())?;
    assert!(bound.save(&mut different, &mut out).is_err());
    assert!(out.is_empty());
    Ok(())
}
#[test]
fn strict_import_namespace_shadowing_utf16_and_untouched_media_are_preserved() -> Result<()> {
    use wenlan_ooxml::opc::Parts;
    let mut parts = Parts::new();
    let name = "Parts/Main.xml";
    parts.rel(
        "",
        "office",
        "http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument",
        name,
    )?;
    parts.content_type(
        name,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
    )?;
    parts.content_type("media/opaque.bin", "application/octet-stream")?;
    parts.put("media/opaque.bin", vec![0, 1, 2, 255])?;
    let xml = "<?xml version='1.0' encoding='UTF-16'?><z:document xmlns:z='http://purl.oclc.org/ooxml/wordprocessingml/main' xmlns:y='urn:extension'><z:body><z:p xmlns:w='urn:local'><z:r><z:t>𠮷&amp;x</z:t></z:r><y:item y:keep='1'/></z:p><z:sectPr><z:pgMar z:top='-240'/></z:sectPr></z:body></z:document>";
    let mut bytes = vec![0xfe, 0xff];
    for c in xml.encode_utf16() {
        bytes.extend_from_slice(&c.to_be_bytes())
    }
    parts.put(name, bytes)?;
    let mut file = vec![];
    parts.finish(&mut file)?;
    let mut pkg = Package::open(Cursor::new(file), Limits::default())?;
    let mut doc = Document::read(&mut pkg)?;
    assert_eq!(doc.sections()?[0].margins[0], Some(Twips(-240)));
    doc.ensure_word_prefix()?;
    doc.body_mut()
        .child_mut("w", "p")
        .unwrap()
        .push(run("新增"));
    let mut copy = vec![];
    doc.save(&mut pkg, &mut copy)?;
    let mut new = Package::open(Cursor::new(copy), Limits::default())?;
    verify_unchanged(&mut pkg, &mut new, &BTreeSet::from([name.into()]))?;
    let raw = new.bytes(name)?;
    assert!(raw.starts_with(&[0xfe, 0xff]));
    let text = String::from_utf16(
        &raw[2..]
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert!(text.contains("<y:item y:keep='1'/>"));
    let reopened = Document::read(&mut new)?;
    assert_eq!(texts(reopened.body()), ["𠮷&x", "新增"]);
    Ok(())
}
#[test]
fn math_floating_shape_references_and_ordinary_complex_fields() -> Result<()> {
    let mut d = empty();
    d.insert_block(paragraph("引用从这里开始"))?;
    d.insert_block(paragraph("跨段终点"))?;
    let id = d.add_bookmark(pos(0, 2), pos(1, 2), "跨段书签")?;
    let foot = d.add_note(false, "脚注正文")?;
    let end = d.add_note(true, "尾注正文")?;
    let mut last = w("p")
        .with(foot)
        .with(end)
        .with(simple_field(" REF 跨段书签 ", true, "引用"))
        .with(simple_field(" TOC \\o \"1-3\" ", false, "目录结果"));
    for (kind, s) in [
        ("begin", ""),
        ("instr", " AUTHOR "),
        ("separate", ""),
        ("value", "审阅人"),
        ("end", ""),
    ] {
        last.push(if kind == "instr" {
            w("r").with(w("instrText").with_text(s))
        } else if kind == "value" {
            run(s)
        } else {
            w("r").with(
                w("fldChar")
                    .with_attr("w:fldCharType", kind)
                    .with_attr("w:fldLock", "true"),
            )
        });
    }
    let eq = Element::from_xml(&format!(
        "<m:oMath xmlns:m=\"{MATH}\"><m:f><m:num><m:r><m:t>x</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f></m:oMath>"
    ))?;
    let eq_xml = eq.xml();
    last.push(eq);
    last.push(floating_text_box(
        42,
        (Emu(210 * EMU_PER_POINT), Emu(-12 * EMU_PER_POINT)),
        (Emu(160 * EMU_PER_POINT), Emu(48 * EMU_PER_POINT)),
        "框内中文",
    )?);
    d.insert_block(last)?;
    let mut p = new_package(&d)?;
    let doc = Document::read(&mut p)?;
    let f = doc.fields()?;
    assert_eq!(f.len(), 3);
    assert!(
        f.iter()
            .any(|f| f.complex && f.instruction == " AUTHOR " && f.cached == "审阅人" && f.locked)
    );
    assert_eq!(doc.main.descendants("m", "oMath")[0].xml(), eq_xml);
    assert_eq!(
        doc.main.descendants("w", "bookmarkEnd")[0].attr("w:id"),
        Some(id.to_string().as_str())
    );
    let a = &doc.floating_objects()?[0];
    assert_eq!(a.y, Some(Emu(-152400)));
    assert!(a.has_text_box);
    for (kind, msg) in [("footnotes", "脚注正文"), ("endnotes", "尾注正文")] {
        assert_eq!(texts(normal(&doc, kind)), [msg])
    }
    Ok(())
}
#[test]
#[ignore = "requires the four external Office 10 Word samples"]
fn physical_word_samples_structures_geometry_revisions_and_byte_roundtrip() -> Result<()> {
    let dir = PathBuf::from(
        std::env::var_os("WENLAN_TEST_OFFICE_SAMPLES").expect("set WENLAN_TEST_OFFICE_SAMPLES"),
    );
    for index in 1..=4 {
        let file = fs::read_dir(&dir)?
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{index:02}-"))
                    && e.path().extension().is_some_and(|e| e == "docx")
            })
            .unwrap()
            .path();
        let mut package = Package::open(File::open(&file)?, Limits::default())?;
        let doc = Document::read(&mut package)?;
        let sections = doc.sections()?;
        let frames = doc.floating_objects()?;
        let math = doc.main.descendants("m", "oMath");
        match index {
            1 | 2 => {
                assert_eq!(sections.len(), index);
                assert_eq!(math.len(), index);
                assert_eq!(frames.len(), index);
                let s = &sections[0];
                assert_eq!(
                    (s.width, s.height),
                    (Some(Twips(11906)), Some(Twips(16838)))
                );
                assert_eq!(s.margins, [Some(Twips(1440)); 4]);
                for f in frames {
                    assert_eq!(
                        (f.x, f.y, f.width, f.height),
                        (
                            Some(Emu(2667000)),
                            Some(Emu(152400)),
                            Emu(2032000),
                            Emu(609600)
                        )
                    );
                    assert!(f.has_text_box);
                }
            }
            3 => {
                assert_eq!(doc.main.descendants("w", "ins").len(), 1);
                assert_eq!(doc.main.descendants("w", "del").len(), 1);
                for (decision, expected) in [
                    (Decision::Accept, "Revised body"),
                    (Decision::Reject, "Original body"),
                ] {
                    let mut d = doc.clone();
                    d.resolve_revisions(decision)?;
                    let mut bytes = vec![];
                    d.save(&mut package, &mut bytes)?;
                    let mut new = Package::open(Cursor::new(bytes), Limits::default())?;
                    verify_unchanged(
                        &mut package,
                        &mut new,
                        &BTreeSet::from([d.main_name.clone()]),
                    )?;
                    let d = Document::read(&mut new)?;
                    assert_eq!(d.body().child("w", "p").unwrap().text(), expected);
                    assert!(d.main.descendants("w", "ins").is_empty());
                    assert!(d.main.descendants("w", "del").is_empty());
                }
            }
            4 => assert_eq!(doc.main.descendants("w", "tbl").len(), 1),
            _ => unreachable!(),
        }
        let mut bytes = vec![];
        doc.save(&mut package, &mut bytes)?;
        assert_eq!(fs::read(&file)?, bytes);
        let mut second = Package::open(Cursor::new(bytes), Limits::default())?;
        verify_unchanged(&mut package, &mut second, &BTreeSet::new())?;
        assert_eq!(Document::read(&mut second)?.main.xml(), doc.main.xml());
        eprintln!(
            "verified {:?}: {} sections, {} math, {} native anchors",
            file.file_name().unwrap(),
            sections.len(),
            math.len(),
            doc.floating_objects()?.len()
        );
    }
    Ok(())
}
