use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Cursor},
    path::PathBuf,
};
use wenlan_ooxml::{
    csv,
    docx::{Content, Decision, Document, Element, paragraph, run},
    opc::{Limits, Package, Parts, verify_unchanged},
    word_workflows::{
        DifferenceKind, compare, compare_packages, comparison_report, mail_merge,
        tracked_comparison, tracked_package_comparison,
    },
};
fn w(tag: &str) -> Element {
    Element::word(tag)
}
fn source(mut blocks: Vec<Element>) -> Document {
    let mut doc = Document::new();
    let section = doc.body().child("w", "sectPr").unwrap().clone();
    let b = doc.body_mut();
    b.children.clear();
    blocks.push(section);
    for e in blocks {
        b.push(e);
    }
    doc
}
fn csv_data(s: &str) -> csv::Document {
    csv::Document::read_auto(s.as_bytes(), None, Default::default()).unwrap()
}
fn field(name: &str) -> Element {
    w("fldSimple")
        .with_attr("w:instr", format!(" MERGEFIELD \"{name}\" "))
        .with(run("cached"))
}
fn package(bytes: Vec<u8>) -> Package<Cursor<Vec<u8>>> {
    Package::open(Cursor::new(bytes), Limits::default()).unwrap()
}
fn build(d: &Document) -> Vec<u8> {
    let mut buf = Vec::new();
    d.write_new(&mut buf).unwrap();
    buf
}
fn text(doc: &Document) -> Vec<String> {
    doc.body()
        .children_named("w", "p")
        .map(|p| {
            p.descendants("w", "t")
                .into_iter()
                .map(Element::text)
                .collect()
        })
        .collect()
}
fn marker(kind: &str) -> Element {
    w("r").with(w("fldChar").with_attr("w:fldCharType", kind))
}
fn set_first(doc: &mut Document, txt: &str) {
    let p = doc.body_mut().child_mut("w", "p").unwrap();
    let old = p.descendants("w", "rPr").first().map(|e| (*e).clone());
    p.children
        .retain(|c| c.as_element().is_some_and(|e| e.is("w", "pPr")));
    let mut r = run(txt);
    if let Some(old) = old {
        r.children.insert(0, Content::Element(old))
    }
    p.push(r)
}

#[test]
fn recipients_select_duplicate_reorder_and_rebind_native_ids_without_changing_template() {
    let complex = w("p")
        .with(marker("begin"))
        .with(w("r").with(w("instrText").with_text(" MERGE")))
        .with(w("r").with(w("instrText").with_text("FIELD \"公司 名\" \\* MERGEFORMAT ")))
        .with(marker("separate"))
        .with(
            w("r")
                .with(w("rPr").with(w("b")))
                .with(w("t").with_text("placeholder")),
        )
        .with(marker("end"));
    let mark = w("p")
        .with(
            w("bookmarkStart")
                .with_attr("w:id", "41")
                .with_attr("w:name", "recipient"),
        )
        .with(field("姓名"))
        .with(
            w("hyperlink")
                .with_attr("w:anchor", "recipient")
                .with(run("back")),
        );
    let reference = w("p").with(w("bookmarkEnd").with_attr("w:id", "41")).with(
        w("fldSimple")
            .with_attr("w:instr", " REF recipient \\h ")
            .with(run("cached")),
    );
    let doc = source(vec![mark, complex, reference]);
    let recipients = csv_data("姓名\t公司 名\r\n林岚\t松木\r\n\"Li, Li\"\t\"A&B\r\nResearch\"");
    let merged = mail_merge(&doc, &recipients, &[1, 0, 1]).unwrap();
    let mut zip = package(build(&merged));
    let reopened = Document::read(&mut zip).unwrap();
    assert!(doc.body().xml().contains("MERGEFIELD"));
    assert_eq!(reopened.body().descendants("w", "sectPr").len(), 3);
    assert_eq!(reopened.body().descendants("w", "b").len(), 3);
    assert_eq!(reopened.body().descendants("w", "br").len(), 2);
    assert_eq!(reopened.body().descendants("w", "instrText").len(), 0);
    let marks = reopened.body().descendants("w", "bookmarkStart");
    assert_eq!(
        marks
            .iter()
            .map(|e| e.attr("w:name"))
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    for (i, m) in marks.iter().enumerate() {
        assert_eq!(
            m.attr("w:id"),
            reopened.body().descendants("w", "bookmarkEnd")[i].attr("w:id")
        );
        let name = m.attr("w:name").unwrap();
        assert_eq!(
            Some(name),
            reopened.body().descendants("w", "hyperlink")[i].attr("w:anchor")
        );
        assert_eq!(
            reopened.body().descendants("w", "fldSimple")[i].attr("w:instr"),
            Some(format!(" REF {name} \\h ").as_str())
        );
    }
    assert_eq!(
        text(&reopened)
            .iter()
            .filter(|s| s.contains("Li, Li"))
            .count(),
        2
    );
    assert!(text(&reopened).iter().any(|s| s.contains("林岚")));
}

#[test]
fn invalid_schemas_selections_and_unsafe_merge_fields_refuse_without_mutation() {
    let doc = source(vec![w("p").with(field("姓名"))]);
    for data in ["姓名,姓名\nA,B", "X\n张", "姓名,City\n张", "姓名\n"] {
        assert!(mail_merge(&doc, &csv_data(data), &[0]).is_err(), "{data}");
    }
    let rows = csv_data("姓名\n張");
    assert!(mail_merge(&doc, &rows, &[]).is_err());
    assert!(mail_merge(&doc, &rows, &[1]).is_err());
    let original = doc.body().xml();
    for block in [
        w("p").with(field("姓名").with_attr("w:fldLock", "true")),
        w("p")
            .with(marker("begin"))
            .with(w("r").with(w("instrText").with_text("MERGEFIELD 姓名"))),
        w("p").with(w("pPr").with(w("sectPr"))),
        w("p").with(w("commentReference").with_attr("w:id", "2")),
    ] {
        let mut unsafe_template = doc.clone();
        unsafe_template.insert_block(block).unwrap();
        assert!(mail_merge(&unsafe_template, &rows, &[0, 0]).is_err());
    }
    assert_eq!(doc.body().xml(), original);
}

#[test]
fn table_recipients_materialize_values_and_detach_the_template_data_source() {
    let mut doc = source(vec![
        w("tbl")
            .with(w("tblGrid").with(w("gridCol")))
            .with(w("tr").with(w("tc").with(w("p").with(field("Name"))))),
    ]);
    let settings = doc.parts.get_mut("word/settings.xml").unwrap();
    settings.push(w("mailMerge").with(w("mainDocumentType").with_attr("w:val", "formLetters")));
    let merged = mail_merge(&doc, &csv_data("Name\nA\nB"), &[0, 1]).unwrap();
    assert!(
        merged.parts["word/settings.xml"]
            .child("w", "mailMerge")
            .is_none()
    );
    assert!(
        doc.parts["word/settings.xml"]
            .child("w", "mailMerge")
            .is_some()
    );
    let mut pkg = package(build(&merged));
    let actual = Document::read(&mut pkg).unwrap();
    let tables = actual.body().descendants("w", "tbl");
    assert_eq!(tables.len(), 2);
    assert_eq!(tables[0].text(), "A");
    assert_eq!(tables[1].text(), "B");
}

#[test]
fn split_merge_instruction_in_shared_header_cannot_publish_stale_recipient() {
    let mut doc = source(vec![w("p").with(field("Name"))]);
    let header = w("hdr").with(
        w("p")
            .with(marker("begin"))
            .with(w("r").with(w("instrText").with_text(" MERGE")))
            .with(w("r").with(w("instrText").with_text("FIELD Name ")))
            .with(marker("separate"))
            .with(run("stale header"))
            .with(marker("end")),
    );
    doc.add_xml("header", "word/header1.xml", header).unwrap();
    let error = mail_merge(&doc, &csv_data("Name\n林"), &[0]).err().unwrap();
    assert!(error.to_string().contains("auxiliary MERGEFIELD"));
}

#[test]
fn reversible_word_compare_preserves_adjacent_styles_and_non_bmp_text() {
    let a = source(vec![
        w("p")
            .with(run("左边🙂"))
            .with(
                w("r")
                    .with(w("rPr").with(w("b")))
                    .with(w("t").with_text("旧甲")),
            )
            .with(run("后缀")),
    ]);
    let mut b = a.clone();
    let p = b.body_mut().child_mut("w", "p").unwrap();
    p.elements_mut()
        .nth(1)
        .unwrap()
        .child_mut("w", "t")
        .unwrap()
        .set_text("新乙");
    assert!(compare(&a, &a).is_empty());
    let changes = compare(&a, &b);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, DifferenceKind::Text);
    let report = comparison_report(&changes);
    let mut report_pkg = package(build(&report));
    let report = Document::read(&mut report_pkg).unwrap();
    assert_eq!(report.body().descendants("w", "tr").len(), 2);
    let review = tracked_comparison(&a, &b, "审阅人").unwrap();
    assert_eq!(review.body().descendants("w", "ins").len(), 1);
    assert_eq!(review.body().descendants("w", "del").len(), 1);
    let bytes = build(&review);
    for (choice, expected) in [(Decision::Accept, &b), (Decision::Reject, &a)] {
        let mut actual = Document::read(&mut package(bytes.clone())).unwrap();
        actual.resolve_revisions(choice).unwrap();
        assert_eq!(text(&actual), text(expected));
        assert_eq!(actual.body().descendants("w", "b").len(), 1);
    }
    let mut l = package(build(&a));
    let mut r = package(build(&b));
    let mut out = vec![];
    tracked_package_comparison(&mut l, &mut r, "审阅人", &mut out).unwrap();
    let mut merged = package(out);
    verify_unchanged(
        &mut r,
        &mut merged,
        &BTreeSet::from(["word/document.xml".to_string()]),
    )
    .unwrap();
}

#[test]
fn differences_align_inserted_paragraphs_and_explain_format_changes() {
    let a = source(vec![paragraph("一"), paragraph("二"), paragraph("三")]);
    let b = source(vec![
        paragraph("一"),
        paragraph("加"),
        paragraph("二"),
        paragraph("三"),
    ]);
    let result = compare(&a, &b);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].kind, DifferenceKind::Added);
    assert_eq!(result[0].after, "加");
    assert_eq!(result[0].revised_block, Some(2));
    assert!(tracked_comparison(&a, &b, "审阅").is_err());
    let mut b = a.clone();
    let run = b
        .body_mut()
        .child_mut("w", "p")
        .unwrap()
        .child_mut("w", "r")
        .unwrap();
    run.children
        .insert(0, Content::Element(w("rPr").with(w("b"))));
    let result = compare(&a, &b);
    assert_eq!(result[0].kind, DifferenceKind::Formatting);
    assert!(result[0].after.contains("w:b"));
    assert_eq!(
        tracked_comparison(&a, &b, "审阅")
            .unwrap()
            .body()
            .descendants("w", "delText")[0]
            .text(),
        "一"
    );
}

#[test]
fn field_or_opaque_resource_changes_require_comparison_table() {
    let a = source(vec![
        w("p")
            .with(marker("begin"))
            .with(w("r").with(w("instrText").with_text(" PAGE ")))
            .with(marker("separate"))
            .with(run("1"))
            .with(marker("end"))
            .with(run(" after")),
    ]);
    let mut b = a.clone();
    b.body_mut()
        .child_mut("w", "p")
        .unwrap()
        .elements_mut()
        .nth(3)
        .unwrap()
        .child_mut("w", "t")
        .unwrap()
        .set_text("19");
    assert!(tracked_comparison(&a, &b, "tester").is_err());
    let mut plain = source(vec![paragraph("photo")]);
    plain
        .add_image("word/media/unused.png", "image/png", vec![1, 2, 3])
        .unwrap();
    let mut x = package(build(&plain));
    let mut y = package(build(&plain));
    let mut edits = Parts::new();
    edits.put("word/media/unused.png", vec![1, 7, 9]).unwrap();
    let mut bytes = vec![];
    y.rewrite(edits, &mut bytes).unwrap();
    let mut y = package(bytes);
    let changes = compare_packages(&mut x, &mut y).unwrap();
    assert_eq!(changes.len(), 1);
    assert!(changes[0].before.contains("word/media/unused.png"));
    assert_ne!(changes[0].before, changes[0].after);
    let mut out = vec![];
    assert!(tracked_package_comparison(&mut x, &mut y, "tester", &mut out).is_err());
    assert!(out.is_empty());
}

#[test]
fn tracked_alignment_can_be_accepted_or_rejected_and_xml_entity_boundaries_compare_equal() {
    let initial = source(vec![paragraph("A & B")]);
    let roundtrip = Document::read(&mut package(build(&initial))).unwrap();
    assert!(compare(&initial, &roundtrip).is_empty());
    let mut revised = initial.clone();
    let props = w("pPr").with(w("jc").with_attr("w:val", "center"));
    revised
        .body_mut()
        .child_mut("w", "p")
        .unwrap()
        .children
        .insert(0, Content::Element(props));
    let result = tracked_comparison(&initial, &revised, "林岚").unwrap();
    assert_eq!(result.body().descendants("w", "pPrChange").len(), 1);
    for (decision, is_centered) in [(Decision::Accept, true), (Decision::Reject, false)] {
        let mut doc = Document::read(&mut package(build(&result))).unwrap();
        doc.resolve_revisions(decision).unwrap();
        assert_eq!(!doc.body().descendants("w", "jc").is_empty(), is_centered);
        assert!(doc.body().descendants("w", "pPrChange").is_empty());
    }
}

#[test]
#[ignore = "requires office10 physical Word template"]
fn physical_template_generates_native_merge_review_and_comparison_table() -> io::Result<()> {
    let path = PathBuf::from(
        std::env::var_os("WENLAN_TEST_OFFICE_SAMPLES").expect("WENLAN_TEST_OFFICE_SAMPLES"),
    )
    .join("01-文字排版与原生公式.docx");
    let mut zip = Package::open(File::open(path)?, Limits::default())?;
    let template = Document::read(&mut zip)?;
    let merged = mail_merge(
        &template,
        &csv_data("Name,City\n林岚,苏州\n\"Li, Li\",北京"),
        &[0, 1],
    )?;
    let mut revised = template.clone();
    set_first(&mut revised, "Revised body");
    let changes = compare(&template, &revised);
    assert_eq!(changes.len(), 1);
    let review = tracked_comparison(&template, &revised, "文澜比较")?;
    let mut letters = Vec::new();
    merged.save(&mut zip, &mut letters)?;
    let mut tracked = Vec::new();
    review.save(&mut zip, &mut tracked)?;
    let report = build(&comparison_report(&changes));
    for (name, bytes) in [
        ("merged.docx", letters),
        ("tracked.docx", tracked),
        ("report.docx", report),
    ] {
        let mut pkg = package(bytes.clone());
        let reread = Document::read(&mut pkg)?;
        match name {
            "merged.docx" => {
                assert_eq!(reread.body().descendants("w", "sectPr").len(), 2);
                assert_eq!(reread.body().descendants("wp", "anchor").len(), 2);
                assert_eq!(reread.body().descendants("m", "oMath").len(), 2);
                assert!(reread.body().descendants("w", "instrText").is_empty());
                assert!(text(&reread).contains(&"Dear Li, Li".into()));
                assert!(text(&reread).contains(&"Dear 林岚".into()));
            }
            "tracked.docx" => {
                assert_eq!(reread.body().descendants("w", "ins").len(), 1);
                assert_eq!(reread.body().descendants("w", "del").len(), 1);
                for (decision, expected) in
                    [(Decision::Accept, &revised), (Decision::Reject, &template)]
                {
                    let mut view = reread.clone();
                    view.resolve_revisions(decision)?;
                    assert_eq!(text(&view), text(expected));
                }
            }
            _ => assert_eq!(reread.body().descendants("w", "tr").len(), 2),
        }
        if name != "report.docx" {
            let mut touched = BTreeSet::from([template.main_name.clone()]);
            if name == "merged.docx" {
                let path = "word/settings.xml";
                let mut expected = template.parts[path].clone();
                assert!(expected.child("w", "mailMerge").is_some());
                expected
                    .children
                    .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "mailMerge")));
                assert_eq!(expected.xml(), reread.parts[path].xml());
                touched.insert(path.into());
            }
            verify_unchanged(&mut zip, &mut pkg, &touched)?;
        }
        if let Some(folder) = std::env::var_os("WENLAN_WORD_EVIDENCE") {
            std::fs::create_dir_all(&folder)?;
            std::fs::write(PathBuf::from(folder).join(name), bytes)?;
        }
    }
    Ok(())
}
