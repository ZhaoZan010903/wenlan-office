use super::*;
use wenlan_calc::Scalar;
use wenlan_ooxml::{
    docx,
    opc::Package,
    xlsx::{Cell, Spreadsheet, Worksheet},
};
fn send(p: &mut Preview, event: FindEvent) -> io::Result<()> {
    if let Some(job) = p.update(Message::Find(event))? {
        p.update(job.run())?;
    }
    Ok(())
}
#[test]
fn find_maps_case_folded_unicode_to_original_utf8_and_checks_word_edges() {
    let mut f = Find {
        query: "é".into(),
        ..Default::default()
    };
    let source = "🙂É Éclair é";
    for (whole, n) in [(false, 3), (true, 2)] {
        f.whole = whole;
        let mut hits = vec![];
        f.collect(source, Location::Sheet((0, 0)), &mut hits);
        assert_eq!(hits.len(), n);
        assert_eq!(&source[hits[0].bytes.clone()], "É");
    }
    f.query = "i".into();
    f.whole = false;
    let mut hits = vec![];
    f.collect("İ", Location::Sheet((0, 0)), &mut hits);
    assert!(hits.is_empty());
}
#[test]
fn word_find_navigates_pages_and_cells_and_replaces_all_in_one_history_step() -> io::Result<()> {
    let mut d = docx::Document::new();
    d.replace_paragraph_runs(
        0,
        &[
            docx::RunSpec::plain("North "),
            docx::RunSpec {
                bold: true,
                ..docx::RunSpec::plain("北 NORTH")
            },
        ],
        None,
    )?;
    d.insert_page_break(None)?;
    d.insert_table(None, &[vec!["north".into(), "南".into()]], None)?;
    let mut bytes = vec![];
    d.write_new(&mut bytes)?;
    let mut p = Preview::desktop(FileFormat::Docx, Cursor::new(bytes))?;
    send(&mut p, FindEvent::Open(true))?;
    send(&mut p, FindEvent::Query("north".into()))?;
    assert_eq!(p.find.hits.len(), 3);
    send(&mut p, FindEvent::Step(false))?;
    assert_eq!(p.current_page(), 1);
    assert_eq!(p.copy_text()?, "north");
    send(&mut p, FindEvent::Replacement("南方".into()))?;
    send(&mut p, FindEvent::Replace(false))?;
    assert_eq!(p.find.hits.len(), 2);
    send(&mut p, FindEvent::Replace(true))?;
    assert!(p.find.hits.is_empty());
    let read = |p: &Preview| -> io::Result<_> {
        let mut pkg = Package::open(Cursor::new(p.bytes()?), Default::default())?;
        docx::Document::read(&mut pkg)
    };
    let saved = read(&p)?;
    assert_eq!(saved.body().text().matches("南方").count(), 3);
    let para = saved.body().elements().next().unwrap();
    assert!(
        saved
            .resolved_runs(para)?
            .iter()
            .any(|r| r.style.bold && r.text.contains('北'))
    );
    if let Some(job) = p.update(Message::Undo(false))? {
        p.update(job.run())?;
    }
    assert_eq!(read(&p)?.body().text().matches("南方").count(), 1);
    Ok(())
}
#[test]
fn deleting_the_first_of_two_identical_runs_preserves_the_second_runs_style() -> io::Result<()> {
    let mut doc = docx::Document::new();
    doc.replace_paragraph_runs(
        0,
        &[
            docx::RunSpec::plain("X"),
            docx::RunSpec {
                bold: true,
                ..docx::RunSpec::plain("X")
            },
        ],
        None,
    )?;
    let mut input = vec![];
    doc.write_new(&mut input)?;
    let mut p = Preview::desktop(FileFormat::Docx, Cursor::new(input))?;
    for e in [
        FindEvent::Open(true),
        FindEvent::Query("X".into()),
        FindEvent::Replace(false),
    ] {
        send(&mut p, e)?;
    }
    let mut pkg = Package::open(Cursor::new(p.bytes()?), Default::default())?;
    let saved = docx::Document::read(&mut pkg)?;
    let para = saved.body().elements().next().unwrap();
    assert!(
        saved
            .resolved_runs(para)?
            .iter()
            .any(|r| r.text == "X" && r.style.bold)
    );
    Ok(())
}
#[test]
fn single_replace_skips_matches_created_in_its_own_replacement() -> io::Result<()> {
    let mut doc = docx::Document::new();
    doc.replace_paragraph_runs(0, &[docx::RunSpec::plain("A A")], None)?;
    let mut input = vec![];
    doc.write_new(&mut input)?;
    let mut p = Preview::desktop(FileFormat::Docx, Cursor::new(input))?;
    for e in [
        FindEvent::Open(true),
        FindEvent::Query("A".into()),
        FindEvent::Replacement("AA".into()),
        FindEvent::Replace(false),
    ] {
        send(&mut p, e)?;
    }
    assert_eq!(p.find.hits[p.find.current].bytes, 3..4);
    Ok(())
}
#[test]
fn sheet_search_distinguishes_formulas_and_values_and_scopes_replace_to_active_sheet()
-> io::Result<()> {
    let sheet = |i, name| {
        Worksheet::new(
            wenlan_model::id::SheetId::from_u128(i).unwrap(),
            name,
            format!("xl/worksheets/sheet{i}.xml"),
        )
    };
    let mut book = Spreadsheet::new(sheet(1, "预算"));
    book.sheets[0].set("A33", Cell::formula("=10+2", Scalar::Blank))?;
    book.sheets[0].set("C2", Cell::new(Scalar::Text("id12".into())))?;
    book.sheets.push(sheet(2, "副表"));
    book.sheets[1].set("A1", Cell::new(Scalar::Text("id12".into())))?;
    let mut bytes = vec![];
    book.write(&mut bytes)?;
    let mut p = Preview::desktop(FileFormat::Xlsx, Cursor::new(bytes))?;
    send(&mut p, FindEvent::Open(true))?;
    send(&mut p, FindEvent::Query("12".into()))?;
    assert_eq!(p.find.hits.len(), 2);
    send(&mut p, FindEvent::Step(true))?;
    assert_eq!(p.book.as_ref().unwrap().focus, (32, 0));
    send(&mut p, FindEvent::Formulas)?;
    assert_eq!(p.find.hits.len(), 1);
    send(&mut p, FindEvent::Query("10".into()))?;
    send(&mut p, FindEvent::Replacement("20".into()))?;
    send(&mut p, FindEvent::Replace(false))?;
    let mut pkg = Package::open(Cursor::new(p.bytes()?), Default::default())?;
    let saved = Spreadsheet::read(&mut pkg)?;
    assert_eq!(
        saved.sheets[0].cell("A33")?.unwrap().formula.as_deref(),
        Some("=20+2")
    );
    assert_eq!(
        saved.sheets[0].cell("A33")?.unwrap().value,
        Scalar::Number(22.)
    );
    assert_eq!(
        saved.sheets[1].cell("A1")?.unwrap().value,
        Scalar::Text("id12".into())
    );
    send(&mut p, FindEvent::Query("id12".into()))?;
    p.update(Message::Sheet(SheetEvent::Tab(1)))?;
    assert!(p.finding());
    assert_eq!(p.find.hits.len(), 1);
    assert_eq!(p.find.hits[0].location, Location::Sheet((0, 0)));
    Ok(())
}
