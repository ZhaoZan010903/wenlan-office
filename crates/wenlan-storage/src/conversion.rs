//! Run LibreOffice against private copies. The caller publishes the verified
//! result through the file centre, which owns conflict detection and backups.
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{Reader, events::Event};
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};
use tempfile::NamedTempFile;
use wenlan_model::files::FileFormat;
use zip::ZipArchive;
mod legacy;
mod process;
#[cfg(test)]
mod tests;

pub use legacy::{
    DetectedLegacy, FallbackDocument, extract_fallback_document, parse_rtf_paragraphs,
    sniff_legacy_file,
};

const PROFILE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry"><item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop><prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop></item></oor:items>"#;

pub struct Converter {
    executable: PathBuf,
    timeout: Duration,
}

impl Converter {
    pub fn new(executable: impl AsRef<Path>) -> Result<Self> {
        let p = executable.as_ref();
        ensure!(
            p.is_absolute() && p.is_file(),
            "LibreOffice requires an absolute executable path"
        );
        Ok(Self {
            executable: dunce::canonicalize(p)?,
            timeout: Duration::from_secs(120),
        })
    }
    pub fn discover() -> Result<Self> {
        if let Some(value) = env::var_os("WENLAN_LIBREOFFICE") {
            return Self::new(value);
        }
        let exe = env::current_exe()?;
        let mut paths = Vec::new();
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("LibreOffice/program/soffice.com"));
            paths.push(dir.join("LibreOffice/program/soffice.exe"));
        }
        for var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(p) = env::var_os(var) {
                let base = PathBuf::from(p);
                paths.push(base.join("LibreOffice/program/soffice.com"));
                paths.push(base.join("LibreOffice/program/soffice.exe"));
                if let Ok(entries) = fs::read_dir(&base) {
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        if name
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .starts_with("libreoffice")
                        {
                            let p = entry.path().join("program");
                            paths.push(p.join("soffice.com"));
                            paths.push(p.join("soffice.exe"));
                        }
                    }
                }
            }
        }
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs/LibreOffice/program");
            paths.push(base.join("soffice.com"));
            paths.push(base.join("soffice.exe"));
        }
        if let Some(home) = env::var_os("USERPROFILE") {
            let base =
                PathBuf::from(home).join("scoop/apps/libreoffice/current/LibreOffice/program");
            paths.push(base.join("soffice.com"));
            paths.push(base.join("soffice.exe"));
        }
        if let Some(path_var) = env::var_os("PATH") {
            for dir in env::split_paths(&path_var) {
                for bin in ["soffice.com", "soffice.exe", "soffice"] {
                    paths.push(dir.join(bin));
                }
            }
        }
        paths.extend(
            [
                "/usr/bin/soffice",
                "/Applications/LibreOffice.app/Contents/MacOS/soffice",
            ]
            .map(PathBuf::from),
        );
        Self::new(
            paths
                .into_iter()
                .find(|p| p.is_file())
                .context("local LibreOffice executable not found")?,
        )
    }
    pub fn convert(
        &self,
        source: &Path,
        from: FileFormat,
        to: FileFormat,
    ) -> Result<NamedTempFile> {
        self.convert_cancellable(source, from, to, &AtomicBool::new(false))
    }
    pub fn convert_cancellable(
        &self,
        source: &Path,
        from: FileFormat,
        to: FileFormat,
        cancel: &AtomicBool,
    ) -> Result<NamedTempFile> {
        self.convert_reader(File::open(source)?, from, to, cancel)
    }
    /// Accept a verified, already-open file handle. No second path lookup
    /// occurs between the caller's identity check and copying the input.
    pub fn convert_reader(
        &self,
        mut source: impl Read,
        from: FileFormat,
        to: FileFormat,
        cancel: &AtomicBool,
    ) -> Result<NamedTempFile> {
        ensure!(
            from.conversion_target() == Some(to) || to.conversion_target() == Some(from),
            "unsupported conversion pair"
        );
        let mut builder = tempfile::Builder::new();
        builder.prefix("wenlan-convert-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let work = builder.tempdir()?;
        let root = dunce::canonicalize(work.path())?;
        let profile = root.join("profile");
        fs::create_dir_all(profile.join("user"))?;
        fs::write(profile.join("user/registrymodifications.xcu"), PROFILE)?;
        let mut input = root.join(format!("document.{}", from.extension()));
        io::copy(&mut source, &mut File::create_new(&input)?)?;
        // Real-world `.doc` / `.xls` / `.ppt` files are often RTF, HTML, Office 2003 XML,
        // or renamed modern OOXML. Detect the true container before invoking LibreOffice.
        let effective_ext = match from {
            FileFormat::Doc | FileFormat::Xls | FileFormat::Ppt => {
                match sniff_legacy_file(&input)? {
                    DetectedLegacy::EncryptedContainer => {
                        bail!("file is password-protected and cannot be converted automatically");
                    }
                    DetectedLegacy::ModernOoxml(actual) if actual == to => {
                        validate_format(&input, actual).context("invalid renamed OOXML file")?;
                        let mut copy = NamedTempFile::new()?;
                        io::copy(&mut File::open(&input)?, copy.as_file_mut())?;
                        copy.as_file_mut().flush()?;
                        copy.as_file_mut().rewind()?;
                        return Ok(copy);
                    }
                    DetectedLegacy::Rtf if from == FileFormat::Doc => Some("rtf"),
                    DetectedLegacy::WordXml if from == FileFormat::Doc => Some("xml"),
                    DetectedLegacy::ExcelXml if from == FileFormat::Xls => Some("xml"),
                    DetectedLegacy::HtmlDocument
                        if matches!(from, FileFormat::Doc | FileFormat::Xls) =>
                    {
                        Some("html")
                    }
                    _ => {
                        validate_format(&input, from)?;
                        None
                    }
                }
            }
            _ => {
                validate_format(&input, from)?;
                None
            }
        };
        if let Some(ext) = effective_ext {
            let renamed = root.join(format!("document.{ext}"));
            fs::rename(&input, &renamed)?;
            input = renamed;
        }
        if to == FileFormat::Xls {
            check_xls_bounds(&input)?;
        }
        let profile_url = url::Url::from_directory_path(profile)
            .map_err(|_| anyhow::anyhow!("invalid profile path"))?;
        let args: Vec<OsString> = vec![
            format!("-env:UserInstallation={profile_url}").into(),
            "--headless".into(),
            "--nologo".into(),
            "--nodefault".into(),
            "--norestore".into(),
            "--convert-to".into(),
            format!("{}:{}", to.extension(), filter(to)?).into(),
            "--outdir".into(),
            root.as_os_str().to_owned(),
            input.into_os_string(),
        ];
        process::run(&self.executable, &args, &root, self.timeout, cancel)?;
        let output = root.join(format!("document.{}", to.extension()));
        ensure!(
            fs::symlink_metadata(&output)
                .context("conversion produced no output")?
                .is_file(),
            "unexpected conversion output"
        );
        validate_format(&output, to).context("invalid conversion result")?;
        let mut copy = NamedTempFile::new()?;
        io::copy(&mut File::open(output)?, copy.as_file_mut())?;
        copy.as_file_mut().flush()?;
        copy.as_file_mut().rewind()?;
        Ok(copy)
    }
}
fn filter(f: FileFormat) -> Result<&'static str> {
    use FileFormat::*;
    Ok(match f {
        Doc => "MS Word 97",
        Docx => "Office Open XML Text",
        Rtf => "Rich Text Format",
        Odt => "writer8",
        Xls => "MS Excel 97",
        Xlsx => "Calc MS Excel 2007 XML",
        Ods => "calc8",
        Ppt => "MS PowerPoint 97",
        Pptx => "Impress MS PowerPoint 2007 XML",
        Odp => "impress8",
        _ => bail!("unsupported LibreOffice filter"),
    })
}

pub fn has_vba(path: &Path, format: FileFormat) -> Result<bool> {
    if !matches!(format, FileFormat::Doc | FileFormat::Xls | FileFormat::Ppt) {
        return Ok(false);
    }
    if matches!(
        sniff_legacy_file(path)?,
        DetectedLegacy::Rtf
            | DetectedLegacy::WordXml
            | DetectedLegacy::ExcelXml
            | DetectedLegacy::HtmlDocument
            | DetectedLegacy::ModernOoxml(_)
            | DetectedLegacy::OpenDocument(_)
    ) {
        return Ok(false);
    }
    let mut file = cfb::open(path)?;
    if file.walk().any(|e| {
        ["VBA", "Macros", "_VBA_PROJECT"]
            .iter()
            .any(|v| e.name().eq_ignore_ascii_case(v))
    }) {
        return Ok(true);
    }
    if format != FileFormat::Ppt {
        return Ok(false);
    }
    let mut stream = BufReader::new(file.open_stream("PowerPoint Document")?);
    let end = stream.seek(io::SeekFrom::End(0))?;
    stream.rewind()?;
    ppt_macros(&mut stream, end, 0)
}

// MS-PPT 2.4.10–11. A binary presentation can keep the project inside the
// PowerPoint Document stream with no top-level VBA directory.
fn ppt_macros(stream: &mut (impl Read + Seek), end: u64, level: usize) -> Result<bool> {
    const PATH: [u16; 3] = [0x03e8, 0x07d0, 0x03ff]; // Document, DocInfoList, VBAInfo
    while stream.stream_position()? < end {
        let mut header = [0u8; 8];
        stream.read_exact(&mut header)?;
        let ty = u16::from_le_bytes([header[2], header[3]]);
        let len = u32::from_le_bytes(header[4..].try_into()?) as u64;
        let next = stream
            .stream_position()?
            .checked_add(len)
            .context("PPT length overflow")?;
        ensure!(next <= end, "PPT record exceeds its container");
        if PATH.get(level) == Some(&ty) {
            ensure!(header[0] & 15 == 15, "invalid PPT container version");
            if ppt_macros(stream, next, level + 1)? {
                return Ok(true);
            }
        } else if level == PATH.len() && ty == 0x0400 {
            ensure!(
                len == 12 && header[0] & 15 == 2,
                "invalid PPT VBA information"
            );
            let mut atom = [0u8; 12];
            stream.read_exact(&mut atom)?;
            if atom[4..8] != [0; 4] {
                return Ok(true);
            }
        }
        stream.seek(io::SeekFrom::Start(next))?;
    }
    Ok(false)
}
fn validate_format(path: &Path, format: FileFormat) -> Result<()> {
    use FileFormat::*;
    match format {
        Rtf => {
            let mut f = File::open(path)?;
            let mut buf = [0; 5];
            f.read_exact(&mut buf)?;
            ensure!(&buf == br"{\rtf", "invalid RTF signature");
            // The final non-whitespace byte closes the root group.
            let mut reader = BufReader::new(f);
            let mut last = None;
            loop {
                let chunk = reader.fill_buf()?;
                if chunk.is_empty() {
                    break;
                }
                if let Some(&b) = chunk
                    .iter()
                    .rev()
                    .find(|b| !b.is_ascii_whitespace() && **b != 0)
                {
                    last = Some(b);
                }
                let size = chunk.len();
                reader.consume(size);
            }
            ensure!(last == Some(b'}'), "incomplete RTF");
        }
        Doc | Xls | Ppt => {
            let cfb = cfb::open(path)?;
            let names: &[&str] = match format {
                Doc => &["WordDocument"],
                Xls => &["Workbook", "Book"],
                _ => &["PowerPoint Document"],
            };
            ensure!(
                names.iter().any(|n| cfb.is_stream(n)),
                "wrong compound document type"
            );
        }
        Docx | Xlsx | Pptx | Odt | Ods | Odp => {
            let mut arch = ZipArchive::new(File::open(path)?)?;
            let (main, root_name) = match format {
                Docx => ("word/document.xml", "document"),
                Xlsx => ("xl/workbook.xml", "workbook"),
                Pptx => ("ppt/presentation.xml", "presentation"),
                _ => ("content.xml", "document-content"),
            };
            if matches!(format, Odt | Ods | Odp) {
                let mut mime = String::new();
                arch.by_name("mimetype")?
                    .take(128)
                    .read_to_string(&mut mime)?;
                let tail = match format {
                    Odt => "text",
                    Ods => "spreadsheet",
                    _ => "presentation",
                };
                ensure!(
                    mime == format!("application/vnd.oasis.opendocument.{tail}"),
                    "unexpected ODF mimetype"
                );
            } else {
                let allowed_types: &[&str] = match format {
                    Docx => &[
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
                        "application/vnd.ms-word.document.macroenabled.main+xml",
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml",
                    ],
                    Xlsx => &[
                        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                        "application/vnd.ms-excel.sheet.macroenabled.main+xml",
                    ],
                    _ => &[
                        "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
                        "application/vnd.ms-powerpoint.presentation.macroenabled.main+xml",
                    ],
                };
                let mut found_part: Option<String> = None;
                walk_xml(
                    BufReader::new(arch.by_name("[Content_Types].xml")?),
                    "Types",
                    |e| {
                        if e.local_name().as_ref() == "Override" {
                            let mut part_name: Option<String> = None;
                            let mut ty_match = false;
                            for a in e.attributes() {
                                let a = a?;
                                match a.key.as_ref() {
                                    "PartName" => {
                                        part_name = Some(
                                            a.value.as_ref().trim_start_matches('/').to_owned(),
                                        );
                                    }
                                    "ContentType" => {
                                        let v = a.value.as_ref();
                                        ty_match =
                                            allowed_types.iter().any(|t| v.eq_ignore_ascii_case(t));
                                    }
                                    _ => {}
                                }
                            }
                            if ty_match {
                                if let Some(p) = part_name {
                                    if p.eq_ignore_ascii_case(main) || found_part.is_none() {
                                        found_part = Some(p);
                                    }
                                }
                            }
                        }
                        Ok(())
                    },
                )?;
                let resolved_main = found_part
                    .filter(|p| {
                        p.eq_ignore_ascii_case(main)
                            || matches!(
                                format,
                                Docx if p.to_ascii_lowercase().starts_with("word/")
                            )
                            || matches!(
                                format,
                                Xlsx if p.to_ascii_lowercase().starts_with("xl/")
                            )
                            || matches!(
                                format,
                                Pptx if p.to_ascii_lowercase().starts_with("ppt/")
                            )
                    })
                    .context("wrong OOXML main part or content type")?;
                let actual_entry = (0..arch.len())
                    .find_map(|i| {
                        let name = arch.by_index(i).ok()?.name().to_owned();
                        name.eq_ignore_ascii_case(&resolved_main).then_some(name)
                    })
                    .context("missing OOXML main part")?;
                walk_xml(
                    BufReader::new(arch.by_name(&actual_entry)?),
                    root_name,
                    |_| Ok(()),
                )?;
                return Ok(());
            }
            walk_xml(BufReader::new(arch.by_name(main)?), root_name, |_| Ok(()))?;
        }
        _ => bail!("unsupported format for conversion"),
    }
    Ok(())
}
fn walk_xml(
    reader: impl BufRead,
    root: &str,
    mut visit: impl FnMut(&quick_xml::events::BytesStart<'_>) -> Result<()>,
) -> Result<()> {
    let mut parser = Reader::from_reader(reader);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut seen = false;
    loop {
        let ev = parser.read_event_into(&mut buf)?;
        match &ev {
            Event::Start(e) | Event::Empty(e) => {
                if depth == 0 {
                    ensure!(
                        !seen && e.local_name().as_ref() == root,
                        "unexpected XML root"
                    );
                    seen = true;
                }
                visit(e)?;
                if matches!(ev, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).context("unbalanced XML")?,
            Event::DocType(_) => bail!("document type declarations are unsupported"),
            Event::Text(t) if depth == 0 => ensure!(
                t.as_ref().bytes().all(|b| b.is_ascii_whitespace()),
                "text outside XML root"
            ),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    ensure!(seen && depth == 0, "incomplete XML");
    Ok(())
}

fn check_xls_bounds(path: &Path) -> Result<()> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        if !entry.name().starts_with("xl/worksheets/")
            || !entry.name().ends_with(".xml")
            || entry.name().contains("/_rels/")
        {
            continue;
        }
        walk_xml(BufReader::new(entry), "worksheet", |e| {
            let name = e.local_name();
            for attr in e.attributes() {
                let attr = attr?;
                match (name.as_ref(), attr.key.as_ref()) {
                    ("row", "r") => ensure!(
                        (1..=65536).contains(&attr.value.parse::<u32>()?),
                        "XLS row exceeds 65536"
                    ),
                    ("col", "max") => ensure!(
                        (1..=256).contains(&attr.value.parse::<u32>()?),
                        "XLS column exceeds 256"
                    ),
                    ("c", "r") | (_, "ref") | (_, "sqref") => {
                        for range in attr.value.split_ascii_whitespace() {
                            for cell in range.split(':') {
                                let addr: wenlan_model::sheet::Address =
                                    cell.replace('$', "").parse()?;
                                ensure!(
                                    addr.row() < 65536 && addr.column() < 256,
                                    "XLS range exceeds IV65536"
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}
