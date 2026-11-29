use super::*;

#[test]
fn session_and_drop_use_ordered_tabs_and_keep_encoding_choices_separate() -> Result<()> {
    let temp = TempDir::new()?;
    let profile = temp.path().join("profile");
    let first = temp.path().join("开场.md");
    let last = temp.path().join("结语.md");
    let ambiguous = temp.path().join("旧编码.txt");
    let gone = temp.path().join("已移走.md");
    std::fs::write(&first, "会议")?;
    std::fs::write(&last, "结语")?;
    std::fs::write(&ambiguous, [0xd6, 0xd0, 0xce, 0xc4])?;
    let snapshot = desktop::Session {
        position: Some([-560., 124.]),
        size: Some([880., 600.]),
        placement: Some([-560, 124, 320, 724]),
        maximized: true,
        tabs: vec![first.clone(), gone, ambiguous.clone()],
        active: Some(first.clone()),
    };
    snapshot.save(&profile)?;
    assert_eq!(desktop::Session::read(&profile), snapshot);
    let (mut s, queue) = Shell::boot(
        &profile,
        capture::Launch {
            profile: profile.clone(),
            capture: None,
            software: true,
            open: Some(last.clone()),
        },
    );
    settle(&mut s, queue)?;
    assert!(
        matches!(s.modal, Some(Modal::Encoding { .. })),
        "notice={} snapshot={:?}",
        s.notice,
        s.snapshot_session()
    );
    assert_eq!(
        s.snapshot_session().tabs,
        vec![first.clone(), ambiguous.clone(), last.clone()]
    );
    send(&mut s, Msg::ChooseEncoding(TextEncoding::Gbk))?;
    send(&mut s, Msg::Confirm)?;
    assert_eq!(
        s.snapshot_session().tabs,
        vec![first.clone(), ambiguous, last.clone()]
    );
    assert_eq!(disk(&s).file.path, last);
    send(
        &mut s,
        Msg::Preference(desktop::Preference::RememberSession(false)),
    )?;
    send(
        &mut s,
        Msg::Preference(desktop::Preference::BackupBeforeSave(false)),
    )?;
    send(
        &mut s,
        Msg::Preference(desktop::Preference::MarkdownTheme("paper".into())),
    )?;
    assert!(!s.desktop.prefs.backup_before_save);
    drop(s);
    let mut fresh = start(&profile);
    assert!(!fresh.desktop.prefs.backup_before_save);
    assert_eq!(fresh.desktop.prefs.markdown_theme, "paper");
    let job = fresh.drop_file(last.clone())?;
    let queued = fresh.drop_file(first.clone())?;
    settle(&mut fresh, queued)?;
    settle(&mut fresh, job)?;
    assert_eq!(fresh.snapshot_session().tabs, vec![last, first.clone()]);
    assert_eq!(disk(&fresh).file.path, first);
    Ok(())
}

#[test]
fn closing_tab_keeps_pointer_target_and_software_mode_skips_tweens() -> Result<()> {
    let temp = TempDir::new()?;
    let mut s = start(&temp.path().join("profile"));
    s.width = 750.;
    for i in 0..4 {
        let path = temp.path().join(format!("{i}.md"));
        fs::write(&path, "记录")?;
        open_text(&mut s, &path)?;
        s.sync_desktop();
    }
    let previous = Shell::normal_tab_width(s.width, s.tabs.len());
    s.desktop
        .interaction(desktop::Interaction::TabStrip(true), None);
    let id = s.active;
    send(&mut s, Msg::Close(id))?;
    s.sync_desktop();
    assert_eq!(s.desktop.locked_width, Some(previous));
    s.desktop
        .interaction(desktop::Interaction::TabStrip(false), None);
    assert_eq!(s.desktop.locked_width, None);
    s.cpu = true;
    s.collapsed = true;
    s.sync_desktop();
    assert_eq!(s.desktop.rail_width(), 0.);
    assert_eq!(s.desktop.ribbon_height(), 0.);
    assert_eq!(s.desktop.tab_progress(s.active), 1.);
    send(&mut s, Msg::Act(Act::EditorTab(2)))?;
    s.sync_desktop();
    assert!(!s.collapsed);
    assert_eq!(s.desktop.ribbon_height(), 84.);
    assert!(matches!(&s.tab().body,Body::Writing(w) if w.ribbon_tab == 2));
    Ok(())
}
