use super::*;
use wenlan_app::office::{Message as O, SlideEvent};
use wenlan_ooxml::{docx::Document, opc::Package, pptx::Presentation, xlsx::Spreadsheet};

fn persisted_text(path: &Path, ext: &str) -> Result<String> {
    let file = fs::File::open(path)?;
    if ext == "pptx" {
        let mut deck = Presentation::open(file, Default::default())?;
        let page = deck.slides()[0].id;
        return Ok(deck
            .resolved_layer(page)?
            .objects
            .iter()
            .map(|s| s.text())
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut package = Package::open(file, Default::default())?;
    if ext == "xlsx" {
        return Ok(Spreadsheet::read(&mut package)?.sheets[0].cells[&(0, 0)]
            .value
            .to_string());
    }
    Ok(Document::read(&mut package)?.try_body()?.text())
}

#[test]
fn office_cards_first_save_resave_close_and_reopen_all_three_formats() -> Result<()> {
    let temp = TempDir::new()?;
    let folder = temp.path().join("验收文稿");
    fs::create_dir(&folder)?;
    let mut shell = start(&temp.path().join("profile"));
    for ext in ["docx", "xlsx", "pptx"] {
        let dest = folder.join(format!("季度计划.{ext}"));
        send(&mut shell, Msg::Act(Act::NewFile(ext.into())))?;
        let id = shell.active;
        assert!(matches!(shell.tab().origin, Origin::Untitled { .. }));
        assert!(!dest.exists());
        if ext == "pptx" {
            let Body::Office(p) = &shell.tab().body else {
                anyhow::bail!("未打开演示文稿")
            };
            let mut deck =
                Presentation::open(std::io::Cursor::new(p.bytes()?), Default::default())?;
            let object = deck
                .resolved_layer(deck.slides()[0].id)?
                .objects
                .iter()
                .find(|o| o.geometry.is_some())
                .context("演示标题")?
                .id;
            send(
                &mut shell,
                Msg::Office(id, O::Slide(SlideEvent::Edit(object))),
            )?;
        }
        send(&mut shell, Msg::Office(id, O::Clipboard("初稿".into())))?;
        shell.dialogs = Box::new(Picker {
            save: RefCell::new([dest.clone()].into()),
            ..Default::default()
        });
        send(&mut shell, Msg::Command(Command::Save))?;
        assert_eq!(disk(&shell).file.path, dest);
        assert!(persisted_text(&dest, ext)?.contains("初稿"));
        send(&mut shell, Msg::Office(id, O::Clipboard("二稿".into())))?;
        send(&mut shell, Msg::Command(Command::Save))?;
        assert!(persisted_text(&dest, ext)?.contains("二稿"));
        send(&mut shell, Msg::Office(id, O::Clipboard("定稿".into())))?;
        send(&mut shell, Msg::Close(id))?;
        assert!(shell.modal.is_some() && shell.index(id).is_some());
        send(&mut shell, Msg::Cancel)?;
        send(&mut shell, Msg::Close(id))?;
        send(&mut shell, Msg::Confirm)?;
        assert!(shell.index(id).is_none(), "{ext} 保存并关闭");
        assert!(persisted_text(&dest, ext)?.contains("定稿"));
        send(&mut shell, Msg::Act(Act::Open(dest)))?;
        assert!(matches!(&shell.tab().body,Body::Office(p) if p.editable()));
        assert!(!shell.tab().disk_dirty());
    }
    Ok(())
}

#[test]
fn html_import_can_be_edited_immediately_after_first_save() -> Result<()> {
    let temp = TempDir::new()?;
    let html = temp.path().join("旧报告.html");
    fs::write(&html, "<html><body><p>原始段落</p></body></html>")?;
    let dest = temp.path().join("报告.docx");
    let mut shell = start(&temp.path().join("profile"));
    shell.dialogs = Box::new(Picker {
        save: RefCell::new([dest.clone()].into()),
        ..Default::default()
    });
    send(&mut shell, Msg::Act(Act::Open(html.clone())))?;
    assert!(matches!(&shell.tab().body,Body::Office(p) if p.import_notice.is_some()));
    send(&mut shell, Msg::Command(Command::SaveAs))?;
    assert!(
        matches!(&shell.tab().body,Body::Office(p) if p.editable() && p.import_notice.is_none())
    );
    let id = shell.active;
    send(&mut shell, Msg::Office(id, O::Clipboard("新文字".into())))?;
    send(&mut shell, Msg::Command(Command::Save))?;
    let saved = persisted_text(&dest, "docx")?;
    assert!(saved.contains("新文字") && saved.contains("原始段落"));
    assert!(fs::read_to_string(html)?.ends_with("</html>"));
    Ok(())
}

#[test]
fn encrypted_pdf_prompt_cancel_wrong_password_retry_and_copy_only() -> Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("评审附件.pdf");
    let encrypted = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/password-page.pdf"
    ));
    fs::write(&path, encrypted)?;
    let mut shell = start(&temp.path().join("profile"));
    send(&mut shell, Msg::Act(Act::Open(path.clone())))?;
    assert!(matches!(
        shell.modal,
        Some(Modal::PdfPassword { wrong: false, .. })
    ));
    send(&mut shell, Msg::Cancel)?;
    assert_eq!(shell.active, 0);
    send(&mut shell, Msg::Act(Act::Open(path.clone())))?;
    send(&mut shell, Msg::FormText("incorrect".into()))?;
    send(&mut shell, Msg::Confirm)?;
    assert!(matches!(
        shell.modal,
        Some(Modal::PdfPassword { wrong: true, .. })
    ));
    send(&mut shell, Msg::FormText("wenlan-test".into()))?;
    send(&mut shell, Msg::Confirm)?;
    assert!(matches!(&shell.tab().body,Body::Pdf(p) if p.copy_only() && p.page_count()==1));
    assert_eq!(fs::read(path)?, encrypted);
    Ok(())
}
