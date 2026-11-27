use super::*;
use std::{fs::File, io::Cursor, sync::OnceLock};
use wenlan_model::drawing::{ColorToken, Theme};
use wenlan_pdf::{Limits, PdfDocument, Point, annotations::Annotation};

fn sample() -> &'static [u8] {
    static SAMPLE: OnceLock<Vec<u8>> = OnceLock::new();
    SAMPLE.get_or_init(|| demo_pdf().unwrap())
}
fn desk() -> PdfView {
    PdfView::open(Cursor::new(sample())).unwrap()
}
fn prepare(view: &mut PdfView) -> io::Result<()> {
    let job = RenderJob::new(
        &view.history.sheets,
        &view.layout,
        view.page,
        view.dpi,
        &view.scene,
        view.cache.clone(),
    );
    view.scene = Arc::new(job.run(&AtomicBool::new(false))?);
    Ok(())
}
fn point_center(q: wenlan_pdf::Quad) -> Point {
    Point {
        x: q.points.iter().map(|p| p.x).sum::<f64>() / 4.,
        y: q.points.iter().map(|p| p.y).sum::<f64>() / 4.,
    }
}
#[test]
fn local_chinese_pdf_draws_only_visible_tiles_and_neighbor_thumbnails_and_releases_on_suspend()
-> io::Result<()> {
    let mut p = desk();
    let _ = p.update(PdfMessage::Size(380., 300.));
    let _ = p.update(PdfMessage::ScaleFactor(1.5));
    prepare(&mut p)?;
    assert_eq!(p.page_count(), 2);
    assert!(
        p.scene
            .tiles
            .iter()
            .all(|t| t.dpi == 1.5 && p.layout.visible().contains(&t.page))
    );
    assert_eq!(p.scene.thumbs.len(), 2);
    assert!(p.cache.lock().unwrap().cached_bytes() > 0);
    let all = jobs::search(
        p.history.sheets.clone(),
        "记录".into(),
        None,
        &AtomicBool::new(false),
    )?;
    assert!(all.hits.iter().any(|h| h.0 == 1));
    let first = jobs::search(
        p.history.sheets.clone(),
        "记录".into(),
        Some(0),
        &AtomicBool::new(false),
    )?;
    assert!(first.hits.iter().all(|h| h.0 == 0));
    assert!(
        jobs::search(
            p.history.sheets.clone(),
            "记录".into(),
            None,
            &AtomicBool::new(true)
        )
        .is_err()
    );
    let late = p.epoch;
    let old = p.scene.clone();
    p.suspend();
    let _ = p.update(PdfMessage::Rendered(late, Ok(old)));
    assert_eq!(p.cache.lock().unwrap().cached_bytes(), 0);
    assert!(p.scene.tiles.is_empty());
    Ok(())
}
#[test]
fn selection_note_and_reorganization_are_undoable_and_save_with_original_page_coordinates()
-> io::Result<()> {
    let mut p = desk();
    let _ = p.update(PdfMessage::Rotate(90));
    prepare(&mut p)?;
    let l = &p.scene.layers[&0];
    let hit = l.find("阅读与批注", &AtomicBool::new(false))?.remove(0);
    let vp = p.layout.transform(&p.history.sheets, 0)?;
    let a = vp.to_view(point_center(hit.quads[0]));
    let b = vp.to_view(point_center(*hit.quads.last().unwrap()));
    let _ = p.update(PdfMessage::Down(a.x, a.y));
    let _ = p.update(PdfMessage::Drag(b.x, b.y));
    let _ = p.update(PdfMessage::Up(b.x, b.y));
    assert!(
        matches!(p.update(PdfMessage::CopySelection).1,Some(PdfEffect::CopyText(s)) if s=="阅读与批注")
    );
    let _ = p.update(PdfMessage::AddHighlight(
        Theme::corporate_clean_light().color(ColorToken::Warning),
    ));
    assert!(p.dirty());
    let _ = p.update(PdfMessage::NoteMode);
    let _ = p.update(PdfMessage::Down(a.x, a.y));
    let _ = p.update(PdfMessage::NoteText("复核后归档😀".into()));
    let _ = p.update(PdfMessage::ApplyNote);
    let rev = p.revision();
    let _ = p.update(PdfMessage::Move(1));
    assert_eq!(p.visible_page(), 2);
    let _ = p.update(PdfMessage::Undo);
    assert_eq!(p.revision(), rev);
    let _ = p.update(PdfMessage::Redo);
    let target = p.snapshot();
    let f = tempfile::tempdir()?;
    let dst = f.path().join("有批注.pdf");
    let cancel = AtomicBool::new(false);
    target.save_copy(&dst, false, &cancel)?;
    assert!(target.save_copy(&dst, false, &cancel).is_err());
    let out = PdfDocument::open(File::open(dst)?, Limits::default(), &cancel)?;
    assert_eq!(out.pages()[1].geometry.rotation, 90);
    let anns = out.annotations(1)?;
    assert!(
        anns.iter()
            .any(|n| matches!(n,Annotation::Note{contents,..} if contents=="复核后归档😀"))
    );
    assert!(anns.iter().any(|n|matches!(n,Annotation::Highlight{quads,..} if quads.len()==hit.quads.len()&& (quads[0].points[0].x-hit.quads[0].points[0].x).abs()<0.01)));
    let saved = p.revision();
    let _ = p.update(PdfMessage::Goto(0));
    let _ = p.update(PdfMessage::Rotate(-90));
    p.mark_saved(saved, out.revision());
    assert!(p.dirty());
    let mut bytes = Vec::new();
    assert!(
        p.snapshot()
            .stage_writeback([0; 32], &mut bytes, &cancel)
            .is_err()
    );
    p.snapshot()
        .stage_writeback(out.revision(), &mut bytes, &cancel)?;
    assert!(bytes.starts_with(b"%PDF"));
    Ok(())
}
#[test]
fn merge_extract_and_delete_preserve_source_and_outlines() -> io::Result<()> {
    let mut p = desk();
    let _ = p.append(Cursor::new(sample()))?;
    assert_eq!(p.page_count(), 4);
    assert!(p.copy_only());
    let _ = p.update(PdfMessage::Delete);
    let _ = p.update(PdfMessage::ConfirmDelete(false));
    assert_eq!(p.page_count(), 4);
    let _ = p.update(PdfMessage::Delete);
    let _ = p.update(PdfMessage::ConfirmDelete(true));
    assert_eq!(p.page_count(), 3);
    let _ = p.update(PdfMessage::Undo);
    let _ = p.update(PdfMessage::Range("4,1".into()));
    let Some(PdfEffect::Extract(range)) = p.update(PdfMessage::Extract).1 else {
        panic!("extract effect")
    };
    assert_eq!(range, [3, 0]);
    let dir = tempfile::tempdir()?;
    let out = dir.path().join("选页.pdf");
    let flag = AtomicBool::new(false);
    p.snapshot().extract_copy(&range, &out, false, &flag)?;
    let file = PdfDocument::open(File::open(out)?, Limits::default(), &flag)?;
    assert_eq!(file.pages().len(), 2);
    assert!(file.text_layer(0, &flag)?.text.contains("访谈记录"));
    assert!(!file.navigation(&flag)?.outlines.is_empty());
    assert!(p.update(PdfMessage::WriteOriginal).1.is_none());
    Ok(())
}
#[test]
fn page_only_search_discards_old_page_replies_without_scrolling_to_the_first_hit() -> io::Result<()>
{
    let mut p = desk();
    let _ = p.activate();
    prepare(&mut p)?;
    let _ = p.update(PdfMessage::Find);
    let _ = p.update(PdfMessage::AllPages(false));
    let _ = p.update(PdfMessage::SearchText("记录".into()));
    let before = p.search_epoch;
    let old = jobs::search(
        p.history.sheets.clone(),
        "记录".into(),
        Some(0),
        &AtomicBool::new(false),
    )?;
    let _ = p.update(PdfMessage::Goto(1));
    assert!(p.search_epoch > before && p.searching);
    let _ = p.update(PdfMessage::Found(before, Ok(Arc::new(old))));
    assert!(p.hits.hits.is_empty());
    let offset = p.layout.offset;
    let latest = jobs::search(
        p.history.sheets.clone(),
        "记录".into(),
        Some(1),
        &AtomicBool::new(false),
    )?;
    let _ = p.update(PdfMessage::Found(p.search_epoch, Ok(Arc::new(latest))));
    assert!(!p.hits.hits.is_empty());
    assert!(p.hits.hits.iter().all(|(page, _)| *page == 1));
    assert_eq!(p.layout.offset, offset);
    Ok(())
}
fn synthetic(signed: bool) -> Vec<u8> {
    use std::io::Write;
    let stream = b"BT /F 12 Tf 60 230 Td (WenLan) Tj ET";
    let map=b"begincmap\n1 begincodespacerange <00> <FF> endcodespacerange\n1 beginbfrange <20> <7E> <0020> endbfrange\nendcmap";
    let st = |s: &[u8]| {
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            s.len(),
            String::from_utf8_lossy(s)
        )
    };
    let pages=vec![format!("<< /Type /Catalog /Pages 2 0 R {} >>",if signed{"/AcroForm << /Fields [7 0 R] >>"}else{""}),"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 360 460] /CropBox [20 30 320 430] /Rotate 90 /UserUnit 2 /Resources << /Font << /F 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding /ToUnicode 6 0 R >>".into(),st(stream),st(map),
        if signed{"<< /FT /Sig /V << /Type /Sig /ByteRange [0 1 2 3] /Contents <0123> >> >>".into()}else{"null".into()}];
    let mut buf = b"%PDF-1.7\n".to_vec();
    let mut offsets = vec![];
    for (i, s) in pages.iter().enumerate() {
        offsets.push(buf.len());
        writeln!(buf, "{} 0 obj\n{}\nendobj", i + 1, s).unwrap()
    }
    let x = buf.len();
    writeln!(buf, "xref\n0 {}\n0000000000 65535 f ", pages.len() + 1).unwrap();
    for o in offsets {
        writeln!(buf, "{o:010} 00000 n ").unwrap()
    }
    writeln!(
        buf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF",
        pages.len() + 1
    )
    .unwrap();
    buf
}
#[test]
fn viewport_hit_search_after_crop_rotate_zoom_dpi_and_scroll_stays_in_raw_user_space()
-> io::Result<()> {
    let mut p = PdfView::open(Cursor::new(synthetic(false)))?;
    let _ = p.update(PdfMessage::Size(350., 265.));
    let _ = p.update(PdfMessage::Zoom(Zoom::Percent(125)));
    let _ = p.update(PdfMessage::ScaleFactor(2.));
    let l = p.history.sheets[0]
        .source
        .pdf
        .text_layer(0, &AtomicBool::new(false))?;
    let hit = l.find("WenLan", &AtomicBool::new(false))?.remove(0);
    let _ = p.jump_to(0, Some(point_center(hit.quads[0])));
    prepare(&mut p)?;
    let v = p.layout.transform(&p.history.sheets, 0)?;
    let a = v.to_view(point_center(hit.quads[0]));
    let b = v.to_view(point_center(*hit.quads.last().unwrap()));
    let _ = p.update(PdfMessage::Down(a.x, a.y));
    let _ = p.update(PdfMessage::Up(b.x, b.y));
    assert!(
        matches!(p.update(PdfMessage::CopySelection).1,Some(PdfEffect::CopyText(t)) if t=="WenLan")
    );
    assert_eq!(p.scene.tiles[0].dpi, 2.);
    assert!(p.layout.offset[0] > 0.);
    Ok(())
}
#[test]
fn signed_copy_keeps_original_bytes_and_signed_edits_require_disclosure() -> io::Result<()> {
    let src = synthetic(true);
    let mut p = PdfView::open(Cursor::new(&src))?;
    let flags = AtomicBool::new(false);
    assert!(p.signed());
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("original-copy.pdf");
    p.snapshot().save_copy(&copy, false, &flags)?;
    assert_eq!(src, std::fs::read(copy)?);
    let _ = p.update(PdfMessage::Rotate(90));
    assert!(p.update(PdfMessage::SaveCopy).1.is_none());
    assert!(matches!(
        p.update(PdfMessage::ConfirmCopy).1,
        Some(PdfEffect::SaveCopy)
    ));
    let edit = p.snapshot();
    let changed = dir.path().join("modified-copy.pdf");
    assert!(edit.save_copy(&changed, false, &flags).is_err());
    edit.save_copy(&changed, true, &flags)?;
    assert!(!PdfDocument::open(File::open(changed)?, Limits::default(), &flags)?.is_signed());
    assert!(
        edit.stage_writeback(edit.expected, Vec::new(), &flags)
            .is_err()
    );
    Ok(())
}
