use super::*;
use std::io::Cursor;
use wenlan_app::office::{Message as O, WordCmd as W, WordEvent as E, word_edit::Target};
use wenlan_ooxml::{
    docx::{self, Decision, Position, Reviewer, RunSpec},
    opc::Package,
};

fn field(s: &mut Shell, i: usize, v: &str) -> Result<()> {
    send(s, Msg::EditorField(i, Delivery::new(v.into())))
}
fn doc(s: &Shell) -> Result<docx::Document> {
    let Body::Office(p) = &s.tab().body else {
        anyhow::bail!("Word 未打开")
    };
    Ok(docx::Document::read(&mut Package::open(
        Cursor::new(p.bytes()?),
        Default::default(),
    )?)?)
}
fn word(s: &mut Shell, c: W) -> Result<()> {
    send(s, Msg::Office(s.active, O::Word(E::Cmd(c))))
}

#[test]
fn review_dialog_table_tools_and_individual_decisions_survive_desktop_save() -> Result<()> {
    let tmp = TempDir::new()?;
    let path = tmp.path().join("审阅.docx");
    let mut original = docx::Document::new();
    original.replace_paragraph_runs(0, &[RunSpec::plain("季度计划")], None)?;
    original.insert_table(
        None,
        &[
            vec!["甲".into(), "乙".into()],
            vec!["丙".into(), "丁".into()],
        ],
        None,
    )?;
    original.set_tracking(true)?;
    let at = |character| Position {
        paragraph: 0,
        character,
    };
    original.track_replace(
        at(2),
        at(4),
        "交付",
        Reviewer {
            author: "测试",
            date: "2026-11-30T00:00:00Z",
        },
    )?;
    original.write_new(fs::File::create(&path)?)?;
    let mut shell = start(&tmp.path().join("profile"));
    let id = open_text(&mut shell, &path)?;
    send(&mut shell, Msg::Act(Act::EditorTab(4)))?;
    word(&mut shell, W::Comment(None))?;
    field(&mut shell, 0, "复核日期")?;
    send(&mut shell, Msg::Confirm)?;
    let c = doc(&shell)?.comments().remove(0);
    assert_eq!(c.block_index, Some(0));
    word(&mut shell, W::Comment(Some(c.id)))?;
    field(&mut shell, 0, "复核已完成")?;
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(doc(&shell)?.comments()[0].text, "复核已完成");
    word(&mut shell, W::DeleteComment(c.id))?;
    assert!(doc(&shell)?.comments().is_empty());
    send(&mut shell, Msg::Office(id, O::Undo(false)))?;
    assert_eq!(doc(&shell)?.comments()[0].id, c.id);
    let changes = doc(&shell)?.list_revisions();
    assert_eq!(changes.len(), 2);
    word(&mut shell, W::ResolveOne(changes[0].id, Decision::Accept))?;
    assert_eq!(doc(&shell)?.list_revisions()[0].id, changes[1].id);
    word(&mut shell, W::ResolveOne(changes[1].id, Decision::Reject))?;
    word(&mut shell, W::HeaderFooter)?;
    field(&mut shell, 0, "项目办公室")?;
    field(&mut shell, 1, "内部审阅")?;
    send(&mut shell, Msg::Confirm)?;
    send(
        &mut shell,
        Msg::Office(
            id,
            O::Word(E::Choose(Target {
                block: 1,
                cell: Some(0),
            })),
        ),
    )?;
    let dimensions = |d: &docx::Document| {
        let t = d.body().child("w", "tbl").unwrap();
        (
            t.children_named("w", "tr").count(),
            t.child("w", "tr")
                .unwrap()
                .children_named("w", "tc")
                .count(),
        )
    };
    for (cmd, dims) in [
        (W::TableRow(true), (3, 2)),
        (W::TableColumn(true), (3, 3)),
        (W::TableRow(false), (2, 3)),
        (W::TableColumn(false), (2, 2)),
    ] {
        word(&mut shell, cmd)?;
        assert_eq!(dimensions(&doc(&shell)?), dims);
    }
    send(&mut shell, Msg::Office(id, O::Undo(false)))?;
    assert_eq!(dimensions(&doc(&shell)?), (2, 3));
    send(&mut shell, Msg::Command(Command::Save))?;
    let saved = docx::Document::read(&mut Package::open(
        fs::File::open(path)?,
        Default::default(),
    )?)?;
    assert_eq!(dimensions(&saved), (2, 3));
    assert!(saved.list_revisions().is_empty());
    assert_eq!(saved.header_text().as_deref(), Some("项目办公室"));
    assert_eq!(saved.footer_text().as_deref(), Some("内部审阅"));
    assert_eq!(saved.comments()[0].text, "复核已完成");
    Ok(())
}
#[test]
fn pdf_tool_dialogs_preserve_source_and_export_current_edits_and_encryption() -> Result<()> {
    use wenlan_pdf::{Limits, PdfDocument};
    let tmp = TempDir::new()?;
    let path = tmp.path().join("原件.pdf");
    let marked = tmp.path().join("水印.pdf");
    let locked = tmp.path().join("加密.pdf");
    let raw = wenlan_pdf::pages::blank_page(150., 200.)?;
    fs::write(&path, &raw)?;
    let mut s = start(&tmp.path().join("profile"));
    let id = open_text(&mut s, &path)?;
    s.dialogs = Box::new(Picker {
        save: RefCell::new([marked.clone(), locked.clone()].into()),
        ..Default::default()
    });
    send(&mut s, Msg::Pdf(id, PdfMessage::Rotate(90)))?;
    send(&mut s, Msg::Pdf(id, PdfMessage::Watermark))?;
    field(&mut s, 0, "INTERNAL")?;
    field(&mut s, 1, "0")?;
    send(&mut s, Msg::Confirm)?;
    assert!(matches!(&s.modal,Some(Modal::Editor(f)) if f.error.is_some()));
    assert!(!marked.exists());
    field(&mut s, 1, "42")?;
    field(&mut s, 2, "-30")?;
    field(&mut s, 3, "72")?;
    send(&mut s, Msg::Confirm)?;
    let flag = AtomicBool::new(false);
    let pdf = PdfDocument::open(fs::File::open(&marked)?, Limits::default(), &flag)?;
    assert!(pdf.text_layer(0, &flag)?.text.contains("INTERNAL"));
    assert_eq!(pdf.pages()[0].geometry.rotation, 90);
    let id = open_text(&mut s, &marked)?;
    send(&mut s, Msg::Pdf(id, PdfMessage::EncryptedCopy))?;
    field(&mut s, 0, "review-pass")?;
    send(&mut s, Msg::Confirm)?;
    let encrypted = fs::read(&locked)?;
    assert!(encrypted.windows(5).any(|b| b == b"AESV2"));
    assert!(PdfDocument::open(Cursor::new(&encrypted), Default::default(), &flag).is_err());
    assert!(
        PdfDocument::open_with_password(Cursor::new(&encrypted), "bad", Default::default(), &flag)
            .is_err()
    );
    let unlocked = PdfDocument::open_with_password(
        Cursor::new(&encrypted),
        "review-pass",
        Default::default(),
        &flag,
    )?;
    assert_eq!(unlocked.pages()[0].geometry.rotation, 90);
    assert!(unlocked.text_layer(0, &flag)?.text.contains("INTERNAL"));
    assert_eq!(fs::read(path)?, raw);
    Ok(())
}
