//! Exercise the production message handlers and poll the actual file/SQLite worker
//! tasks. Only OS picker choices are substituted; all files and profiles are real.
use super::*;
use iced::futures::StreamExt;
use std::{cell::RefCell, collections::VecDeque, fs};
use tempfile::TempDir;

#[derive(Default)]
struct Picker {
    open: RefCell<VecDeque<PathBuf>>,
    save: RefCell<VecDeque<PathBuf>>,
    directory: RefCell<VecDeque<PathBuf>>,
}
impl Dialogs for Picker {
    fn open_file(&self) -> Result<Option<PathBuf>> {
        Ok(self.open.borrow_mut().pop_front())
    }
    fn save_file(&self, _: &str) -> Result<Option<PathBuf>> {
        Ok(self.save.borrow_mut().pop_front())
    }
    fn directory(&self) -> Result<Option<PathBuf>> {
        Ok(self.directory.borrow_mut().pop_front())
    }
}

fn start(profile: &Path) -> Shell {
    let (shell, _) = Shell::boot(
        profile,
        capture::Launch {
            profile: profile.into(),
            open: None,
            capture: None,
            software: false,
        },
    );
    assert!(shell.notice.is_empty(), "{}", shell.notice);
    assert_eq!(shell.active, 0);
    assert_eq!(shell.tabs.len(), 1);
    shell
}

fn outputs(task: Task<Msg>) -> Vec<Msg> {
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return Vec::new();
    };
    pollster::block_on(async {
        let mut messages = Vec::new();
        while let Some(action) = stream.next().await {
            if let iced_runtime::Action::Output(msg) = action {
                messages.push(msg)
            }
        }
        messages
    })
}

fn settle(shell: &mut Shell, task: Task<Msg>) -> Result<()> {
    let mut pending = VecDeque::from([task]);
    let mut processed = 0;
    while let Some(next) = pending.pop_front() {
        for output in outputs(next) {
            processed += 1;
            assert!(processed < 100, "message feedback loop");
            pending.push_back(shell.dispatch(output)?);
        }
    }
    Ok(())
}
fn send(shell: &mut Shell, msg: Msg) -> Result<()> {
    let t = shell.dispatch(msg)?;
    settle(shell, t)
}
fn edit(shell: &mut Shell, s: &str) -> Result<()> {
    let _timer = shell.dispatch(Msg::Writing(shell.active, WritingMsg::Paste(s.into())))?;
    Ok(())
}
fn open_text(shell: &mut Shell, path: &Path) -> Result<TabId> {
    send(shell, Msg::Act(Act::Open(path.into())))?;
    Ok(shell.active)
}
fn disk(shell: &Shell) -> &DiskBinding {
    let Origin::Disk(b) = &shell.tab().origin else {
        panic!("expected disk editor")
    };
    b
}

#[test]
fn picked_multitabs_confirm_conflict_save_as_and_restore_after_restart() -> Result<()> {
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    let original = temp.path().join("会议.md");
    let other = temp.path().join("换行.txt");
    let copy = temp.path().join("独立.md");
    fs::write(&original, "原件")?;
    fs::write(&other, b"line\r\n")?;
    let mut shell = start(&profile);
    shell.dialogs = Box::new(Picker {
        open: RefCell::new(VecDeque::from([original.clone(), other.clone()])),
        save: RefCell::new(VecDeque::from([copy.clone()])),
        ..Default::default()
    });
    send(&mut shell, Msg::Command(Command::Open))?;
    let first = shell.active;
    assert_eq!(shell.tab().token(), T::FileMarkdown);
    assert!(!disk(&shell).written);
    edit(&mut shell, "一")?;
    send(&mut shell, Msg::Command(Command::Open))?;
    assert_eq!(shell.tab().token(), T::FileTxt);
    let other_tab = shell.active;
    assert_eq!(shell.tabs.len(), 3);
    assert!(shell.tabs[shell.index(first).unwrap()].disk_dirty());
    assert_eq!(fs::read_to_string(&original)?, "原件");
    send(&mut shell, Msg::Select(first))?;
    send(&mut shell, Msg::Act(Act::Open(original.clone())))?;
    assert_eq!(shell.tabs.len(), 3);
    assert_eq!(shell.active, first);
    let before = shell.writer().unwrap().source().unwrap().to_string();
    assert_eq!(before, "一原件");
    fs::write(&original, "外部新内容")?;
    let task = shell.dispatch(Msg::Command(Command::Save))?;
    send(&mut shell, Msg::Select(other_tab))?;
    send(&mut shell, Msg::Command(Command::Search))?;
    settle(&mut shell, task)?;
    assert!(matches!(shell.modal, Some(Modal::Search { .. })));
    send(&mut shell, Msg::Cancel)?;
    assert!(
        matches!(&shell.modal, Some(Modal::Confirm { title, detail, action: Confirm::SaveCopy(id) })
        if *id == first && title.contains("会议.md") && detail.contains("磁盘原件已更改"))
    );
    let tab = &shell.tabs[shell.index(first).unwrap()];
    assert!(matches!(&tab.origin, Origin::Disk(b) if !b.written) && tab.disk_dirty());
    assert_eq!(fs::read_to_string(&original)?, "外部新内容");
    assert_eq!(shell.active, other_tab);
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(fs::read_to_string(&copy)?, before);
    assert_eq!(disk(&shell).file.path, copy);
    send(&mut shell, Msg::Select(first))?;
    send(&mut shell, Msg::Close(first))?;
    assert!(matches!(
        shell.modal,
        Some(Modal::Confirm {
            action: Confirm::Close(_),
            ..
        })
    ));
    send(&mut shell, Msg::Confirm)?;
    assert!(shell.index(first).is_none());
    drop(shell);
    let mut reopened = start(&profile);
    open_text(&mut reopened, &original)?;
    assert_eq!(reopened.writer().unwrap().source(), Some(before.as_str()));
    assert!(reopened.tab().disk_dirty());
    assert_eq!(fs::read_to_string(original)?, "外部新内容");
    Ok(())
}

#[test]
fn conflicted_window_cannot_adopt_and_overwrite_another_windows_draft() -> Result<()> {
    let tmp = TempDir::new()?;
    let profile = tmp.path().join("profile");
    let original = tmp.path().join("会议.md");
    fs::write(&original, "原件")?;
    let mut first = start(&profile);
    let mut second = start(&profile);
    let tab = open_text(&mut first, &original)?;
    open_text(&mut second, &original)?;
    edit(&mut first, "甲")?;
    edit(&mut second, "乙")?;
    send(&mut second, Msg::Command(Command::Save))?;
    let committed = fs::read_to_string(&original)?;
    assert_eq!(committed, "乙原件");
    for _ in 0..2 {
        send(&mut first, Msg::Command(Command::Save))?;
        assert!(
            matches!(&first.modal, Some(Modal::Confirm { detail, action: Confirm::SaveCopy(id), .. })
            if *id == tab && detail.contains("另一个窗口已更改"))
        );
        send(&mut first, Msg::Cancel)?;
        assert_eq!(fs::read_to_string(&original)?, committed);
    }
    Ok(())
}

#[test]
fn save_freezes_revision_and_acknowledges_only_the_matching_tab() -> Result<()> {
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    let path = temp.path().join("两次输入.md");
    fs::write(&path, "")?;
    let mut s = start(&profile);
    let id = open_text(&mut s, &path)?;
    edit(&mut s, "先保存")?;
    let publication = s.dispatch(Msg::Command(Command::Save))?;
    assert!(s.tab().working);
    edit(&mut s, "再输入")?;
    let other = temp.path().join("旁边.txt");
    fs::write(&other, "旁边")?;
    let second = open_text(&mut s, &other)?;
    assert_ne!(second, id);
    // Run the real publication after the second edit and after switching tabs.
    let mut results = outputs(publication);
    assert_eq!(results.len(), 1);
    let _next_timer = s.dispatch(results.pop().unwrap())?;
    assert_eq!(s.active, second);
    assert_eq!(fs::read_to_string(&path)?, "先保存");
    assert!(s.tabs[s.index(id).unwrap()].pending());
    send(&mut s, Msg::Select(id))?;
    assert_eq!(s.writer().unwrap().source(), Some("先保存再输入"));
    send(&mut s, Msg::Command(Command::Save))?;
    assert_eq!(s.tab().state(), "已保存");
    assert_eq!(fs::read_to_string(&path)?, "先保存再输入");
    assert_eq!(s.db()?.backups()?.len(), 2);
    Ok(())
}
#[test]
fn legacy_encoding_confirm_cancel_creates_no_draft() -> Result<()> {
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    let path = temp.path().join("编码.txt");
    fs::write(&path, [0xc5, 0xe4, 0xd6, 0xc3])?;
    let mut shell = start(&profile);
    open_text(&mut shell, &path)?;
    assert!(matches!(shell.modal, Some(Modal::Encoding { .. })));
    let meta = shell.db()?.inspect(&path)?.metadata;
    assert!(shell.db()?.existing_binding(&meta)?.is_none());
    send(&mut shell, Msg::Cancel)?;
    assert_eq!(shell.tabs.len(), 1);
    assert!(shell.db()?.existing_binding(&meta)?.is_none());
    open_text(&mut shell, &path)?;
    send(&mut shell, Msg::ChooseEncoding(TextEncoding::Gbk))?;
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(shell.writer().unwrap().note_text()?, "配置");
    assert_eq!(fs::read(path)?, [0xc5, 0xe4, 0xd6, 0xc3]);
    Ok(())
}
#[test]
fn note_tree_workspace_shortcut_search_and_edit_through_modal() -> Result<()> {
    let temp = TempDir::new()?;
    let mut s = start(&temp.path().join("profile"));
    send(&mut s, Msg::Command(Command::New))?;
    send(&mut s, Msg::FormText("父页面".into()))?;
    send(&mut s, Msg::Confirm)?;
    let Origin::Note { id: parent, .. } = s.tab().origin else {
        panic!("expected workspace tab")
    };
    edit(&mut s, "开头：失物招领")?;
    send(&mut s, Msg::Command(Command::Save))?;
    assert_eq!(s.tab().state(), "已保存");
    let parent_tab = s.active;
    send(&mut s, Msg::Act(Act::NewNote(Some(parent))))?;
    send(&mut s, Msg::FormText("子页".into()))?;
    send(&mut s, Msg::Confirm)?;
    let Origin::Note { id: child, .. } = s.tab().origin else {
        panic!("expected workspace tab")
    };
    assert_eq!(
        s.db()?
            .tree()?
            .iter()
            .find(|p| p.id == child)
            .unwrap()
            .parent,
        Some(parent)
    );
    send(&mut s, Msg::Act(Act::Favorite(child, true)))?;
    edit(&mut s, "收藏后修改")?;
    send(&mut s, Msg::Command(Command::Save))?;
    assert_eq!(s.db()?.note(child)?, "收藏后修改");
    assert!(
        s.db()?
            .tree()?
            .iter()
            .find(|p| p.id == child)
            .unwrap()
            .favorite
    );
    send(&mut s, Msg::Command(Command::Search))?;
    assert!(s.modal.is_some());
    send(&mut s, Msg::Search("招领".into()))?;
    let Some(Modal::Search { rows, .. }) = &s.modal else {
        panic!("missing search modal")
    };
    assert!(
        rows.iter()
            .any(|r| r.doc == parent && r.snippet.contains("失物招领"))
    );
    send(&mut s, Msg::Confirm)?;
    assert_eq!(s.active, parent_tab);
    assert!(s.modal.is_none());
    edit(&mut s, "新")?;
    send(&mut s, Msg::Command(Command::Save))?;
    assert_eq!(s.db()?.note(parent)?, "开头：失物新招领");
    let w = s.writer().unwrap().input_window()?;
    send(&mut s, Msg::Command(Command::SwitchMode))?;
    let new_window = s.writer().unwrap().input_window()?;
    assert_eq!((new_window.head, new_window.anchor), (w.head, w.anchor));
    send(&mut s, Msg::Command(Command::Undo))?;
    assert_eq!(s.writer().unwrap().source(), Some("开头：失物招领"));
    send(&mut s, Msg::Command(Command::Redo))?;
    assert_eq!(s.writer().unwrap().source(), Some("开头：失物新招领"));
    Ok(())
}

#[test]
fn directory_management_uses_real_storage_guards_and_exclusive_restore() -> Result<()> {
    let temp = TempDir::new()?;
    let files = temp.path().join("授权");
    fs::create_dir(&files)?;
    let mut s = start(&temp.path().join("profile"));
    s.dialogs = Box::new(Picker {
        directory: RefCell::new(VecDeque::from([files.clone()])),
        ..Default::default()
    });
    send(&mut s, Msg::Act(Act::AddRoot))?;
    assert_eq!(s.nav, Nav::Folder);
    send(&mut s, Msg::Act(Act::Form(Form::NewFolder)))?;
    send(&mut s, Msg::FormText("../外部".into()))?;
    let e = send(&mut s, Msg::Confirm);
    assert!(e.is_err());
    assert!(!temp.path().join("外部").exists());
    fs::write(files.join("测试.txt"), "源文")?;
    send(&mut s, Msg::Act(Act::Recycle("测试.txt".into())))?;
    assert!(!files.join("测试.txt").exists());
    assert_eq!(s.trash.len(), 1);
    fs::write(files.join("测试.txt"), "新文")?;
    let receipt = s.trash[0].key.clone();
    assert!(send(&mut s, Msg::Act(Act::Restore(receipt.clone()))).is_err());
    assert_eq!(fs::read_to_string(files.join("测试.txt"))?, "新文");
    fs::remove_file(files.join("测试.txt"))?;
    send(&mut s, Msg::Act(Act::Restore(receipt)))?;
    assert_eq!(fs::read_to_string(files.join("测试.txt"))?, "源文");
    send(&mut s, Msg::Act(Act::RemoveRoot(files)))?;
    assert!(s.roots.is_empty() && s.root.is_none());
    Ok(())
}

#[test]
fn narrow_workbench_uses_injected_theme_in_the_real_editor_frame_and_releases_it_on_home()
-> Result<()> {
    use wenlan_model::drawing::{Rgba, Theme};
    let temp = TempDir::new()?;
    let path = temp.path().join("渲染.md");
    fs::write(&path, "# 窄窗\n\n中文 editor")?;
    let mut shell = start(&temp.path().join("profile"));
    let alternate = Theme::try_from_fn(|token| match token {
        T::AppShell
        | T::Sidebar
        | T::Toolbar
        | T::Paper
        | T::Card
        | T::Popover
        | T::Hover
        | T::Selected
        | T::OnPrimary
        | T::OnInteraction
        | T::OnSuccess
        | T::OnWarning
        | T::OnDanger => Rgba::rgb(18, 21, 25),
        _ => Rgba::rgb(239, 240, 241),
    })?;
    shell.ui = UiTheme::new(alternate.clone());
    let id = window::Id::unique();
    send(
        &mut shell,
        Msg::Event(
            id,
            Event::Window(window::Event::Resized(Size::new(510., 390.))),
            iced::event::Status::Ignored,
        ),
    )?;
    assert_eq!(shell.width, 510.);
    open_text(&mut shell, &path)?;
    send(
        &mut shell,
        Msg::Region(Rectangle::new(Point::ORIGIN, Size::new(280., 96.)), false),
    )?;
    let pixels = shell.frame.as_ref().unwrap().cpu(280, 96, 4. / 3.)?;
    let paper = alternate.color(T::Paper);
    assert_eq!(&pixels[..4], &[paper.r, paper.g, paper.b, paper.a]);
    assert!(pixels.chunks_exact(4).any(|px| px != &pixels[..4]));
    let _workbench = shell.view();
    drop(_workbench);
    let function_key = |key: keyboard::key::Named, code: keyboard::key::Code, modifiers| {
        let key = keyboard::Key::Named(key);
        Msg::Event(
            id,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: keyboard::key::Physical::Code(code),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            }),
            iced::event::Status::Ignored,
        )
    };
    send(
        &mut shell,
        function_key(
            keyboard::key::Named::F10,
            keyboard::key::Code::F10,
            keyboard::Modifiers::empty(),
        ),
    )?;
    assert!(shell.ribbon.is_some() && !shell.text_focus);
    send(
        &mut shell,
        function_key(
            keyboard::key::Named::F1,
            keyboard::key::Code::F1,
            keyboard::Modifiers::CTRL,
        ),
    )?;
    assert!(shell.collapsed);
    send(&mut shell, Msg::Select(0))?;
    assert!(shell.frame.is_none() && shell.bitmap.is_none() && shell.ime.is_none());
    let _home = shell.view();
    Ok(())
}

#[test]
fn home_creates_six_files_and_switching_spaces_preserves_open_tabs() -> Result<()> {
    let temp = TempDir::new()?;
    let mut shell = start(&temp.path().join("profile"));
    let extensions = ["docx", "xlsx", "pptx", "pdf", "md", "txt"];
    let paths: Vec<_> = extensions
        .iter()
        .map(|ext| temp.path().join(format!("示例.{ext}")))
        .collect();
    shell.dialogs = Box::new(Picker {
        save: RefCell::new(paths.iter().cloned().collect()),
        ..Default::default()
    });
    for (ext, path) in extensions.iter().zip(&paths) {
        send(&mut shell, Msg::Act(Act::NewFile((*ext).into())))?;
        assert_eq!(disk(&shell).file.path, *path);
        let bytes = fs::read(path)?;
        match *ext {
            "pdf" => assert!(bytes.starts_with(b"%PDF-")),
            "docx" | "xlsx" | "pptx" => assert!(bytes.starts_with(b"PK")),
            _ => assert!(bytes.is_empty()),
        }
    }
    assert_eq!(shell.recent.len(), 6);
    assert!(shell.pages.is_empty());
    send(&mut shell, Msg::Act(Act::NewNote(None)))?;
    send(&mut shell, Msg::FormText("设计纪要".into()))?;
    send(&mut shell, Msg::Confirm)?;
    let note_tab = shell.active;
    let first_space = shell.db()?.workspace_id();
    edit(&mut shell, "留在最初的空间")?;
    send(&mut shell, Msg::Act(Act::Form(Form::NewSpace)))?;
    send(&mut shell, Msg::FormText("第二空间".into()))?;
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(shell.nav, Nav::Tree);
    assert!(shell.pages.is_empty());
    assert_ne!(shell.db()?.workspace_id(), first_space);
    assert_eq!(shell.tabs.len(), 8);
    send(&mut shell, Msg::Select(note_tab))?;
    assert_eq!(shell.db()?.workspace_id(), first_space);
    let Origin::Note { id, .. } = shell.tab().origin else {
        panic!("expected manuscript")
    };
    assert_eq!(shell.db()?.note(id)?, "留在最初的空间");
    assert_eq!(shell.recent_pages.len(), 1);
    send(&mut shell, Msg::Command(Command::Search))?;
    send(&mut shell, Msg::Search("示例.txt".into()))?;
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(disk(&shell).file.path, paths[5]);
    Ok(())
}
