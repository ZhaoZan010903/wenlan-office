//! Wave 3 PDF toolkit tests: underline/strikeout annotations, diagonal ASCII & CJK watermarks,
//! and AES-128 (V4/R4) password encryption / unlock round-trips.
use std::{
    io::{self, Cursor},
    sync::atomic::AtomicBool,
};
use wenlan_model::drawing::Rgba;
use wenlan_pdf::{
    Limits, PdfDocument, Point, Quad, WatermarkOptions,
    annotations::Annotation,
    pages::{SignaturePolicy, blank_page},
    tiles::{PixelRect, TileRenderer},
};

#[test]
fn underline_and_strikeout_roundtrip() -> io::Result<()> {
    let cancel = AtomicBool::new(false);
    let raw = blank_page(595.0, 842.0)?;
    let doc = PdfDocument::open(Cursor::new(&raw), Limits::default(), &cancel)?;
    let mut edits = doc.edit_pages();
    let quad = Quad {
        points: [
            Point { x: 72.0, y: 720.0 },
            Point { x: 240.0, y: 720.0 },
            Point { x: 72.0, y: 704.0 },
            Point { x: 240.0, y: 704.0 },
        ],
    };
    edits.add_text_line(0, &[quad], Rgba::rgb(30, 64, 175), false)?;
    edits.add_text_line(0, &[quad], Rgba::rgb(220, 38, 38), true)?;

    let dir = tempfile::tempdir()?;
    let out_path = dir.path().join("lines.pdf");
    edits.save_copy(&out_path, SignaturePolicy::Preserve, &cancel)?;
    let reopened = PdfDocument::open(std::fs::File::open(&out_path)?, Limits::default(), &cancel)?;
    let annots = reopened.annotations(0)?;
    assert_eq!(annots.len(), 2);
    assert!(
        annots
            .iter()
            .any(|a| matches!(a, Annotation::TextLine { strike: false, .. }))
    );
    assert!(
        annots
            .iter()
            .any(|a| matches!(a, Annotation::TextLine { strike: true, .. }))
    );
    Ok(())
}

#[test]
fn diagonal_ascii_and_cjk_watermarks_render_visible_ink() -> io::Result<()> {
    let cancel = AtomicBool::new(false);
    let raw = blank_page(595.0, 842.0)?;
    let doc = PdfDocument::open(Cursor::new(&raw), Limits::default(), &cancel)?;

    for (label, text) in [("ascii", "CONFIDENTIAL"), ("cjk", "内部审阅")] {
        let wm_bytes = doc.apply_text_watermark(
            &WatermarkOptions {
                text: text.to_owned(),
                font_size: 56.0,
                opacity: 0.35,
                angle_deg: 45.0,
                color: Rgba::rgb(30, 64, 175),
            },
            &cancel,
        )?;
        let reopened = PdfDocument::open(Cursor::new(&wm_bytes), Limits::default(), &cancel)?;
        let mut renderer = TileRenderer::new();
        let tile = renderer.render(
            &reopened,
            0,
            1.0,
            0,
            PixelRect {
                x: 0,
                y: 0,
                width: 595,
                height: 842,
            },
            &cancel,
        )?;
        let non_white = tile
            .rgba
            .chunks_exact(4)
            .filter(|px| px[0] < 245 || px[1] < 245 || px[2] < 245)
            .count();
        assert!(
            non_white > 100,
            "{label} watermark should paint visible non-white pixels, got {non_white}"
        );
    }
    Ok(())
}

#[test]
fn aes128_encrypt_and_password_unlock_roundtrip() -> io::Result<()> {
    let cancel = AtomicBool::new(false);
    let raw = blank_page(595.0, 842.0)?;
    let doc = PdfDocument::open(Cursor::new(&raw), Limits::default(), &cancel)?;
    let watermarked = doc.apply_text_watermark(&WatermarkOptions::default(), &cancel)?;

    let encrypted = PdfDocument::encrypt_bytes(
        Cursor::new(&watermarked),
        "wenlan-user-2026",
        "wenlan-owner-2026",
        Limits::default(),
        &cancel,
    )?;

    // Opening without password returns Unsupported (encrypted PDF)
    let no_pw = PdfDocument::open(Cursor::new(&encrypted), Limits::default(), &cancel);
    assert!(
        matches!(no_pw, Err(ref e) if e.kind() == io::ErrorKind::Unsupported),
        "expected Unsupported without password, got {:?}",
        no_pw.err()
    );

    // Wrong password returns PermissionDenied
    let bad_pw = PdfDocument::open_with_password(
        Cursor::new(&encrypted),
        "wrong-password",
        Limits::default(),
        &cancel,
    );
    assert!(
        matches!(bad_pw, Err(ref e) if e.kind() == io::ErrorKind::PermissionDenied),
        "expected PermissionDenied for wrong password, got {:?}",
        bad_pw.err()
    );

    // Correct user password opens cleanly and decrypt_bytes restores plain PDF
    let unlocked = PdfDocument::open_with_password(
        Cursor::new(&encrypted),
        "wenlan-user-2026",
        Limits::default(),
        &cancel,
    )?;
    assert_eq!(unlocked.pages().len(), 1);
    assert!(unlocked.is_encrypted());

    let plain = PdfDocument::decrypt_bytes(
        Cursor::new(&encrypted),
        "wenlan-owner-2026",
        Limits::default(),
        &cancel,
    )?;
    let reopened = PdfDocument::open(Cursor::new(&plain), Limits::default(), &cancel)?;
    assert_eq!(reopened.pages().len(), 1);
    assert!(!reopened.is_encrypted());
    Ok(())
}
