use super::*;
use std::{process::Command, sync::atomic::Ordering, thread, time::Instant};
use zip::{ZipWriter, write::SimpleFileOptions};

fn package(file: &Path, parts: &[(&str, &str)]) -> Result<()> {
    let mut zip = ZipWriter::new(File::create(file)?);
    for &(name, content) in parts {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(content.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

#[test]
fn checks_actual_container_type_macros_and_binary_sheet_limits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("sample");
    {
        let mut doc = cfb::create(&file)?;
        doc.create_stream("WordDocument")?
            .write_all(b"word stream")?;
        doc.create_storage("Macros")?;
        doc.create_storage("Macros/VBA")?;
    }
    validate_format(&file, FileFormat::Doc)?;
    assert!(validate_format(&file, FileFormat::Xls).is_err());
    assert!(has_vba(&file, FileFormat::Doc)?);
    for flag in [0u8, 1] {
        let mut record = vec![
            2, 0, 0, 4, 12, 0, 0, 0, 1, 0, 0, 0, flag, 0, 0, 0, 2, 0, 0, 0,
        ];
        for ty in [0x03ffu16, 0x07d0, 0x03e8] {
            let mut container = vec![15, 0];
            container.extend(ty.to_le_bytes());
            container.extend((record.len() as u32).to_le_bytes());
            container.extend(record);
            record = container;
        }
        let mut ppt = cfb::create(&file)?;
        ppt.create_stream("PowerPoint Document")?
            .write_all(&record)?;
        drop(ppt);
        assert_eq!(has_vba(&file, FileFormat::Ppt)?, flag == 1);
    }
    for (address, ok) in [("IV65536", true), ("IW65536", false), ("IV65537", false)] {
        package(
            &file,
            &[(
                "xl/worksheets/sheet3.xml",
                &format!(
                    "<worksheet><sheetData><row><c r=\"{address}\"/></row></sheetData></worksheet>"
                ),
            )],
        )?;
        assert_eq!(check_xls_bounds(&file).is_ok(), ok);
    }
    fs::write(&file, br"{\rtf incomplete")?;
    assert!(validate_format(&file, FileFormat::Rtf).is_err());
    Ok(())
}

#[test]
fn injectable_native_engine_rejects_bad_output_and_reaps_descendants() -> Result<()> {
    let temp = tempfile::Builder::new()
        .prefix("文澜 converter ")
        .tempdir()?;
    let exe = temp
        .path()
        .join(format!("native fixture{}", env::consts::EXE_SUFFIX));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/converter.rs");
    let status = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg(source)
        .arg("-o")
        .arg(&exe)
        .status()?;
    assert!(status.success());
    package(
        &temp.path().join("expected.docx"),
        &[
            (
                "[Content_Types].xml",
                r#"<Types><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
            ),
            ("word/document.xml", "<w:document xmlns:w='urn:test'/>"),
        ],
    )?;
    let conv = Converter::new(&exe)?;
    let input = temp.path().join("example.rtf");
    for (mode, ok) in [
        ("good", true),
        ("corrupt", false),
        ("missing", false),
        ("fail", false),
    ] {
        let original = format!("{{\\rtf1 {mode}}}");
        fs::write(&input, &original)?;
        let result = conv.convert(&input, FileFormat::Rtf, FileFormat::Docx);
        assert_eq!(result.is_ok(), ok, "{result:?}");
        assert_eq!(fs::read_to_string(&input)?, original);
    }
    for cancel_early in [true, false] {
        let marker = temp.path().join(format!("survived-{cancel_early}"));
        let ready = temp.path().join(format!("started-{cancel_early}"));
        let args = vec![
            "--parent".into(),
            marker.as_os_str().to_owned(),
            ready.as_os_str().to_owned(),
        ];
        let cancel = AtomicBool::new(false);
        thread::scope(|scope| -> Result<()> {
            let observer = scope.spawn(|| {
                let start = Instant::now();
                while !ready.exists() && start.elapsed() < Duration::from_secs(5) {
                    thread::sleep(Duration::from_millis(10));
                }
                assert!(ready.exists(), "child was never started");
                if cancel_early {
                    cancel.store(true, Ordering::Release);
                }
            });
            let result = process::run(
                &exe,
                &args,
                temp.path(),
                Duration::from_millis(if cancel_early { 5000 } else { 1100 }),
                &cancel,
            );
            observer.join().unwrap();
            assert!(result.unwrap_err().to_string().contains(if cancel_early {
                "cancelled"
            } else {
                "timed out"
            }));
            Ok(())
        })?;
        thread::sleep(Duration::from_millis(1700));
        assert!(!marker.exists(), "a descendant survived the job");
    }
    Ok(())
}

#[test]
#[ignore = "requires an installed LibreOffice and original Office interoperability samples"]
fn installed_libreoffice_roundtrips_all_seven_legacy_formats() -> Result<()> {
    let conv = Converter::new(
        env::var_os("WENLAN_TEST_LIBREOFFICE").context("set WENLAN_TEST_LIBREOFFICE")?,
    )?;
    let samples = PathBuf::from(
        env::var_os("WENLAN_TEST_OFFICE_SAMPLES").context("set WENLAN_TEST_OFFICE_SAMPLES")?,
    );
    use FileFormat::*;
    let temp = tempfile::tempdir()?;
    // The original spreadsheet sample intentionally occupies XFD1048576.
    // For XLS's successful path, import a bounded, standards-conforming ODS.
    let small = temp.path().join("bounded.ods");
    package(
        &small,
        &[
            ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
            (
                "META-INF/manifest.xml",
                r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#,
            ),
            (
                "content.xml",
                r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet><table:table table:name="Sheet1"><table:table-row><table:table-cell office:value-type="string"><text:p>文澜</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#,
            ),
        ],
    )?;
    let book = conv.convert(&small, Ods, Xlsx)?;
    let word = samples.join("01-文字排版与原生公式.docx");
    let ppt = samples.join("06-字符混排与母版.pptx");
    thread::scope(|scope| -> Result<()> {
        let mut jobs = Vec::new();
        let conv = &conv;
        for (source, modern, legacy_formats) in [
            (word.as_path(), Docx, &[Doc, Rtf, Odt][..]),
            (book.path(), Xlsx, &[Xls, Ods][..]),
            (ppt.as_path(), Pptx, &[Ppt, Odp][..]),
        ] {
            jobs.push(scope.spawn(move || -> Result<()> {
                for &legacy in legacy_formats {
                    let old = conv
                        .convert(source, modern, legacy)
                        .with_context(|| format!("export {legacy:?}"))?;
                    assert!(!has_vba(old.path(), legacy)?);
                    let new = conv
                        .convert(old.path(), legacy, modern)
                        .with_context(|| format!("import {legacy:?}"))?;
                    validate_format(new.path(), modern)?;
                    eprintln!("{modern:?} -> {legacy:?} -> {modern:?} verified");
                }
                Ok(())
            }));
        }
        for job in jobs {
            job.join().expect("format verification thread")?;
        }
        Ok(())
    })?;
    assert!(
        conv.convert(&samples.join("05-远端单元格与分页.xlsx"), Xlsx, Xls)
            .is_err()
    );
    Ok(())
}
