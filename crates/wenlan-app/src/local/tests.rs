use super::*;
use std::{fs, io::Read};
use tempfile::tempdir;

#[test]
fn closed_files_retain_distinct_directory_and_recent_save_labels_after_restart() -> Result<()> {
    let temp = tempdir()?;
    let profile = temp.path().join("profile");
    let root = temp.path().join("files");
    fs::create_dir(&root)?;
    let sources =
        ["bound.txt", "written.md", "draft.md", "unopened.txt"].map(|name| root.join(name));
    for source in &sources {
        fs::write(source, "原件")?;
    }
    let mut local = Local::open(&profile)?;
    local.select_root(&root)?;
    for (index, path) in sources.iter().take(3).enumerate() {
        let original = local.inspect(path)?.metadata;
        let mut binding = local.bind(&original)?;
        match index {
            1 => local.save(&mut binding, "已写回版本".as_bytes())?,
            2 => local.store_draft(&mut binding, "只在草稿".as_bytes())?,
            _ => {}
        }
    }
    fs::create_dir(root.join("folder"))?;
    drop(local);
    let local = Local::open(&profile)?;
    let listing = local.list("")?;
    let recent = local.recent()?;
    for rows in [&listing, &recent] {
        for (target, state) in
            sources
                .iter()
                .zip(["已绑定", "已写回 · SHA-256", "本地草稿 · 待写回"])
        {
            assert_eq!(
                rows.iter()
                    .find(|r| r.path == *target)
                    .unwrap()
                    .save_label(),
                Some(state)
            );
        }
    }
    assert_eq!(
        listing
            .iter()
            .find(|r| r.path == sources[3])
            .unwrap()
            .save_label(),
        None
    );
    assert_eq!(
        listing.iter().find(|r| r.directory).unwrap().save_label(),
        None
    );
    assert!(!recent.iter().any(|r| r.path == sources[3]));
    assert_eq!(fs::read_to_string(&sources[2])?, "原件");
    fs::write(&sources[1], "外部更改")?;
    local.inspect(&sources[1])?;
    assert_eq!(
        local
            .recent()?
            .iter()
            .find(|r| r.path == sources[1])
            .unwrap()
            .save_label(),
        Some("已绑定")
    );
    Ok(())
}
#[test]
fn concurrent_first_launches_choose_one_visible_workspace() -> Result<()> {
    let profile = tempdir()?;
    let starts = std::sync::Barrier::new(2);
    std::thread::scope(|s| -> Result<()> {
        let first = s.spawn(|| -> Result<Id> {
            starts.wait();
            Ok(Local::open(profile.path())?.workspace)
        });
        starts.wait();
        let second = Local::open(profile.path())?;
        assert_eq!(first.join().unwrap()?, second.workspace);
        let count: i64 = second.db.connection().query_row(
            "SELECT COUNT(*) FROM workspaces WHERE ws_id<>?",
            [DISK_WS],
            |r| r.get(0),
        )?;
        assert_eq!(count, 1);
        Ok(())
    })
}
#[test]
fn independent_notes_revision_tree_and_live_fts() -> Result<()> {
    let profile = tempdir()?;
    let mut local = Local::open(profile.path())?;
    let parent = local.create_note("笔记", None, "含中文初稿")?;
    let child = local.create_note("子页面", Some(parent), "次级文档")?;
    let rev = local.page_rev(parent)?;
    let rev2 = local.commit_note_at(parent, rev, "含中文修改")?;
    assert!(rev2 > rev);
    let mut worker = Local::worker(profile.path())?;
    assert_eq!(worker.note(parent)?, "含中文修改");
    assert!(worker.commit_note_at(parent, rev, "过期").is_err());
    drop(worker);
    assert!(
        local
            .set_note_meta_at(parent, rev, NoteMeta::Title("陈旧".into()))
            .is_err()
    );
    assert!(local.commit_note_at(parent, rev, "旧稿").is_err());
    assert_eq!(local.note(parent)?, "含中文修改");
    local.favorite(child, true)?;
    assert!(local.move_note(parent, Some(child)).is_err());
    let tree = local.tree()?;
    assert_eq!(tree.len(), 2);
    assert_eq!(tree[1].parent, Some(parent));
    assert!(tree[1].favorite);
    assert!(
        local
            .search("中文")?
            .iter()
            .any(|h| h.doc == parent && h.snippet.contains("中文修改"))
    );
    assert!(local.search("中文修")?.iter().any(|h| h.start_byte == 3));
    local.recycle_note(parent, true)?;
    assert!(local.tree()?.iter().all(|r| r.trashed));
    assert!(local.search("页面")?.is_empty());
    local.recycle_note(parent, false)?;
    local.move_note(child, None)?;
    local.rename_note(child, "新的标题")?;
    let title_hit = local
        .search("标题")?
        .into_iter()
        .find(|r| r.doc == child && r.kind == "documents")
        .unwrap();
    assert_eq!(title_hit.start_byte, 0);
    assert!(title_hit.snippet.contains("新的标题"));
    assert_eq!(local.note(child)?, "次级文档");
    Ok(())
}
#[test]
fn ambiguous_inspection_no_draft_and_snapshot_survives_restart() -> Result<()> {
    let temp = tempdir()?;
    let profile = temp.path().join("WenLan");
    let path = temp.path().join("稿.txt");
    fs::write(&path, [0xd6, 0xd0, 0xa2, 0xe3])?;
    let mut local = Local::open(&profile)?;
    let file = local.inspect(&path)?.metadata;
    assert!(local.existing_binding(&file)?.is_none());
    let mut binding = local.bind(&file)?;
    assert!(!binding.dirty && !binding.written);
    let mut data = vec![b'x'; 1024 * 1024];
    data[17] = 39;
    local.store_draft(&mut binding, data.as_slice())?;
    let rev = binding.revision;
    drop(local);
    let mut local = Local::open(&profile)?;
    let mut binding = local.bind(&local.inspect(&path)?.metadata)?;
    assert!(binding.dirty);
    assert_eq!(binding.revision, rev);
    let mut bytes = vec![];
    local
        .load_draft(&binding)?
        .unwrap()
        .read_to_end(&mut bytes)?;
    assert_eq!(bytes, data);
    local.store_draft(&mut binding, data.as_slice())?;
    assert_eq!(binding.revision, rev);
    let another = binding.clone();
    local.save(&mut binding, b"text".as_slice())?;
    assert!(binding.written && !binding.dirty);
    assert_eq!(fs::read(&path)?, b"text");
    assert!(local.load_draft(&binding)?.is_none());
    assert!(local.load_draft(&another).is_err());
    let backups = local.backups()?;
    assert_eq!(backups.len(), 1);
    let export = temp.path().join("备份.txt");
    local.export_backup(file.id, &export)?;
    assert_eq!(fs::read(&export)?, [0xd6, 0xd0, 0xa2, 0xe3]);
    assert!(local.export_backup(file.id, &export).is_err());
    local.restore_backup(file.id)?;
    assert_eq!(fs::read(&path)?, [0xd6, 0xd0, 0xa2, 0xe3]);
    Ok(())
}
#[test]
fn choose_a_specific_historical_original_by_digest() -> Result<()> {
    let temp = tempdir()?;
    let mut local = Local::open(&temp.path().join("profile"))?;
    let path = temp.path().join("v.md");
    fs::write(&path, "版本一")?;
    let file = local.inspect(&path)?.metadata;
    let mut binding = local.bind(&file)?;
    local.save(&mut binding, "版本二".as_bytes())?;
    local.save(&mut binding, "版本三".as_bytes())?;
    let versions = local.backups()?;
    assert_eq!(versions.len(), 2);
    let first = versions.iter().find(|v| v.digest == file.sha256).unwrap();
    assert!(!first.latest);
    let copy = temp.path().join("副本.md");
    local.export_backup_version(file.id, first.digest, &copy)?;
    assert_eq!(fs::read_to_string(copy)?, "版本一");
    local.restore_backup_version(file.id, first.digest)?;
    assert_eq!(fs::read_to_string(&path)?, "版本一");
    local.select_root(temp.path())?;
    local.recycle_file("v.md")?;
    let parked_copy = temp.path().join("回收后导出.md");
    local.export_backup_version(file.id, first.digest, &parked_copy)?;
    assert_eq!(fs::read_to_string(parked_copy)?, "版本一");
    assert!(!path.exists());
    Ok(())
}
#[test]
fn accepted_new_external_source_rebinds_only_after_decoding() -> Result<()> {
    let temp = tempdir()?;
    let path = temp.path().join("新原件.txt");
    let mut local = Local::open(&temp.path().join("profile"))?;
    fs::write(&path, "初始原件")?;
    let original = local.inspect(&path)?.metadata;
    let mut binding = local.bind(&original)?;
    local.save(&mut binding, "已写回稿".as_bytes())?;
    fs::write(&path, [0xc5, 0xe4, 0xd6, 0xc3])?;
    let external = local.inspect(&path)?.metadata;
    assert_eq!(external.id, original.id);
    assert!(local.existing_binding(&external)?.is_none());
    let old_state = local.db.file_center()?.binding(original.id, binding.doc)?;
    assert_eq!(old_state.base, Some(binding.file.sha256));
    let mut confirmed = local.bind(&external)?;
    assert_eq!(confirmed.doc, binding.doc);
    assert!(!confirmed.written);
    local.save(&mut confirmed, "确认后编辑".as_bytes())?;
    let backup = temp.path().join("已确认原件.txt");
    local.export_backup(original.id, &backup)?;
    assert_eq!(fs::read(backup)?, [0xc5, 0xe4, 0xd6, 0xc3]);
    Ok(())
}
#[test]
fn desktop_migration_activates_verified_copy_retaining_the_origin_and_prior_workspace() -> Result<()>
{
    let temp = tempdir()?;
    let old = temp.path().join("YanYe");
    let profile = temp.path().join("WenLan");
    fs::create_dir(&old)?;
    let source = r##"{"schemaVersion":1,"revision":3,"activeId":"legacy","collapsedIds":[],"pages":[{"id":"legacy","kind":"note","title":"旧文稿","parentId":null,"favorite":true,"createdAt":"2026-01-01","updatedAt":"2026-01-01","deletedAt":null,"markdown":"# 项目\n已迁入的中文正文","content":{}}]}"##;
    let legacy_file = old.join("workspace.json");
    fs::write(&legacy_file, source)?;
    let mut local = Local::open(&profile)?;
    let prior = local.create_note("原有工作区", None, "内容保持")?;
    assert_eq!(local.migrate(&old)?, 1);
    let archive = profile.join("file-backups");
    fs::create_dir_all(&archive)?;
    let archived = archive.join("旧代备份.md");
    fs::write(&archived, "归档")?;
    assert!(local.select_root(&archive).is_err());
    assert!(local.inspect(&archived).is_err());
    assert!(
        local
            .save_as(&archive.join("新增.md"), "不应写入".as_bytes())
            .is_err()
    );
    local.select_root(temp.path())?;
    assert!(!local.list("")?.iter().any(|p| p.path == profile));
    let neighbor = temp.path().join("正常邻居.md");
    fs::write(&neighbor, "允许")?;
    assert_eq!(
        local.inspect(&neighbor)?.metadata.bytes,
        "允许".len() as u64
    );
    assert_eq!(fs::read_to_string(&archived)?, "归档");
    let tree = local.tree()?;
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].title, "旧文稿");
    assert!(tree[0].favorite);
    assert!(local.note(tree[0].id)?.contains("已迁入的中文正文"));
    assert!(
        local
            .search("中文正文")?
            .iter()
            .any(|hit| hit.doc == tree[0].id)
    );
    assert_eq!(fs::read_to_string(&legacy_file)?, source);
    assert_eq!(Local::open(&profile)?.tree()?[0].id, tree[0].id);
    let original = Database::open(profile.join("workspace.sqlite"))?;
    let title: String = original.connection().query_row(
        "SELECT title FROM documents WHERE doc_id=?",
        [prior.to_bytes()],
        |row| row.get(0),
    )?;
    assert_eq!(title, "原有工作区");
    Ok(())
}
#[test]
fn save_conflict_keeps_disk_and_recoverable_draft() -> Result<()> {
    let temp = tempdir()?;
    let mut local = Local::open(&temp.path().join("profile"))?;
    let path = temp.path().join("x.md");
    fs::write(&path, "原件")?;
    let mut b = local.bind(&local.inspect(&path)?.metadata)?;
    let old = b.clone();
    local.store_draft(&mut b, "编辑".as_bytes())?;
    let mut stale = old;
    assert!(local.store_draft(&mut stale, "stale".as_bytes()).is_err());
    fs::write(&path, "外部修改")?;
    assert!(local.save(&mut b, "编辑".as_bytes()).is_err());
    assert!(b.dirty);
    assert_eq!(fs::read_to_string(&path)?, "外部修改");
    let mut s = String::new();
    local.load_draft(&b)?.unwrap().read_to_string(&mut s)?;
    assert_eq!(s, "编辑");
    Ok(())
}
#[test]
fn authorized_roots_browse_exclusive_creation_recycle_restore_and_import() -> Result<()> {
    let temp = tempdir()?;
    let profile = temp.path().join("profile");
    let root = temp.path().join("files");
    let other = temp.path().join("other");
    fs::create_dir(&root)?;
    fs::create_dir(&other)?;
    let mut local = Local::open(&profile)?;
    local.select_root(&other)?;
    local.select_root(&root)?;
    assert_eq!(local.roots()?.len(), 2);
    local.remove_root(&other)?;
    local.create_dir("", "项目")?;
    let f = local.create_file("项目", "测试.md")?.metadata;
    assert_eq!(local.list("项目")?.len(), 1);
    assert!(local.create_file("项目", "测试.md").is_err());
    assert!(local.create_dir("..", "逃逸").is_err());
    local.rename("项目/测试.md", "实例.md")?;
    local.move_file("项目/实例.md", "")?;
    local.recycle_file("实例.md")?;
    assert!(!root.join("实例.md").exists());
    assert_eq!(local.list("")?.len(), 1);
    assert!(local.recent()?.is_empty());
    let rows = local.trash_entries()?;
    assert_eq!(rows.len(), 1);
    fs::write(root.join("实例.md"), "新文件")?;
    assert!(local.restore_file(&rows[0].key).is_err());
    assert_eq!(fs::read_to_string(root.join("实例.md"))?, "新文件");
    fs::remove_file(root.join("实例.md"))?;
    local.restore_file(&rows[0].key)?;
    assert_eq!(local.inspect(&root.join("实例.md"))?.metadata.id, f.id);
    let note = local.import_note(&f, "独立正文")?;
    let wrong = other.join("错误.pdf");
    assert!(local.export_note(note, &wrong).is_err());
    assert!(!wrong.exists());
    let dst = other.join("导出.md");
    local.export_note(note, &dst)?;
    assert_eq!(fs::read_to_string(dst)?, "独立正文");
    assert_eq!(fs::read(root.join("实例.md"))?, b"");
    local.recycle_file("项目")?;
    let parked = fs::read_dir(&root)?
        .filter_map(|result| result.ok())
        .map(|e| e.path())
        .find(|p| {
            p.is_dir()
                && p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".wenlan-recycled-")
        })
        .unwrap();
    assert!(local.select_root(&parked).is_err());
    assert!(
        local
            .save_as(&parked.join("越界.txt"), b"test".as_slice())
            .is_err()
    );
    assert!(!parked.join("越界.txt").exists());
    Ok(())
}
