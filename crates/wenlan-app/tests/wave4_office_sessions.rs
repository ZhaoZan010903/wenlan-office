use std::{io, time::Instant};
use wenlan_app::office::workbook::{Book, SheetEvent};
use wenlan_calc::Scalar;
use wenlan_model::id::SheetId;
use wenlan_ooxml::xlsx::{Cell, Spreadsheet, Worksheet};

#[test]
fn desktop_sparse_workbook_local_edit() -> io::Result<()> {
    let mut sheet = Worksheet::new(
        SheetId::from_u128(1).unwrap(),
        "财报",
        "xl/worksheets/sheet1.xml",
    );
    for r in 0..100_000 {
        sheet
            .cells
            .insert((r, 0), Cell::new(Scalar::Number(r as f64)));
    }
    sheet.set("B100000", Cell::formula("=A100000*2", Scalar::Blank))?;
    let mut bytes = Vec::new();
    Spreadsheet::new(sheet).write(&mut bytes)?;
    let mut book = Book::read(&bytes, false)?;
    book.event(SheetEvent::Select((99_999, 0), false))?;
    let mut samples = Vec::new();
    for i in 0..12 {
        let t = Instant::now();
        assert!(book.write(&(100_000 + i).to_string())?);
        samples.push(t.elapsed().as_secs_f64() * 1000.);
    }
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "desktop 100k Book::write (12): P50 {:.3} ms, P95 {:.3} ms",
        samples[5], samples[11]
    );
    if !cfg!(debug_assertions) {
        assert!(samples[11] < 15.0, "desktop P95 exceeded 15 ms");
    }
    assert!(book.undo(false));
    assert_eq!(book.value(), "100010");
    assert!(book.undo(true));
    assert_eq!(book.value(), "100011");
    book.event(SheetEvent::Select((99_999, 1), false))?;
    assert_eq!(book.selection_tsv(true)?, "200022");
    Ok(())
}

#[test]
fn last_page_edit_reuses_settled_desktop_pages() -> io::Result<()> {
    use std::sync::Arc;
    use wenlan_app::office::word_edit::{Target, Word};
    use wenlan_ooxml::docx::{self, Document, Element};
    let mut source = Document::new();
    for page in 0..200 {
        let mut p = docx::paragraph(&format!("第 {} 页 财务报表", page + 1));
        if page > 0 {
            p.children.insert(
                0,
                docx::Content::Element(Element::word("pPr").with(Element::word("pageBreakBefore"))),
            );
        }
        if page == 0 {
            *source.body_mut().child_mut("w", "p").unwrap() = p;
        } else {
            source.insert_block(p)?;
        }
    }
    let mut bytes = vec![];
    source.write_new(&mut bytes)?;
    let original: Arc<[u8]> = bytes.into();
    let mut editor = Word::read(&original)?;
    editor.paginate(original.clone())?;
    editor.target = Target {
        block: 199,
        cell: None,
    };
    assert_eq!(editor.value()?, "第 200 页 财务报表");
    let now = Instant::now();
    editor.write("第 200 页 财务报表已核对")?;
    let (composed, reused) = editor.paginate(original.clone())?;
    eprintln!(
        "200-page desktop last paragraph edit + projection: {:.3} ms; composed {}, reused {}",
        now.elapsed().as_secs_f64() * 1000.,
        composed,
        reused
    );
    let mut full = Word::read(&original)?;
    full.target = Target {
        block: 199,
        cell: None,
    };
    let timer = Instant::now();
    full.write("第 200 页 财务报表已核对")?;
    let encoded = full.bytes(&original)?;
    let reopened = Word::read(&encoded)?;
    let (full_count, _) = reopened.paginate(encoded)?;
    assert_eq!(full_count, 200);
    eprintln!(
        "same 200-page edit via serialize/reopen + full layout: {:.3} ms",
        timer.elapsed().as_secs_f64() * 1000.
    );
    assert_eq!(composed, 1);
    assert_eq!(reused, 199);
    assert!(editor.undo(false));
    assert!(editor.value()?.contains("财务报表"));
    Ok(())
}

#[test]
fn desktop_cross_paragraph_copy_cut_undo_and_join() -> io::Result<()> {
    use std::io::Cursor;
    use wenlan_app::office::{Message, Preview, WordEvent, word_edit::Target};
    use wenlan_model::files::FileFormat;
    use wenlan_ooxml::docx::{self, Document};
    let mut source = Document::new();
    *source.body_mut().child_mut("w", "p").unwrap() = docx::paragraph("甲乙");
    source.insert_block(docx::paragraph("丙丁"))?;
    let mut bytes = vec![];
    source.write_new(&mut bytes)?;
    let mut p = Preview::desktop(FileFormat::Docx, Cursor::new(&bytes))?;
    p.update(Message::Word(WordEvent::Choose(Target {
        block: 0,
        cell: None,
    })))?;
    for _ in 0..2 {
        p.update(Message::Word(WordEvent::Travel {
            right: true,
            extend: true,
        }))?;
    }
    assert_eq!(p.copy_text()?, "\n丙");
    p.update(Message::Cut)?;
    let text = |bytes: &[u8]| -> io::Result<String> {
        let mut package = wenlan_ooxml::opc::Package::open(Cursor::new(bytes), Default::default())?;
        let doc = Document::read(&mut package)?;
        Ok(doc
            .body()
            .children_named("w", "p")
            .map(|p| {
                p.descendants("w", "t")
                    .iter()
                    .map(|e| e.text())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n"))
    };
    assert_eq!(text(&p.bytes()?)?, "甲乙丁");
    p.update(Message::Undo(false))?;
    assert_eq!(text(&p.bytes()?)?, "甲乙\n丙丁");
    let select_across = |editor: &mut Preview| -> io::Result<()> {
        editor.update(Message::Word(WordEvent::Choose(Target {
            block: 0,
            cell: None,
        })))?;
        for _ in 0..2 {
            editor.update(Message::Word(WordEvent::Travel {
                right: true,
                extend: true,
            }))?;
        }
        Ok(())
    };
    select_across(&mut p)?;
    p.update(Message::Clipboard("甲方\r\n签字".into()))?;
    assert_eq!(text(&p.bytes()?)?, "甲乙甲方\n签字丁");
    p.update(Message::Undo(false))?;
    assert_eq!(text(&p.bytes()?)?, "甲乙\n丙丁");
    select_across(&mut p)?;
    use wenlan_app::platform::ImeEvent;
    p.ime(ImeEvent::Start { selection: 1..1 });
    p.ime(ImeEvent::Preedit {
        text: "cai".into(),
        cursor: None,
    });
    p.ime(ImeEvent::Commit {
        text: "财".into(),
        selection: 1..1,
    });
    assert_eq!(text(&p.bytes()?)?, "甲乙财丁");
    p.update(Message::Undo(false))?;
    assert_eq!(text(&p.bytes()?)?, "甲乙\n丙丁");
    Ok(())
}

#[test]
fn desktop_cell_paste_distinguishes_soft_breaks_from_paragraph_boundaries() -> io::Result<()> {
    use std::io::Cursor;
    use wenlan_app::office::word_edit::Word;
    use wenlan_ooxml::{
        docx::{Document, Element},
        opc::Package,
    };
    let mut source = Document::new();
    *source.body_mut().child_mut("w", "p").unwrap() = Element::from_xml(
        r#"<w:tbl xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tblGrid><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>A</w:t><w:br/><w:t>B</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:bookmarkStart w:id="43" w:name="tail"/><w:r><w:rPr><w:i/></w:rPr><w:t>cd</w:t></w:r><w:bookmarkEnd w:id="43"/></w:p></w:tc></w:tr></w:tbl>"#,
    )?;
    let mut original = Vec::new();
    source.write_new(&mut original)?;
    let mut word = Word::read(&original)?;
    assert_eq!(word.value()?, "A\nB\ncd");
    word.write("A\nK\ncd")?;
    assert_eq!(word.value()?, "A\nK\ncd");
    word.write("A\nM\nN\nd")?;
    let bytes = word.bytes(&original)?;
    let mut package = Package::open(Cursor::new(bytes.as_ref()), Default::default())?;
    let saved = Document::read(&mut package)?;
    let cell = saved.body().descendants("w", "tc")[0];
    let paragraphs = cell.children_named("w", "p").collect::<Vec<_>>();
    assert_eq!(
        paragraphs
            .iter()
            .map(|p| Document::paragraph_text(p))
            .collect::<Vec<_>>(),
        ["A\nM", "N", "d"]
    );
    assert_eq!(cell.descendants("w", "br").len(), 1);
    for anchor in ["bookmarkStart", "bookmarkEnd"] {
        assert_eq!(cell.descendants("w", anchor).len(), 1);
        assert_eq!(cell.descendants("w", anchor)[0].attr("w:id"), Some("43"));
    }
    assert_eq!(
        paragraphs[2].descendants("w", "jc")[0].attr("w:val"),
        Some("right")
    );
    assert!(
        Document::visible_runs(paragraphs[2])
            .iter()
            .any(|r| Document::paragraph_text(r) == "d" && !r.descendants("w", "i").is_empty())
    );
    assert!(word.undo(false));
    assert_eq!(word.value()?, "A\nK\ncd");
    Ok(())
}
