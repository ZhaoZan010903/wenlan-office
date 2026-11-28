use super::*;
use tempfile::TempDir;

struct Fixture {
    _tmp: TempDir,
    profile: PathBuf,
    root: PathBuf,
    conn: Connection,
}
impl Fixture {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let profile = tmp.path().join("profile");
        let root = tmp.path().join("documents");
        fs::create_dir(&profile)?;
        fs::create_dir(&root)?;
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys=ON")?;
        conn.execute_batch(include_str!("../schema.sql"))?;
        conn.execute_batch(include_str!("../file_schema.sql"))?;
        let ws = 1u128.to_be_bytes();
        conn.execute("INSERT INTO workspaces(ws_id) VALUES(?)", [ws])?;
        conn.execute("INSERT INTO documents(doc_id,ws_id,kind,order_key,title) VALUES(?,?,'sheet',0,'sheet')",params![11u128.to_be_bytes(),ws])?;
        Ok(Self {
            _tmp: tmp,
            profile,
            root,
            conn,
        })
    }
    fn center(&self) -> Result<FileCenter<'_>> {
        let fc = FileCenter::open(&self.profile, &self.conn)?;
        fc.select_root(&self.root)?;
        Ok(fc)
    }
}
fn bytes(mut src: impl Read) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    src.read_to_end(&mut v)?;
    Ok(v)
}

fn workbook_package() -> Result<Vec<u8>> {
    use std::io::Cursor;
    use zip::{ZipWriter, write::SimpleFileOptions};
    let mut macros = cfb::CompoundFile::create(Cursor::new(Vec::new()))?;
    macros.create_storage("/VBA")?;
    macros
        .create_stream("/PROJECT")?
        .write_all(b"ID=\"{4BA63605-7377-40B6-A47C-D91BBED64B49}\"\r\nName=\"WenLan\"\r\n")?;
    macros
        .create_stream("/VBA/Module1")?
        .write_all(b"Sub LocalOnly()\r\nEnd Sub\r\n")?;
    let mut package = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default();
    for (name, data) in [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.ms-excel.sheet.macroEnabled.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="报价" sheetId="1" r:id="r1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="r2" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>42</v></c></row></sheetData></worksheet>"#,
        ),
    ] {
        package.start_file(name, opts)?;
        package.write_all(data.as_bytes())?;
    }
    package.start_file("xl/vbaProject.bin", opts)?;
    package.write_all(&macros.into_inner().into_inner())?;
    Ok(package.finish()?.into_inner())
}
#[test]
fn changed_save_keeps_previous_bytes_and_later_edits_dirty() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    let path = f.root.join("报价.csv");
    fs::write(&path, b"old")?;
    let original = c.open_relative("报价.csv")?.metadata;
    let doc = DocumentId::from_u128(11)?;
    c.import_binding(original.id, doc, 3, 4, Some(original.sha256), true, false)?;
    use wenlan_model::files::{CsvFormat, FormatDetails, TextEncoding, TextFormat};
    let options = FormatDetails::Csv(CsvFormat {
        text: TextFormat {
            encoding: TextEncoding::Gb18030,
            ..Default::default()
        },
        delimiter: b';',
    });
    c.set_format_options(original.id, doc, options.clone())?;
    assert_eq!(c.format_options(original.id, doc)?, Some(options.clone()));
    assert!(
        c.import_binding(
            original.id,
            DocumentId::from_u128(999)?,
            0,
            0,
            None,
            false,
            false
        )
        .is_err()
    );
    let intent = c.prepare_save(
        original.id,
        original.sha256,
        Some((doc, 4)),
        b"fresh".as_slice(),
    )?;
    c.mark_dirty(original.id, doc, 5)?;
    assert_eq!(c.publish(intent)?, original.id);
    assert_eq!(c.format_options(original.id, doc)?, Some(options));
    assert_eq!(c.publish(intent)?, original.id);
    assert_eq!(fs::read(&path)?, b"fresh");
    assert_eq!(bytes(c.backup_reader(original.id)?)?, b"old");
    assert_eq!(
        fs::read(
            f.profile
                .join("file-backups")
                .join(format!("{}.bak", uuid(original.id)))
        )?,
        b"old"
    );
    let state = c.binding(original.id, doc)?;
    assert_eq!(
        (state.saved_revision, state.current_revision, state.dirty),
        (4, 5, true)
    );
    let noop = c.prepare_save(
        original.id,
        state.base.unwrap(),
        Some((doc, 5)),
        b"fresh".as_slice(),
    )?;
    c.publish(noop)?;
    assert!(!c.binding(original.id, doc)?.dirty);
    assert_eq!(bytes(c.backup_reader(original.id)?)?, b"old");
    assert!(c.pending()?.is_empty());
    Ok(())
}
#[test]
fn interrupted_save_classifies_unchanged_new_and_conflicting_targets() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    let path = f.root.join("note.txt");
    fs::write(&path, b"a")?;
    let file = c.open_path(&path)?.metadata;
    let pending = c.prepare_save(file.id, file.sha256, None, b"b".as_slice())?;
    assert_eq!(c.recover()?, vec![(pending, IntentState::Retryable)]);
    fs::write(&path, b"foreign")?;
    assert!(c.publish(pending).is_err());
    assert_eq!(fs::read(&path)?, b"foreign");
    let target = f.root.join("recovered.txt");
    c.save_intent_as(pending, &target)?;
    assert_eq!(fs::read(&target)?, b"b");
    assert_eq!(c.pending()?, vec![(pending, IntentState::Conflict)]);
    let create = c.prepare_new(&f.root.join("new.csv"), None, b"x,y".as_slice())?;
    let stage = f.root.join(format!(".wenlan-{}.part", create.0));
    paths::move_exclusive(&stage, &f.root.join("new.csv"))?;
    let reopened = FileCenter::open(&f.profile, &f.conn)?;
    assert!(
        reopened
            .recover()?
            .contains(&(create, IntentState::Published))
    );
    assert_eq!(
        reopened.open_relative("new.csv")?.metadata.id,
        reopened.publish(create)?
    );
    let racer = c.prepare_new(&f.root.join("taken.md"), None, b"ours".as_slice())?;
    fs::write(f.root.join("taken.md"), b"theirs")?;
    assert!(c.publish(racer).is_err());
    assert_eq!(fs::read(f.root.join("taken.md"))?, b"theirs");
    Ok(())
}

#[test]
fn save_as_reads_live_document_revision_when_creating_its_binding() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    let doc = DocumentId::from_u128(11)?;
    f.conn.execute(
        "UPDATE documents SET doc_rev=7 WHERE doc_id=?",
        [doc.to_bytes()],
    )?;
    let pending = c.prepare_new_relative("", "fresh.csv", Some((doc, 7)), b"7,7".as_slice())?;
    f.conn.execute(
        "UPDATE documents SET doc_rev=8 WHERE doc_id=?",
        [doc.to_bytes()],
    )?;
    let id = c.publish(pending)?;
    let state = c.binding(id, doc)?;
    assert_eq!(
        (state.saved_revision, state.current_revision, state.dirty),
        (7, 8, true)
    );
    Ok(())
}
#[test]
fn directory_boundaries_markdown_encoded_links_and_binding_relocations() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    for name in [
        "bad.",
        "NUL.txt",
        "LPT².csv",
        "CONIN$",
        "COM9",
        "a:b",
        "a\\b",
        "x?",
        "..",
        "a/../../b",
        "A\u{0001}B",
    ] {
        assert!(valid_name(name).is_err(), "{name}");
    }
    assert!(valid_name(&"𠀀".repeat(128)).is_err());
    assert!(valid_name("普通 #1.md").is_ok());
    c.create_directory("", "sub")?;
    fs::write(f.root.join("sub").join("read.md"), b"hi")?;
    fs::write(f.root.join("图 #1.png"), b"\x89PNG\r\n\x1a\nsample")?;
    fs::write(f.root.join("table.csv"), b"sku,price")?;
    let id = c.open_relative("sub/read.md")?.metadata.id;
    let image = c.markdown_image(id, "../图%20%231.png?width=2#title")?;
    assert_eq!(image.mime, "image/png");
    assert_eq!(&bytes(image.reader)?[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        c.markdown_link(id, "../table.csv")?.metadata.format,
        FileFormat::Csv
    );
    for bad in [
        "../../x.png",
        "%2f%2fevil.invalid/x.png",
        "C:%5cfoo.png",
        "file:///tmp/x.png",
        "../CON.txt",
    ] {
        assert!(c.markdown_image(id, bad).is_err());
    }
    c.rename("sub", "moved")?;
    assert_eq!(
        c.open_recent(id)?.metadata.path,
        dunce::canonicalize(f.root.join("moved/read.md"))?
    );
    assert!(c.rename("moved/read.md", "read.txt").is_err());
    assert!(c.move_to("moved", "moved").is_err());
    assert!(c.open_relative("../profile/workspace.sqlite").is_err());
    Ok(())
}
#[test]
fn links_in_parent_components_are_rejected_before_using_their_target() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    let outside = f._tmp.path().join("elsewhere");
    fs::create_dir(&outside)?;
    fs::write(outside.join("outside.txt"), b"untouched")?;
    let link = f.root.join("alias");
    #[cfg(windows)]
    {
        let result = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()?;
        ensure!(
            result.status.success(),
            "could not create a junction fixture"
        );
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link)?;
    assert!(c.open_relative("alias/outside.txt").is_err());
    assert!(
        c.prepare_new_relative("alias", "new.md", None, b"x".as_slice())
            .is_err()
    );
    assert!(c.list("")?.iter().all(|entry| entry.path != link));
    assert!(!outside.join("new.md").exists());
    Ok(())
}

#[cfg(windows)]
#[test]
fn listing_uses_only_metadata_and_opening_a_shared_writer_allows_later_writes() -> Result<()> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let f = Fixture::new()?;
    let center = f.center()?;
    let path = f.root.join("正在同步的资料.txt");
    fs::write(&path, b"abc")?;
    let exclusive = OpenOptions::new().write(true).share_mode(0).open(&path)?;
    let rows = center.list_selected_directory(&f.root)?;
    assert!(
        rows.iter()
            .any(|r| r.path == path && r.bytes == 3 && !r.directory)
    );
    assert!(center.open_path(&path).is_err());
    drop(exclusive);
    let mut writer = OpenOptions::new()
        .append(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(&path)?;
    let mut opened = center.open_path(&path)?;
    assert_eq!(opened.metadata.bytes, 3);
    writer.write_all(b"def")?;
    writer.flush()?;
    let mut content = String::new();
    opened.reader.read_to_string(&mut content)?;
    assert_eq!(content, "abc");
    assert_eq!(
        opened.metadata.sha256,
        <[u8; 32]>::from(Sha256::digest(content.as_bytes()))
    );
    assert_eq!(fs::read(&path)?, b"abcdef");
    drop(writer);
    assert!(
        center
            .prepare_save(
                opened.metadata.id,
                opened.metadata.sha256,
                None,
                b"own".as_slice()
            )
            .is_err()
    );
    let fresh = center.open_path(&path)?;
    assert_eq!(bytes(fresh.reader)?, b"abcdef");
    Ok(())
}

#[test]
fn one_vanished_or_inaccessible_entry_leaves_its_accessible_sibling_visible() -> Result<()> {
    let f = Fixture::new()?;
    let center = f.center()?;
    let remaining = f.root.join("正常.txt");
    let disappearing = f.root.join("消失的入口");
    fs::write(&remaining, b"visible")?;
    #[cfg(windows)]
    {
        let result = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&disappearing)
            .arg(&f.profile)
            .output()?;
        ensure!(
            result.status.success(),
            "could not create a junction fixture"
        );
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&f.profile, &disappearing)?;
    let mut entries = fs::read_dir(&f.root)?.collect::<Vec<_>>();
    #[cfg(windows)]
    fs::remove_dir(&disappearing)?;
    #[cfg(unix)]
    fs::remove_file(&disappearing)?;
    entries.push(Err(io::ErrorKind::PermissionDenied.into()));
    entries.push(Err(io::ErrorKind::NotFound.into()));
    let rows = center.directory_rows(entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].path, remaining);
    Ok(())
}

#[test]
fn shared_writer_between_inspection_and_binding_cannot_pair_new_bytes_with_an_old_digest()
-> Result<()> {
    let f = Fixture::new()?;
    let center = f.center()?;
    let path = f.root.join("同步中的稿件.md");
    fs::write(&path, b"version A")?;
    let (write_now, wait_for_open) = std::sync::mpsc::sync_channel(0);
    let (writer_ready, wait_for_writer) = std::sync::mpsc::sync_channel(0);
    let opened = std::thread::scope(|scope| -> Result<OpenFile> {
        let writer_path = &path;
        let writer = scope.spawn(move || -> Result<()> {
            let mut writer = fs::OpenOptions::new().write(true).open(writer_path)?;
            writer_ready.send(())?;
            wait_for_open.recv()?;
            writer.write_all(b"version B")?;
            writer.sync_all()?;
            Ok(())
        });
        wait_for_writer.recv()?;
        let opened = center.open_path(&path);
        write_now.send(())?;
        writer.join().unwrap()?;
        opened
    })?;
    let state = center.bind_document(&opened.metadata, DocumentId::from_u128(11)?)?;
    let parsed = bytes(opened.reader)?;
    assert!(!state.dirty);
    assert_eq!(parsed, b"version A");
    assert_eq!(state.base, Some(Sha256::digest(&parsed).into()));
    assert_eq!(fs::read(&path)?, b"version B");
    let conflict = center
        .prepare_save(
            opened.metadata.id,
            opened.metadata.sha256,
            None,
            b"edit".as_slice(),
        )
        .unwrap_err();
    assert!(conflict.is::<OriginalChanged>());
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "requires a local Windows cloud sync root with placeholders"]
fn configured_cloud_root_can_be_selected_and_listed_without_hydration() -> Result<()> {
    let root = PathBuf::from(
        std::env::var_os("WENLAN_TEST_CLOUD_ROOT").context("set WENLAN_TEST_CLOUD_ROOT")?,
    );
    use windows_sys::Win32::System::SystemServices::{
        IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_CLOUD_MASK, IO_REPARSE_TAG_ONEDRIVE,
    };
    // fsutil exposes the physical tag even under Windows' legacy placeholder masking.
    // The application itself should work both with and without that masking.
    let result = std::process::Command::new("fsutil.exe")
        .args(["reparsepoint", "query"])
        .arg(&root)
        .output()?;
    ensure!(
        result.status.success(),
        "unable to query configured cloud root"
    );
    let report = String::from_utf8_lossy(&result.stdout).replace('\0', "");
    let root_tag = report
        .split_whitespace()
        .find_map(|s| {
            s.strip_prefix("0x")
                .and_then(|n| u32::from_str_radix(n, 16).ok())
        })
        .context("Windows did not return a reparse tag")?;
    ensure!(
        root_tag == IO_REPARSE_TAG_ONEDRIVE
            || root_tag & !IO_REPARSE_TAG_CLOUD_MASK == IO_REPARSE_TAG_CLOUD,
        "configured path must be a tagged cloud sync root; observed {root_tag:#x}"
    );
    let f = Fixture::new()?;
    let center = f.center()?;
    center.select_root(&root)?;
    let rows = center.list("")?;
    ensure!(
        !rows.is_empty(),
        "expected entries in the configured cloud root"
    );
    println!(
        "cloud directory selected; root tag={root_tag:#x}, entries listed={}, user file contents read=0",
        rows.len()
    );
    Ok(())
}
#[test]
fn streaming_exceeds_old_32_mib_limit_and_archived_base_survives_external_change() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    let target = f.root.join("large.txt");
    let size = 33 * 1024 * 1024 + 7;
    c.publish(c.prepare_new(&target, None, io::repeat(0x61).take(size))?)?;
    let opened = c.open_path(&target)?;
    assert_eq!(opened.metadata.bytes, size);
    drop(opened);
    let book = f.root.join("original.xlsm");
    let original_bytes = workbook_package()?;
    fs::write(&book, &original_bytes)?;
    let original = c.open_path(&book)?.metadata;
    c.pin_workbook_base(original.id, original.sha256)?;
    let doc = DocumentId::from_u128(11)?;
    c.import_binding(original.id, doc, 9, 9, Some(original.sha256), false, false)?;
    c.attach_workbook_base(original.id, doc, 9, original.sha256)?;
    assert_eq!(c.prune_workbook_bases(&Default::default())?, 0);
    assert_eq!(
        bytes(c.workbook_base_at(original.id, doc, 9)?)?,
        original_bytes
    );
    fs::write(&book, b"external bytes")?;
    assert!(c.checked_original(original.id, original.sha256).is_err());
    assert_eq!(
        bytes(c.workbook_base(original.id, original.sha256)?)?,
        original_bytes
    );
    let mut wrong = original.sha256;
    let independent = f.root.join("拷贝.xlsm");
    c.save_edited_copy(
        original.id,
        original.sha256,
        &independent,
        original_bytes.as_slice(),
    )?;
    assert_eq!(fs::read(&independent)?, original_bytes);
    assert_eq!(fs::read(book)?, b"external bytes");
    wrong[0] ^= 255;
    assert!(
        c.pin_imported_base(original.id, wrong, b"other".as_slice())
            .is_err()
    );
    let journal = f._tmp.path().join("snapshot");
    snapshot_assets(&f.conn, &f.profile, &journal)?;
    let blob = journal
        .join("blobs")
        .join(format!("{}.blob", hex::encode(original.sha256)));
    fs::write(blob, b"corrupt")?;
    assert!(verify_snapshot_assets(&f.conn, &journal).is_err());
    Ok(())
}

#[test]
fn location_recovery_reconciles_descendants_after_os_move() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    let old = c.create_directory("", "old")?;
    let dest = f.root.join("new");
    fs::write(old.join("draft.md"), b"draft")?;
    let id = c.open_relative("old/draft.md")?.metadata.id;
    c.record_location(&old, Some(&dest))?;
    paths::move_exclusive(&old, &dest)?;
    c.recover_locations()?;
    assert_eq!(c.open_recent(id)?.metadata.path, dest.join("draft.md"));
    c.record_location(&dest, None)?;
    c.recover_locations()?;
    assert!(c.open_recent(id).is_ok());
    Ok(())
}

#[test]
fn replacement_race_restores_external_object_and_keeps_candidate_for_save_as() -> Result<()> {
    let f = Fixture::new()?;
    let c = f.center()?;
    let path = f.root.join("src.md");
    fs::write(&path, b"initial")?;
    let file = c.open_path(&path)?.metadata;
    let h = c.prepare_save(file.id, file.sha256, None, b"draft".as_slice())?;
    // Model a crash immediately after the OS exchange captured a different
    // predecessor. Recovery checks both the hashes and the physical file IDs.
    fs::rename(&path, f.root.join("moved-original.md"))?;
    fs::write(&path, b"external")?;
    paths::replace_existing(
        &path.with_file_name(format!(".wenlan-{}.part", h.0)),
        &path,
        &path.with_file_name(format!(".wenlan-{}.displaced", h.0)),
    )?;
    assert_eq!(c.recover()?, vec![(h, IntentState::Conflict)]);
    assert_eq!(fs::read(&path)?, b"external");
    let copied = f.root.join("copy.md");
    c.save_intent_as(h, &copied)?;
    assert_eq!(fs::read(copied)?, b"draft");
    Ok(())
}

#[test]
fn competing_connections_get_one_intent_for_creation_and_one_for_overwrite() -> Result<()> {
    use crate::database::Database;
    use std::sync::Barrier;
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("wenlan");
    fs::create_dir(&profile)?;
    let db = Database::open(profile.join("workspace.sqlite"))?;
    let center = FileCenter::open(&profile, db.connection())?;
    let path = temp.path().join("compete.csv");
    for existing in [false, true] {
        if existing {
            fs::write(&path, b"baseline")?;
        }
        let source = if existing {
            Some(center.open_path(&path)?.metadata)
        } else {
            None
        };
        let gate = Barrier::new(2);
        let connections = [
            Database::open(profile.join("workspace.sqlite"))?,
            Database::open(profile.join("workspace.sqlite"))?,
        ];
        let results = std::thread::scope(|scope| {
            let mut workers = Vec::new();
            for (db, contents) in connections
                .into_iter()
                .zip([b"first".as_slice(), b"second".as_slice()])
            {
                let (gate, profile, path, source) = (&gate, &profile, &path, &source);
                workers.push(scope.spawn(move || -> Result<Intent> {
                    gate.wait();
                    let files = FileCenter::open(profile, db.connection())?;
                    if let Some(src) = source {
                        files.prepare_save(src.id, src.sha256, None, contents)
                    } else {
                        files.prepare_new(path, None, contents)
                    }
                }));
            }
            workers
                .into_iter()
                .map(|task| task.join().expect("file center worker panicked"))
                .collect::<Vec<_>>()
        });
        let mut successful = results.into_iter().filter_map(Result::ok);
        let h = successful.next().context("both contenders failed")?;
        assert!(successful.next().is_none());
        assert_eq!(center.pending()?.len(), 1);
        center.publish(h)?;
        assert!([b"first".as_slice(), b"second".as_slice()].contains(&fs::read(&path)?.as_slice()));
    }
    Ok(())
}

#[test]
fn killed_process_recovers_durable_prepare_and_published_replacement() -> Result<()> {
    use crate::database::Database;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};
    const CHILD_DIR: &str = "WENLAN_TEST_WRITE_CRASH_PROFILE";
    const PHASE: &str = "WENLAN_TEST_WRITE_CRASH_PHASE";
    if let Some(child) = std::env::var_os(CHILD_DIR) {
        let root = PathBuf::from(child);
        let profile = root.join("profile");
        let db = Database::open(profile.join("workspace.sqlite"))?;
        let c = FileCenter::open(&profile, db.connection())?;
        let path = root.join("bound.txt");
        let file = c.open_path(&path)?.metadata;
        let h = c.prepare_save(file.id, file.sha256, None, b"published".as_slice())?;
        if std::env::var(PHASE)? == "replaced" {
            // Exercise the actual durable phases, stopping precisely between
            // the Win32 replacement and its SQLite acknowledgment.
            c.preserve_original(
                file.id,
                file.sha256,
                c.checked_original(file.id, file.sha256)?,
            )?;
            db.connection().execute(
                "UPDATE write_intents SET phase='backed' WHERE intent_id=?",
                [h.0.to_string()],
            )?;
            let part = root.join(format!(".wenlan-{}.part", h.0));
            let displaced = root.join(format!(".wenlan-{}.displaced", h.0));
            paths::replace_existing(&part, &path, &displaced)?;
        }
        let mut marker = File::create(root.join("ready.tmp"))?;
        marker.write_all(h.0.to_string().as_bytes())?;
        marker.sync_all()?;
        drop(marker);
        fs::rename(root.join("ready.tmp"), root.join("ready"))?;
        loop {
            std::thread::park();
        }
    }
    struct KillOnDrop(Child);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    for phase in ["prepared", "replaced"] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let profile = root.join("profile");
        fs::create_dir(&profile)?;
        let target = root.join("bound.txt");
        fs::write(&target, b"previous")?;
        let mut child=KillOnDrop(Command::new(std::env::current_exe()?)
            .args(["--exact","files::tests::killed_process_recovers_durable_prepare_and_published_replacement","--nocapture"])
            .env(CHILD_DIR,root).env(PHASE,phase).stdin(Stdio::null()).stdout(Stdio::null()).spawn()?);
        let started = Instant::now();
        while !root.join("ready").try_exists()? {
            ensure!(
                child.0.try_wait()?.is_none(),
                "child exited before durable {phase} barrier"
            );
            ensure!(
                started.elapsed() < Duration::from_secs(90),
                "timed out waiting for durable {phase} barrier"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        child.0.kill()?;
        child.0.wait()?;
        let handle = Intent(Uuid::parse_str(&fs::read_to_string(root.join("ready"))?)?);
        let db = Database::open(profile.join("workspace.sqlite"))?;
        let center = FileCenter::open(&profile, db.connection())?;
        let expected = if phase == "prepared" {
            IntentState::Retryable
        } else {
            IntentState::Published
        };
        assert_eq!(center.recover()?, vec![(handle, expected)]);
        if phase == "prepared" {
            assert_eq!(fs::read(&target)?, b"previous");
        }
        let id = center.publish(handle)?;
        assert_eq!(fs::read(&target)?, b"published");
        assert_eq!(bytes(center.backup_reader(id)?)?, b"previous");
        assert!(center.pending()?.is_empty());
    }
    Ok(())
}
