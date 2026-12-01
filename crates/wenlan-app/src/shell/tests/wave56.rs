use super::*;
use std::io::Cursor;
use wenlan_app::{
    office::{
        Message as O, RibbonEvent, RibbonMenu as Menu, SheetCmd, SheetEvent, SlideAlign, SlideCmd,
        SlideEvent, WordCmd, WordEvent,
        workbook::{ViewFlag, WorkAction as A},
    },
    ui::wps_menus,
};
use wenlan_ooxml::{
    docx::Document,
    opc::Package,
    pptx::{Presentation, SlideChartKind, SlideGraphicKind},
    xlsx::Spreadsheet,
};
fn preview(s: &Shell) -> &wenlan_app::office::Preview {
    let Body::Office(p) = &s.tab().body else {
        panic!("expected native office editor")
    };
    p
}
fn office(s: &mut Shell, m: O) -> Result<()> {
    send(s, Msg::Office(s.active, m))
}
fn word(s: &mut Shell, c: WordCmd) -> Result<()> {
    office(s, O::Word(WordEvent::Cmd(c)))
}
fn ribbon(s: &mut Shell, m: Menu) -> Result<()> {
    office(s, O::Ribbon(RibbonEvent::Open(m)))
}
#[test]
fn seven_sheet_tabs_and_function_template_select_the_actual_arguments() -> Result<()> {
    let tmp = TempDir::new()?;
    let mut s = start(tmp.path());
    send(&mut s, Msg::Act(Act::NewFile("xlsx".into())))?;
    for i in 0..7 {
        send(&mut s, Msg::Act(Act::EditorTab(i)))?;
        assert_eq!(preview(&s).ribbon_tab, i);
    }
    send(&mut s, Msg::Act(Act::EditorTab(3)))?;
    let e = &wps_menus::FUNCTION_CATEGORIES[0].entries[0];
    ribbon(&mut s, Menu::Category(0))?;
    office(&mut s, O::Sheet(SheetEvent::Template(e.template)))?;
    assert!(preview(&s).ribbon.menu.is_none());
    assert_eq!(preview(&s).copy_text()?, "A1:A10");
    office(&mut s, O::Sheet(SheetEvent::Cancel))?;
    let rev = preview(&s).revision();
    for flag in [
        ViewFlag::Headings,
        ViewFlag::FormulaBar,
        ViewFlag::Gridlines,
        ViewFlag::Breaks,
        ViewFlag::Formulas,
    ] {
        let cmd = O::Sheet(SheetEvent::Cmd(SheetCmd::Work(A::View(flag))));
        let before = preview(&s).ribbon_active(&cmd);
        office(&mut s, cmd.clone())?;
        assert_ne!(preview(&s).ribbon_active(&cmd), before);
    }
    assert_eq!(preview(&s).revision(), rev);
    Ok(())
}
#[test]
fn shell_theme_swatches_and_style_picker_update_workbook_then_undo() -> Result<()> {
    let tmp = TempDir::new()?;
    let mut s = start(tmp.path());
    send(&mut s, Msg::Act(Act::NewFile("xlsx".into())))?;
    ribbon(&mut s, Menu::Styles)?;
    office(&mut s, O::Sheet(SheetEvent::Cmd(SheetCmd::Preset(4))))?;
    let original = preview(&s).ribbon.palette;
    let next = wps_menus::WORKBOOK_THEME_PRESETS
        .iter()
        .position(|v| v.slots != original.base)
        .unwrap();
    office(
        &mut s,
        O::Sheet(SheetEvent::Cmd(SheetCmd::Work(A::Theme(next)))),
    )?;
    assert_eq!(
        preview(&s).ribbon.palette.base,
        wps_menus::WORKBOOK_THEME_PRESETS[next].slots
    );
    let sbook = Spreadsheet::read(&mut Package::open(
        Cursor::new(preview(&s).bytes()?),
        Default::default(),
    )?)?;
    assert!(sbook.sheets[0].cell("A1")?.is_some_and(|c| c.style != 0));
    office(&mut s, O::Undo(false))?;
    assert_eq!(preview(&s).ribbon.palette, original);
    Ok(())
}
#[test]
fn word_style_line_spacing_active_section_size_margin_columns_and_views_roundtrip() -> Result<()> {
    let tmp = TempDir::new()?;
    let mut shell = start(tmp.path());
    send(&mut shell, Msg::Act(Act::NewFile("docx".into())))?;
    for c in [
        WordCmd::Style(3),
        WordCmd::LineSpacing(360),
        WordCmd::MarginsMm(12, 19),
        WordCmd::PaperMm(297, 420),
        WordCmd::Landscape(true),
        WordCmd::Columns(2),
    ] {
        word(&mut shell, c)?;
    }
    let d = Document::read(&mut Package::open(
        Cursor::new(preview(&shell).bytes()?),
        Default::default(),
    )?)?;
    let p = d.body().child("w", "p").unwrap().child("w", "pPr").unwrap();
    assert_eq!(
        p.child("w", "pStyle").unwrap().attr("w:val"),
        Some("Heading3")
    );
    assert_eq!(p.child("w", "spacing").unwrap().attr("w:line"), Some("360"));
    assert!(d.parts.values().any(|e| {
        e.children_named("w", "style")
            .any(|x| x.attr("w:styleId") == Some("Heading3"))
    }));
    let sec = d.sections()?.pop().unwrap();
    assert_eq!(
        (sec.width.unwrap().0, sec.height.unwrap().0),
        (23811, 16838)
    );
    assert_eq!(sec.margins[0].unwrap().0, 680);
    assert_eq!(sec.column_count, Some(2));
    for c in [WordCmd::Ruler, WordCmd::Outline, WordCmd::FitPage(true)] {
        let msg = O::Word(WordEvent::Cmd(c));
        let prev = preview(&shell).ribbon_active(&msg);
        let rev = preview(&shell).revision();
        office(&mut shell, msg.clone())?;
        assert_ne!(prev, preview(&shell).ribbon_active(&msg));
        assert_eq!(preview(&shell).revision(), rev);
    }
    word(&mut shell, WordCmd::Style(4))?;
    assert_eq!(preview(&shell).word_style_id(), Some("quote"));
    Ok(())
}
#[test]
fn narrow_word_and_excel_overflow_commands_apply_and_close() -> Result<()> {
    let tmp = TempDir::new()?;
    let mut s = start(tmp.path());
    s.width = 900.;
    for (ext, pick) in [
        ("docx", O::Word(WordEvent::Cmd(WordCmd::Style(2)))),
        ("xlsx", O::Sheet(SheetEvent::Cmd(SheetCmd::Preset(1)))),
    ] {
        send(&mut s, Msg::Act(Act::NewFile(ext.into())))?;
        ribbon(&mut s, Menu::ExtraHome)?;
        assert_eq!(preview(&s).ribbon.menu, Some(Menu::ExtraHome));
        let before = preview(&s).revision();
        office(&mut s, pick)?;
        assert!(preview(&s).revision() > before);
        assert!(preview(&s).ribbon.menu.is_none());
    }
    Ok(())
}
#[test]
fn slide_ribbon_insert_align_and_z_order_reopen_in_drawingml() -> Result<()> {
    let tmp = TempDir::new()?;
    let mut s = start(tmp.path());
    send(&mut s, Msg::Act(Act::NewFile("pptx".into())))?;
    let slide = |c| O::Slide(SlideEvent::Cmd(c));
    for kind in [
        SlideChartKind::Column,
        SlideChartKind::Line,
        SlideChartKind::Pie,
    ] {
        office(&mut s, slide(SlideCmd::InsertChart(kind)))?;
    }
    office(
        &mut s,
        slide(SlideCmd::InsertPreset(
            &wenlan_ooxml::pptx::WPS_SHAPE_PRESETS[16],
        )),
    )?;
    ribbon(&mut s, Menu::AlignObjects)?;
    office(&mut s, slide(SlideCmd::Align(SlideAlign::Left)))?;
    office(&mut s, slide(SlideCmd::ZOrder(false)))?;
    let bytes = preview(&s).bytes()?;
    let mut p = Presentation::open(Cursor::new(bytes), Default::default())?;
    let id = p.slides()[0].id;
    let v = p.resolved_visual_slide(id)?;
    for kind in [
        SlideChartKind::Column,
        SlideChartKind::Line,
        SlideChartKind::Pie,
    ] {
        assert!(
            v.graphics
                .iter()
                .any(|g| matches!(&g.kind,SlideGraphicKind::Chart(c) if c.kind==kind))
        );
    }
    office(&mut s, slide(SlideCmd::ZOrder(true)))?;
    let mut p = Presentation::open(Cursor::new(preview(&s).bytes()?), Default::default())?;
    assert!(
        matches!(&p.resolved_visual_slide(id)?.graphics.last().unwrap().kind,SlideGraphicKind::Shape{preset,..} if preset=="chevron")
    );
    Ok(())
}
