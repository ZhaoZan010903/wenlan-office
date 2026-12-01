//! Exercise the production message handlers and poll the actual file/SQLite worker
//! tasks. Only OS picker choices are substituted; all files and profiles are real.
use super::*;
mod gate;
mod office;
mod wave3;
mod wave56;
use iced::futures::StreamExt;
use std::{cell::RefCell, collections::VecDeque, fs};
use tempfile::TempDir;

#[derive(Default)]
struct Picker {
    documents: Option<PathBuf>,
    open: RefCell<VecDeque<PathBuf>>,
    save: RefCell<VecDeque<PathBuf>>,
    directory: RefCell<VecDeque<PathBuf>>,
}
impl Dialogs for Picker {
    fn documents(&self) -> Result<PathBuf> {
        self.documents.clone().context("缺少测试目录")
    }
    fn choose(
        &self,
        _: Option<isize>,
        kind: wenlan_app::local::DialogKind,
    ) -> iced::futures::future::BoxFuture<'static, Result<Option<wenlan_app::local::Selection>>>
    {
        use wenlan_app::local::{DialogKind, SaveTarget, Selection};
        let selected = match kind {
            DialogKind::Open => self.open.borrow_mut().pop_front().map(Selection::Path),
            DialogKind::Directory => self.directory.borrow_mut().pop_front().map(Selection::Path),
            DialogKind::Save(name) => {
                let path = self.save.borrow_mut().pop_front();
                return Box::pin(async move {
                    let Some(path) = path else { return Ok(None) };
                    let ext = Path::new(&name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .context("缺少保存格式")?;
                    let path = wenlan_app::local::path_with_extension(&path, ext)?;
                    let target = if path.exists() {
                        SaveTarget::existing(&path)?
                    } else {
                        SaveTarget::new_file(path)
                    };
                    Ok(Some(Selection::Save(target)))
                });
            }
        };
        Box::pin(async move { Ok(selected) })
    }
}

#[test]
fn cancelled_pickers_keep_the_active_tab_and_confirmed_saves_replace_the_right_file() -> Result<()>
{
    let temp = TempDir::new()?;
    let mut s = start(&temp.path().join("profile"));
    let source = temp.path().join("会议.MD");
    let dest = temp.path().join("交付.md");
    fs::write(&source, "源文件")?;
    fs::write(&dest, "旧副本")?;
    s.dialogs = Box::new(Picker {
        save: RefCell::new(VecDeque::from([temp.path().join("交付"), source.clone()])),
        ..Default::default()
    });
    let id = open_text(&mut s, &source)?;
    for _ in 0..8 {
        let first = s.dispatch(Msg::Act(Act::PickFile))?;
        let duplicate = s.dispatch(Msg::Act(Act::PickFile))?;
        assert!(s.on_selection.is_some());
        assert!(outputs(duplicate).is_empty());
        settle(&mut s, first)?;
        assert!(s.on_selection.is_none());
        assert_eq!(s.active, id);
    }
    edit(&mut s, "新增")?;
    send(&mut s, Msg::Command(Command::SaveAs))?;
    assert_eq!(fs::read_to_string(&dest)?, "新增源文件");
    assert_eq!(fs::read_to_string(&source)?, "源文件");
    send(&mut s, Msg::Select(id))?;
    send(&mut s, Msg::Command(Command::SaveAs))?;
    assert_eq!(fs::read_to_string(&source)?, "新增源文件");
    assert_eq!(s.active, id);
    assert!(!s.tab().disk_dirty());
    Ok(())
}

#[test]
fn folder_creation_handles_blank_uppercase_and_replacement_confirmation() -> Result<()> {
    let temp = TempDir::new()?;
    let folder = temp.path().join("文件夹");
    fs::create_dir(&folder)?;
    let mut shell = start(&temp.path().join("profile"));
    let name = folder.join("原件.TXT");
    fs::write(&name, "保存原件")?;
    let create = |s: &mut Shell, value: &str| -> Result<()> {
        send(s, Msg::Act(Act::SelectRoot(folder.clone())))?;
        send(s, Msg::NewInFolderMenu)?;
        let (_, _, action) = s
            .file_cards(s.menu_in_folder)
            .into_iter()
            .find(|c| c.0 == "TXT 文本")
            .context("TXT 新建入口")?;
        send(s, Msg::Act(action))?;
        send(s, Msg::FormText(value.into()))?;
        send(s, Msg::Confirm)
    };
    create(&mut shell, "  ")?;
    assert_eq!(disk(&shell).file.path, folder.join("未命名.txt"));
    create(&mut shell, "未命名")?;
    assert!(disk(&shell).file.path != folder.join("未命名.txt"));
    create(&mut shell, "新文件.TXT")?;
    assert_eq!(disk(&shell).file.path, folder.join("新文件.TXT"));
    create(&mut shell, "原件.TXT")?;
    assert!(matches!(
        shell.modal,
        Some(Modal::Confirm {
            action: Confirm::ReplaceNew(..),
            ..
        })
    ));
    send(&mut shell, Msg::Cancel)?;
    assert_eq!(fs::read_to_string(&name)?, "保存原件");
    create(&mut shell, "原件.TXT")?;
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(disk(&shell).file.path, name);
    assert_eq!(fs::read_to_string(&name)?, "");
    Ok(())
}

#[test]
fn sidebar_shortcut_preserves_home_rail_and_toggles_the_files_pane() -> Result<()> {
    let temp = TempDir::new()?;
    let mut shell = start(&temp.path().join("profile"));
    shell.cpu = true;
    send(&mut shell, Msg::Command(Command::Sidebar))?;
    shell.sync_desktop();
    assert_eq!(shell.desktop.rail_width(), 56.);
    send(&mut shell, Msg::Act(Act::Nav(Nav::Recent)))?;
    assert!(shell.desktop.files_visible);
    send(&mut shell, Msg::Command(Command::Sidebar))?;
    assert!(!shell.desktop.files_visible);
    shell.sync_desktop();
    assert_eq!(shell.desktop.rail_width(), 56.);
    send(&mut shell, Msg::Command(Command::Sidebar))?;
    assert!(shell.desktop.files_visible);
    Ok(())
}

#[test]
fn failed_open_reports_the_filename_in_a_visible_dialog() -> Result<()> {
    let temp = TempDir::new()?;
    let mut s = start(&temp.path().join("profile"));
    let path = temp.path().join("损坏的合同.docx");
    fs::write(&path, [])?;
    let task = s.update(Msg::Act(Act::Open(path)));
    for reply in outputs(task) {
        let _ = s.update(reply);
    }
    assert_eq!(s.tabs.len(), 1);
    assert!(
        matches!(s.modal, Some(Modal::Info { ref detail, .. }) if detail.contains("损坏的合同.docx"))
    );
    Ok(())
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
        if *id == first && title.contains("会议.md") && detail.contains("文件已被其他程序修改"))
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
    send(&mut shell, Msg::Context(context::Event::Discard(first)))?;
    assert!(shell.index(first).is_none());
    drop(shell);
    let mut reopened = start(&profile);
    open_text(&mut reopened, &original)?;
    assert_eq!(reopened.writer().unwrap().source(), Some("外部新内容"));
    assert!(!reopened.tab().disk_dirty());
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
    send(&mut s, Msg::Act(Act::NewNote(None)))?;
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
fn file_center_location_filter_row_actions_and_settings_remain_independent() -> Result<()> {
    use center::{Action, FolderPlace};
    use context::{Event, Target};
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    let favorite = temp.path().join("常用");
    let folder = temp.path().join("查看");
    fs::create_dir(&favorite)?;
    fs::create_dir_all(folder.join("子目录"))?;
    let first = folder.join("资料一.MD");
    let second = folder.join("资料二.md");
    let unknown = folder.join("示例.zzz");
    for p in [&first, &second, &unknown] {
        fs::write(p, "示例")?;
    }
    let mut s = start(&profile);
    send(&mut s, Msg::Act(Act::SelectRoot(favorite.clone())))?;
    send(&mut s, Msg::Center(Action::BrowseDrive(folder.clone())))?;
    assert_eq!(
        s.center_state.place,
        Some(FolderPlace::Drive(folder.clone()))
    );
    assert_eq!(s.roots, [favorite.clone()]);
    let quick = s.browse_place(&folder, FolderPlace::Quick("Documents"))?;
    settle(&mut s, quick)?;
    assert_eq!(s.center_state.place, Some(FolderPlace::Quick("Documents")));
    assert_eq!(s.db()?.roots()?, [favorite.clone()]);
    send(&mut s, Msg::Center(Action::FolderQuery("一.md".into())))?;
    let visible = s.center_state.visible(&s.entries, true);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].path, first);
    send(&mut s, Msg::Center(Action::FolderQuery("查看".into())))?;
    assert!(s.center_state.visible(&s.entries, true).is_empty());
    send(&mut s, Msg::Center(Action::FolderQuery("".into())))?;
    let sub = folder.join("子目录");
    send(&mut s, Msg::Context(Event::FilePress(sub.clone(), true)))?;
    assert_eq!(s.active, 0);
    assert_eq!(s.interactions.selected, Some((sub.clone(), true)));
    assert!(s.relative.is_empty());
    let menu = s.context_items(&Target::File(sub.clone(), true), None);
    assert!(
        !menu
            .iter()
            .any(|i| matches!(i.label, "历史备份" | "置顶" | "取消置顶"))
    );
    send(
        &mut s,
        Msg::Context(Event::FileOp(sub, true, Command::OpenRow)),
    )?;
    assert_eq!(s.relative, "子目录");
    send(&mut s, Msg::Act(Act::Up))?;
    let unsupported = s.context_items(&Target::File(unknown, false), None);
    assert!(unsupported[0].label.contains("暂不支持"));
    send(&mut s, unsupported[0].msg.clone())?;
    assert!(matches!(s.modal, Some(Modal::Info { .. })));
    send(&mut s, Msg::Cancel)?;
    for (nav, path) in [(Nav::Home, &first), (Nav::Recent, &second)] {
        send(&mut s, Msg::Act(Act::Nav(nav)))?;
        send(&mut s, Msg::Context(Event::FilePress(path.clone(), false)))?;
        assert_eq!(&disk(&s).file.path, path);
    }
    send(&mut s, Msg::Act(Act::Nav(Nav::Settings)))?;
    send(
        &mut s,
        Msg::Preference(desktop::Preference::MarkdownTheme("night".into())),
    )?;
    let mut themed = 0;
    for tab in &s.tabs {
        if let Body::Writing(w) = &tab.body {
            assert_eq!(w.theme, writing::ManuscriptTheme::Night);
            themed += 1;
        }
    }
    assert_eq!(themed, 2);
    send(&mut s, Msg::Act(Act::RemoveRoot(favorite)))?;
    assert_eq!(s.nav, Nav::Settings);
    assert_eq!(s.root.as_ref(), Some(&folder));
    assert!(s.roots.is_empty());
    s.dialogs = Box::new(Picker {
        directory: RefCell::new(VecDeque::from([folder.clone()])),
        ..Default::default()
    });
    send(&mut s, Msg::Act(Act::AddRoot))?;
    assert_eq!(s.nav, Nav::Settings);
    assert_eq!(s.roots, [folder.clone()]);
    drop(s);
    let mut s = start(&profile);
    send(&mut s, Msg::Act(Act::Folder("子目录".into())))?;
    send(&mut s, Msg::Act(Act::Nav(Nav::Settings)))?;
    send(&mut s, Msg::Act(Act::RemoveRoot(folder.clone())))?;
    assert_eq!(s.nav, Nav::Settings);
    assert_eq!(s.root.as_ref(), Some(&folder));
    assert_eq!(s.relative, "子目录");
    assert!(s.roots.is_empty());
    drop(s);
    assert!(Local::open(&profile)?.roots()?.is_empty());
    Ok(())
}

#[test]
fn file_center_backup_integrity_and_filter_use_the_selected_version_and_file() -> Result<()> {
    let temp = TempDir::new()?;
    let mut shell = start(&temp.path().join("profile"));
    let paths = [temp.path().join("甲.md"), temp.path().join("乙.md")];
    for path in &paths {
        fs::write(path, "内容相同")?;
        let local = shell.db_mut()?;
        let mut b = local.bind(&local.inspect(path)?.metadata)?;
        local.save(&mut b, "修订".as_bytes())?;
    }
    send(
        &mut shell,
        Msg::Center(center::Action::History(paths[0].clone())),
    )?;
    assert_eq!(shell.center_state.history.as_ref(), Some(&paths[0]));
    assert_eq!(shell.backups.len(), 2);
    assert_eq!(shell.center_state.integrity.len(), 2);
    assert_eq!(shell.backups[0].digest, shell.backups[1].digest);
    for b in &shell.backups {
        assert_eq!(
            shell.center_state.integrity.get(&(b.id, b.digest)),
            Some(&true)
        );
        assert!(b.time_label.starts_with("备份于 "));
        assert!(paths.contains(&b.path));
    }
    send(&mut shell, Msg::Act(Act::Nav(Nav::Backups)))?;
    assert!(shell.center_state.history.is_none());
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
fn home_offers_editable_formats_and_switching_spaces_preserves_open_tabs() -> Result<()> {
    let temp = TempDir::new()?;
    let mut shell = start(&temp.path().join("profile"));
    let pdf = temp.path().join("未命名.pdf");
    shell.dialogs = Box::new(Picker {
        documents: Some(temp.path().into()),
        ..Default::default()
    });
    assert_eq!(
        shell.file_cards(false).map(|(s, _, _)| s),
        [
            "Word 文档",
            "Excel 工作簿",
            "PPT 演示",
            "PDF 文档",
            "Markdown",
            "TXT 文本"
        ]
    );
    for (_, _, action) in shell.file_cards(false) {
        send(&mut shell, Msg::Act(action))?;
    }
    for ext in ["docx", "xlsx", "pptx"] {
        assert!(!temp.path().join(format!("未命名.{ext}")).exists());
    }
    assert_eq!(
        shell
            .tabs
            .iter()
            .filter(|t| matches!(&t.body,Body::Office(p) if p.editable()))
            .count(),
        3
    );
    assert!(!temp.path().join("未命名.md").exists());
    assert!(!temp.path().join("未命名.txt").exists());
    assert!(fs::read(&pdf)?.starts_with(b"%PDF-"));
    assert_eq!(shell.recent.len(), 1);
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
    send(&mut shell, Msg::Search("未命名.pdf".into()))?;
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(disk(&shell).file.path, pdf);
    Ok(())
}

#[test]
fn untitled_save_cancel_retry_and_concurrent_edits_keep_the_original_tab() -> Result<()> {
    use wenlan_app::local::SaveTarget;
    let temp = TempDir::new()?;
    let mut shell = start(&temp.path().join("profile"));
    shell.dialogs = Box::new(Picker::default());
    send(
        &mut shell,
        Msg::Act(Act::SelectRoot(temp.path().to_owned())),
    )?;
    send(&mut shell, Msg::NewMenu)?;
    let (_, _, action) = shell
        .file_cards(shell.menu_in_folder)
        .into_iter()
        .find(|c| c.0 == "Markdown")
        .context("Markdown 新建入口")?;
    send(&mut shell, Msg::Act(action.clone()))?;
    let id = shell.active;
    assert_eq!(shell.tab().title, "未命名.md");
    edit(&mut shell, "第一段")?;
    send(&mut shell, Msg::Act(action))?;
    let other = shell.active;
    assert_eq!(shell.tab().title, "未命名 (2).md");
    send(&mut shell, Msg::Tick)?;
    send(&mut shell, Msg::Close(other))?;
    assert_eq!(shell.active, id);
    assert!(shell.recent.is_empty() && !shell.debouncing);
    send(&mut shell, Msg::Select(0))?;
    send(&mut shell, Msg::Command(Command::Search))?;
    send(&mut shell, Msg::Search("未命名.md".into()))?;
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(shell.active, id);
    send(&mut shell, Msg::Exit)?;
    assert!(matches!(
        shell.modal,
        Some(Modal::Confirm {
            action: Confirm::Close(_),
            ..
        })
    ));
    send(&mut shell, Msg::Confirm)?; // Cancel the native picker.
    assert!(!shell.closing && !shell.tab().working && !shell.tab().close_after);
    assert_eq!(shell.writer().unwrap().source(), Some("第一段"));
    // A failed publication leaves the document available to retry.
    let dest = temp.path().join("手稿.md");
    let stale_choice = SaveTarget::new_file(dest.clone());
    fs::write(&dest, "其他程序先创建")?;
    let task = shell.first_save_to(id, true, stale_choice)?;
    settle(&mut shell, task)?;
    assert!(!shell.tab().working && !shell.tab().close_after);
    assert!(matches!(shell.tab().origin, Origin::Untitled { .. }));
    assert_eq!(fs::read_to_string(&dest)?, "其他程序先创建");
    send(&mut shell, Msg::Cancel)?;
    shell.dialogs = Box::new(Picker {
        save: RefCell::new([dest.clone()].into()),
        ..Default::default()
    });
    let picker = shell.dispatch(Msg::Command(Command::Save))?;
    let reply = outputs(picker).pop().context("missing picker result")?;
    let task = shell.dispatch(reply)?;
    edit(&mut shell, "第二段")?;
    settle(&mut shell, task)?;
    assert_eq!(shell.tabs.len(), 2);
    assert_eq!(shell.active, id);
    assert_eq!(disk(&shell).file.path, dest);
    assert_eq!(fs::read_to_string(&dest)?, "第一段");
    assert_eq!(shell.writer().unwrap().source(), Some("第一段第二段"));
    assert_eq!(shell.recent.len(), 1);
    send(&mut shell, Msg::Command(Command::Undo))?;
    assert_eq!(shell.writer().unwrap().source(), Some("第一段"));
    send(&mut shell, Msg::Command(Command::Save))?;
    assert!(!shell.tab().disk_dirty());
    Ok(())
}

#[test]
fn first_save_of_empty_txt_and_close_choices_preserve_or_discard_edits() -> Result<()> {
    let temp = TempDir::new()?;
    let mut shell = start(&temp.path().join("profile"));
    let dest = temp.path().join("空白.TXT");
    let on_exit = temp.path().join("关闭时保存.txt");
    shell.dialogs = Box::new(Picker {
        save: RefCell::new([dest.clone(), on_exit.clone()].into()),
        ..Default::default()
    });
    send(&mut shell, Msg::Act(Act::NewFile("txt".into())))?;
    let id = shell.active;
    send(&mut shell, Msg::Command(Command::SaveAs))?;
    assert_eq!(shell.active, id);
    assert!(fs::read(&dest)?.is_empty());
    send(&mut shell, Msg::Act(Act::NewFile("txt".into())))?;
    let discard = shell.active;
    edit(&mut shell, "舍弃的文字")?;
    send(&mut shell, Msg::Close(discard))?;
    send(&mut shell, Msg::Cancel)?;
    assert!(shell.index(discard).is_some());
    send(&mut shell, Msg::Close(discard))?;
    send(&mut shell, Msg::Context(context::Event::Discard(discard)))?;
    assert!(shell.index(discard).is_none());
    send(&mut shell, Msg::Act(Act::NewFile("txt".into())))?;
    let save = shell.active;
    edit(&mut shell, "保留的文字")?;
    send(&mut shell, Msg::Exit)?;
    send(&mut shell, Msg::Confirm)?;
    assert!(shell.index(save).is_none());
    assert_eq!(fs::read_to_string(&on_exit)?, "保留的文字");
    Ok(())
}

#[test]
fn close_choices_save_discard_cancel_and_safe_conflict_reload() -> Result<()> {
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    let path = temp.path().join("选择.md");
    fs::write(&path, "原件")?;
    let mut shell = start(&profile);
    let id = open_text(&mut shell, &path)?;
    edit(&mut shell, "编辑")?;
    send(&mut shell, Msg::Close(id))?;
    let choices = shell.modal_actions(shell.modal.as_ref().unwrap());
    assert_eq!(
        choices.iter().map(|(l, _)| *l).collect::<Vec<_>>(),
        ["保存并关闭 (Y)", "不保存 (N)", "取消 (Esc)"]
    );
    send(&mut shell, Msg::Cancel)?;
    assert!(shell.index(id).is_some() && shell.text_focus);
    send(&mut shell, Msg::Close(id))?;
    send(&mut shell, Msg::Confirm)?;
    assert!(shell.index(id).is_none());
    assert_eq!(fs::read_to_string(&path)?, "编辑原件");
    let id = open_text(&mut shell, &path)?;
    edit(&mut shell, "再改")?;
    let t = shell.autosave(id)?;
    settle(&mut shell, t)?;
    send(&mut shell, Msg::Close(id))?;
    send(&mut shell, Msg::Context(context::Event::Discard(id)))?;
    let id = open_text(&mut shell, &path)?;
    assert_eq!(shell.writer().unwrap().source(), Some("编辑原件"));
    edit(&mut shell, "本窗")?;
    fs::write(&path, "磁盘版本")?;
    send(&mut shell, Msg::Command(Command::Save))?;
    assert_eq!(shell.modal_actions(shell.modal.as_ref().unwrap()).len(), 3);
    send(&mut shell, Msg::Context(context::Event::DiskVersion(id)))?;
    assert!(shell.modal.is_none() && !shell.tab().disk_dirty());
    assert_eq!(shell.writer().unwrap().source(), Some("磁盘版本"));
    Ok(())
}

#[test]
fn context_submenus_keep_selection_trap_keys_and_apply_to_the_right_tab() -> Result<()> {
    use iced::keyboard::{Key, Modifiers, key::Named};
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    let path = temp.path().join("文字.md");
    fs::write(&path, "正文")?;
    let mut shell = start(&profile);
    let id = open_text(&mut shell, &path)?;
    send(
        &mut shell,
        Msg::Context(context::Event::Open(context::Target::Editor(id))),
    )?;
    assert!(!shell.text_focus);
    let target = context::Target::Editor(id);
    let groups = shell.context_items(&target, None);
    assert!(groups.iter().any(|i| i.label == "插入块"));
    for _ in 0..3 {
        let _ = shell.context_key(&Key::Named(Named::ArrowDown), Modifiers::empty())?;
    }
    let _ = shell.context_key(&Key::Named(Named::ArrowRight), Modifiers::empty())?;
    let task = shell.context_key(&Key::Named(Named::Enter), Modifiers::empty())?;
    settle(&mut shell, task)?;
    assert!(shell.interactions.menu.is_none() && shell.text_focus);
    assert!(shell.writer().unwrap().source().unwrap().contains('#'));
    let other = temp.path().join("另一页.md");
    fs::write(&other, "其他")?;
    let other = open_text(&mut shell, &other)?;
    send(
        &mut shell,
        Msg::Context(context::Event::CloseTabs(other, false)),
    )?;
    assert!(
        matches!(shell.modal.as_ref(),Some(Modal::Confirm{action:Confirm::Close(dirty),..}) if *dirty==id)
    );
    send(&mut shell, Msg::Cancel)?;
    assert!(shell.index(id).is_some() && shell.index(other).is_some());
    Ok(())
}

#[path = "desktop/restore_tests.rs"]
mod desktop_restore;
#[test]
fn undo_toast_restores_the_exact_recycled_file_and_its_own_line_edit() -> Result<()> {
    use wenlan_doc::text::LineCommand;
    let tmp = TempDir::new()?;
    let dir = tmp.path().join("文档");
    fs::create_dir(&dir)?;
    let path = dir.join("行.txt");
    fs::write(&path, b"b\na\n")?;
    let mut shell = start(&tmp.path().join("profile"));
    send(&mut shell, Msg::Act(Act::SelectRoot(dir)))?;
    let _timer = shell.dispatch(Msg::Act(Act::Recycle("行.txt".into())))?;
    assert!(!path.exists());
    assert!(matches!(
        shell.interactions.toast,
        Some(context::Toast::Recycle(_))
    ));
    send(&mut shell, Msg::Context(context::Event::ToastUndo))?;
    assert_eq!(fs::read(&path)?, b"b\na\n");
    let id = open_text(&mut shell, &path)?;
    let original = shell.writer().unwrap().note_text()?;
    let _timer = shell.dispatch(Msg::Writing(id, WritingMsg::Line(LineCommand::Duplicate)))?;
    assert!(matches!(shell.interactions.toast,Some(context::Toast::Lines(tab,_)) if tab==id));
    assert_ne!(shell.writer().unwrap().note_text()?, original);
    send(&mut shell, Msg::Context(context::Event::ToastUndo))?;
    assert_eq!(shell.writer().unwrap().note_text()?, original);
    Ok(())
}

#[test]
fn global_search_reads_unsaved_text_and_cancels_old_results() -> Result<()> {
    let temp = TempDir::new()?;
    let mut shell = start(&temp.path().join("profile"));
    let path = temp.path().join("文稿.md");
    fs::write(&path, "原文")?;
    let id = open_text(&mut shell, &path)?;
    edit(&mut shell, "前缀🌿正文命中")?;
    send(&mut shell, Msg::Command(Command::Search))?;
    let stale = shell.dispatch(Msg::Search("前缀".into()))?;
    send(&mut shell, Msg::Search("正文命中".into()))?;
    settle(&mut shell, stale)?;
    assert_eq!(shell.center_state.hits.len(), 1);
    send(&mut shell, Msg::Confirm)?;
    assert_eq!(shell.active, id);
    let w = shell.writer().unwrap();
    let view = w.input_window()?;
    let units: Vec<_> = view.text.encode_utf16().collect();
    assert_eq!(
        String::from_utf16(&units[view.anchor.min(view.head)..view.head.max(view.anchor)])?,
        "正文命中"
    );
    assert_eq!(fs::read_to_string(&path)?, "原文");
    send(&mut shell, Msg::Command(Command::Search))?;
    assert!(shell.center_state.hits.is_empty());
    Ok(())
}

#[test]
fn stale_active_and_empty_tab_collection_recover_to_pinned_home() -> Result<()> {
    let root = TempDir::new()?;
    let mut shell = start(&root.path().join("profile"));
    shell.active = u64::MAX;
    assert!(matches!(shell.tab().body, Body::Home));
    shell.tabs.clear();
    assert!(matches!(shell.tab().body, Body::Home));
    let _ = shell.dispatch(Msg::Close(u64::MAX))?;
    assert_eq!(shell.active, 0);
    assert_eq!(shell.tabs.len(), 1);
    assert!(matches!(shell.tab().body, Body::Home));
    Ok(())
}
