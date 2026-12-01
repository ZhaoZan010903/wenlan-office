use super::*;
use wenlan_app::office::{Message as O, SlideEvent};
use wenlan_ooxml::{docx::Document, opc::Package, pptx::Presentation, xlsx::Spreadsheet};

#[test]
fn review_overflow_alt_applies_one_revision_and_returns_directed_selection() -> Result<()> {
    use iced::keyboard::{Key, key::Named};
    use wenlan_app::office::{RibbonMenu, WordEvent};
    use wenlan_ooxml::docx::{Position, Reviewer, RunSpec};
    let tmp = TempDir::new()?;
    let path = tmp.path().join("审阅.docx");
    let mut doc = Document::new();
    doc.replace_paragraph_runs(0, &[RunSpec::plain("保留选区与中文结尾")], None)?;
    doc.set_tracking(true)?;
    let at = |character| Position {
        paragraph: 0,
        character,
    };
    doc.track_replace(
        at(6),
        at(8),
        "交付",
        Reviewer {
            author: "审阅人",
            date: "2026-11-30T00:00:00Z",
        },
    )?;
    doc.write_new(fs::File::create(&path)?)?;
    let mut s = start(&tmp.path().join("profile"));
    let id = open_text(&mut s, &path)?;
    send(&mut s, Msg::Act(Act::EditorTab(4)))?;
    send(
        &mut s,
        Msg::Office(id, O::Word(WordEvent::Choose(Default::default()))),
    )?;
    let active = s.index(id).context("文稿")?;
    let Body::Office(p) = &mut s.tabs[active].body else {
        anyhow::bail!("缺少文稿")
    };
    p.ime(platform::ImeEvent::Selection {
        range: 0..4,
        active_at_start: true,
    });
    let alt = Key::Named(Named::Alt);
    s.width = 960.;
    assert!(s.review_access_key(&alt).is_none());
    s.width = 959.;
    let open = s.review_access_key(&alt).context("Alt 打开溢出菜单")?;
    send(&mut s, open)?;
    assert!(matches!(&s.tab().body,Body::Office(p) if p.ribbon.menu==Some(RibbonMenu::ReviewMore)));
    let accept = s
        .review_access_key(&Key::Named(Named::Enter))
        .context("Enter 执行")?;
    send(&mut s, accept)?;
    let Body::Office(p) = &s.tab().body else {
        anyhow::bail!("缺少文稿")
    };
    assert!(p.ribbon.menu.is_none() && p.has_entry() && s.text_focus);
    assert_eq!(p.copy_text()?, "保留选区");
    assert!(p.snapshot(1.25).context("选择")?.active_at_start);
    let mut pkg = Package::open(std::io::Cursor::new(p.bytes()?), Default::default())?;
    assert_eq!(Document::read(&mut pkg)?.list_revisions().len(), 1);
    Ok(())
}
#[test]
fn theme_switch_persists_migrates_preferences_and_rebuilds_both_frame_paths() -> Result<()> {
    use desktop::{AppTheme, Preference, Preferences};
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    fs::create_dir_all(&profile)?;
    fs::write(
        profile.join("desktop-preferences.json"),
        r#"{"smooth_motion":false}"#,
    )?;
    let path = temp.path().join("主题.md");
    fs::write(&path, "主题正文")?;
    let mut s = start(&profile);
    open_text(&mut s, &path)?;
    for software in [false, true] {
        send(
            &mut s,
            Msg::Region(
                Rectangle::new(Point::ORIGIN, Size::new(256., 84.)),
                software,
            ),
        )?;
        for choice in [AppTheme::Dark, AppTheme::Warm, AppTheme::Light] {
            send(&mut s, Msg::Preference(Preference::Theme(choice)))?;
            assert_eq!(s.ui.model, choice.model());
            assert_eq!(s.bitmap.is_some(), software);
            let frame = s.frame.as_ref().context("编辑画面")?;
            let pixels = frame.cpu(256, 84, 4. / 3.)?;
            let paper = choice.model().color(T::Paper);
            assert_eq!(&pixels[..4], &[paper.r, paper.g, paper.b, paper.a]);
            assert_eq!(Preferences::read(&profile).app_theme, choice);
            assert!(!s.desktop.prefs.smooth_motion);
        }
    }
    send(&mut s, Msg::Preference(Preference::Theme(AppTheme::Warm)))?;
    assert_eq!(start(&profile).ui.model, AppTheme::Warm.model());
    Ok(())
}
#[test]
fn image_drop_embeds_content_in_word_and_slides_and_links_markdown() -> Result<()> {
    let temp = TempDir::new()?;
    let pic = temp.path().join("样例.png");
    image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255])).save(&pic)?;
    let mut s = start(&temp.path().join("profile"));
    for ext in ["docx", "pptx", "md"] {
        send(&mut s, Msg::Act(Act::NewFile(ext.into())))?;
        if ext == "md" {
            s.dialogs = Box::new(Picker {
                save: RefCell::new([temp.path().join("图文.md")].into()),
                ..Default::default()
            });
        }
        let count = s.tabs.len();
        let job = s.drop_file(pic.clone())?;
        settle(&mut s, job)?;
        assert_eq!(s.tabs.len(), count);
        match &s.tab().body {
            Body::Office(p) => {
                let pkg = Package::open(std::io::Cursor::new(p.bytes()?), Default::default())?;
                assert!(
                    pkg.names()
                        .any(|name| name.contains("/media/") && name.ends_with(".png"))
                );
            }
            Body::Writing(w) => assert!(w.source().unwrap_or_default().contains("![")),
            _ => anyhow::bail!("预期编辑器"),
        }
    }
    Ok(())
}
#[test]
fn office_context_targets_and_tab_reorder_keep_stable_document_ids() -> Result<()> {
    use context::Target;
    use wenlan_app::office::ContextTarget as C;
    let temp = TempDir::new()?;
    let mut s = start(temp.path());
    let mut ids = vec![];
    for ext in ["docx", "xlsx", "pptx"] {
        send(&mut s, Msg::Act(Act::NewFile(ext.into())))?;
        let id = s.active;
        ids.push(id);
        let targets: Vec<(Target, &str)> = match ext {
            "docx" => vec![(
                Target::Office(id, C::Word(Default::default())),
                "批注与修订",
            )],
            "xlsx" => vec![
                (Target::Office(id, C::Grid((1, 3))), "仅粘贴值"),
                (Target::Office(id, C::SheetTab(0)), "重命名工作表"),
            ],
            _ => vec![
                (Target::Office(id, C::Shape(None)), "插入文本框"),
                (Target::Office(id, C::SlideThumb(0)), "从当前页放映"),
            ],
        };
        for (target, label) in targets {
            assert!(
                s.context_items(&target, None)
                    .iter()
                    .any(|r| r.label == label),
                "{label}"
            );
        }
    }
    send(&mut s, Msg::ReorderTab(ids[0], ids[2]))?;
    assert_eq!(
        s.tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
        [0, ids[1], ids[2], ids[0]]
    );
    assert_eq!(s.active, ids[2]);
    send(&mut s, Msg::ReorderTab(ids[1], 0))?;
    assert_eq!(s.tabs[0].id, 0);
    Ok(())
}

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
