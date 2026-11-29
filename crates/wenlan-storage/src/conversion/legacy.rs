//! Real-world legacy format magic sniffing and pure-Rust fallback extraction.
//!
//! Many `.doc` / `.xls` files produced by OA, ERP, government portals, and older
//! office suites are actually RTF, HTML/MHTML, Word/Excel 2003 XML, or renamed
//! OOXML packages. Sniffing the real container avoids false rejections and lets
//! WenLan Office open or extract text even when LibreOffice is not installed.
use anyhow::{Context, Result, bail};
use quick_xml::{Reader, events::Event};
use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};
use wenlan_model::files::FileFormat;
use zip::ZipArchive;

const OLE2_MAGIC: &[u8; 8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";
const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";
const MAX_FALLBACK_BYTES: u64 = 16 * 1024 * 1024;
const MAX_EXTRACT_CHARS: usize = 2_000_000;

/// Actual container detected by inspecting file magic bytes and internal structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectedLegacy {
    /// Standard OLE2 Compound File Binary (`.doc`, `.xls`, `.ppt`).
    CompoundBinary(FileFormat),
    /// Password-protected OLE2 container (`EncryptedPackage` or encrypted header).
    EncryptedContainer,
    /// Rich Text Format (`{\rtf...`), often saved with a `.doc` extension.
    Rtf,
    /// Modern OOXML package (`.docx`, `.xlsx`, `.pptx`), sometimes renamed `.doc`/`.xls`/`.ppt`.
    ModernOoxml(FileFormat),
    /// OpenDocument package (`.odt`, `.ods`, `.odp`).
    OpenDocument(FileFormat),
    /// Word 2003 XML (`WordprocessingML 2003`), often saved with a `.doc` extension.
    WordXml,
    /// Excel 2003 SpreadsheetML, often saved with a `.xls` extension.
    ExcelXml,
    /// HTML or MHTML web archive exported with `.doc` or `.xls` extension.
    HtmlDocument,
    /// Unrecognized binary or malformed payload.
    Unknown,
}

/// Extracted plain-structure fallback document when LibreOffice is unavailable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FallbackDocument {
    pub detected: DetectedLegacy,
    /// When the file is actually a renamed modern OOXML file, callers can open it natively.
    pub native_ooxml: Option<FileFormat>,
    /// Extracted paragraphs in reading order.
    pub paragraphs: Vec<String>,
    /// Extracted tables (`rows -> cells`), populated for ODF/HTML/SpreadsheetML.
    pub tables: Vec<Vec<Vec<String>>>,
    /// True if extraction dropped layout/styling compared to full conversion.
    pub is_lossy_fallback: bool,
    /// Human-readable status note for UI banner display.
    pub notice: String,
}

/// Sniff a file's true format from its header bytes and container directory.
pub fn sniff_legacy_file(path: &Path) -> Result<DetectedLegacy> {
    let mut f = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut head = vec![0u8; 4096];
    let n = f.read(&mut head)?;
    head.truncate(n);
    if head.is_empty() {
        return Ok(DetectedLegacy::Unknown);
    }

    if head.starts_with(OLE2_MAGIC) {
        return sniff_ole2(path);
    }
    if head.starts_with(ZIP_MAGIC) {
        return sniff_zip(path);
    }

    let trimmed = strip_bom_and_ws(&head);
    if trimmed.starts_with(br"{\rtf") {
        return Ok(DetectedLegacy::Rtf);
    }

    let lower = String::from_utf8_lossy(trimmed).to_ascii_lowercase();
    if lower.starts_with("<?xml")
        || lower.starts_with("<w:worddocument")
        || lower.starts_with("<workbook")
    {
        if lower.contains("word.document") || lower.contains("worddocument") {
            return Ok(DetectedLegacy::WordXml);
        }
        if lower.contains("excel.sheet")
            || lower.contains("schemas-microsoft-com:office:spreadsheet")
            || lower.contains("<workbook")
        {
            return Ok(DetectedLegacy::ExcelXml);
        }
    }
    if lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.contains("<html")
        || (lower.contains("mime-version:") && lower.contains("content-type:"))
    {
        return Ok(DetectedLegacy::HtmlDocument);
    }

    Ok(DetectedLegacy::Unknown)
}

fn strip_bom_and_ws(mut bytes: &[u8]) -> &[u8] {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        bytes = rest;
    }
    while let Some((&b, rest)) = bytes.split_first() {
        if b.is_ascii_whitespace() || b == 0 {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn sniff_ole2(path: &Path) -> Result<DetectedLegacy> {
    let Ok(cfb) = cfb::open(path) else {
        return Ok(DetectedLegacy::Unknown);
    };
    if cfb.is_stream("EncryptedPackage") && cfb.is_stream("EncryptionInfo") {
        return Ok(DetectedLegacy::EncryptedContainer);
    }
    if cfb.is_stream("WordDocument") {
        return Ok(DetectedLegacy::CompoundBinary(FileFormat::Doc));
    }
    if cfb.is_stream("Workbook") || cfb.is_stream("Book") {
        return Ok(DetectedLegacy::CompoundBinary(FileFormat::Xls));
    }
    if cfb.is_stream("PowerPoint Document") {
        return Ok(DetectedLegacy::CompoundBinary(FileFormat::Ppt));
    }
    Ok(DetectedLegacy::Unknown)
}

fn sniff_zip(path: &Path) -> Result<DetectedLegacy> {
    let Ok(mut arch) = ZipArchive::new(File::open(path)?) else {
        return Ok(DetectedLegacy::Unknown);
    };
    if let Ok(mut entry) = arch.by_name("mimetype") {
        let mut mime = String::new();
        let _ = entry.by_ref().take(128).read_to_string(&mut mime);
        let mime = mime.trim();
        if mime == "application/vnd.oasis.opendocument.text" {
            return Ok(DetectedLegacy::OpenDocument(FileFormat::Odt));
        }
        if mime == "application/vnd.oasis.opendocument.spreadsheet" {
            return Ok(DetectedLegacy::OpenDocument(FileFormat::Ods));
        }
        if mime == "application/vnd.oasis.opendocument.presentation" {
            return Ok(DetectedLegacy::OpenDocument(FileFormat::Odp));
        }
    }
    let mut has_word = false;
    let mut has_xl = false;
    let mut has_ppt = false;
    for i in 0..arch.len() {
        if let Ok(entry) = arch.by_index(i) {
            let name = entry.name().to_ascii_lowercase();
            if name == "word/document.xml" {
                has_word = true;
            } else if name == "xl/workbook.xml" {
                has_xl = true;
            } else if name == "ppt/presentation.xml" {
                has_ppt = true;
            }
        }
    }
    if has_word {
        return Ok(DetectedLegacy::ModernOoxml(FileFormat::Docx));
    }
    if has_xl {
        return Ok(DetectedLegacy::ModernOoxml(FileFormat::Xlsx));
    }
    if has_ppt {
        return Ok(DetectedLegacy::ModernOoxml(FileFormat::Pptx));
    }
    Ok(DetectedLegacy::Unknown)
}

/// Pure-Rust fallback extractor for `.rtf`, `.odt/.ods/.odp`, disguised `.doc`/`.xls`
/// (RTF/HTML/WordXML/SpreadsheetML/renamed OOXML), and best-effort binary `.doc` text salvage.
pub fn extract_fallback_document(path: &Path, hinted: FileFormat) -> Result<FallbackDocument> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_FALLBACK_BYTES {
        bail!("fallback reader size limit exceeded (16 MiB)");
    }
    let detected = sniff_legacy_file(path)?;
    match detected {
        DetectedLegacy::EncryptedContainer => {
            bail!("文件已加密受密码保护，无法自动读取或转换")
        }
        DetectedLegacy::ModernOoxml(modern) => Ok(FallbackDocument {
            detected,
            native_ooxml: Some(modern),
            paragraphs: vec![],
            tables: vec![],
            is_lossy_fallback: false,
            notice: format!(
                "检测到该文件实际为现代 {} 格式（仅扩展名为 .{}），已自动切换原生高保真解析。",
                modern.extension().to_uppercase(),
                hinted.extension()
            ),
        }),
        DetectedLegacy::Rtf => {
            let bytes = std::fs::read(path)?;
            let paragraphs = parse_rtf_paragraphs(&bytes);
            Ok(FallbackDocument {
                detected,
                native_ooxml: None,
                paragraphs,
                tables: vec![],
                is_lossy_fallback: true,
                notice:
                    "当前使用文澜内置 RTF 解析器读取正文（安装 LibreOffice 可获得完整版式还原）。"
                        .into(),
            })
        }
        DetectedLegacy::OpenDocument(odf) => {
            let (paragraphs, tables) = parse_odf_content(path)?;
            Ok(FallbackDocument {
                detected,
                native_ooxml: None,
                paragraphs,
                tables,
                is_lossy_fallback: true,
                notice: format!(
                    "当前使用文澜内置 ODF（.{}）解析器读取正文与表格（安装 LibreOffice 可获得完整版式还原）。",
                    odf.extension()
                ),
            })
        }
        DetectedLegacy::WordXml => {
            let (paragraphs, tables) = parse_word_2003_xml(path)?;
            Ok(FallbackDocument {
                detected,
                native_ooxml: None,
                paragraphs,
                tables,
                is_lossy_fallback: true,
                notice: "检测到该 .doc 实际为 Word 2003 XML，已使用内置解析器提取正文与表格。"
                    .into(),
            })
        }
        DetectedLegacy::ExcelXml => {
            let tables = parse_excel_2003_xml(path)?;
            Ok(FallbackDocument {
                detected,
                native_ooxml: None,
                paragraphs: vec![],
                tables,
                is_lossy_fallback: true,
                notice: "检测到该 .xls 实际为 Excel 2003 XML，已使用内置解析器提取表格数据。"
                    .into(),
            })
        }
        DetectedLegacy::HtmlDocument => {
            let bytes = std::fs::read(path)?;
            let paragraphs = parse_html_paragraphs(&bytes);
            Ok(FallbackDocument {
                detected,
                native_ooxml: None,
                paragraphs,
                tables: vec![],
                is_lossy_fallback: true,
                notice: format!(
                    "检测到该 .{} 实际为网页导出文档（HTML/MHTML），已使用内置解析器提取正文。",
                    hinted.extension()
                ),
            })
        }
        DetectedLegacy::CompoundBinary(FileFormat::Doc) => {
            let paragraphs = salvage_binary_doc_text(path)?;
            Ok(FallbackDocument {
                detected,
                native_ooxml: None,
                paragraphs,
                tables: vec![],
                is_lossy_fallback: true,
                notice: "本机未安装 LibreOffice，当前为旧版二进制 .doc 的纯文本兜底提取视图；安装 LibreOffice 后可完整还原排版与表格。"
                    .into(),
            })
        }
        DetectedLegacy::CompoundBinary(other) => {
            bail!(
                "本机未安装 LibreOffice，暂无法直接渲染旧版二进制 .{}，请安装 LibreOffice 或先另存为 .{}。",
                other.extension(),
                other
                    .conversion_target()
                    .map(FileFormat::extension)
                    .unwrap_or("xlsx")
            )
        }
        DetectedLegacy::Unknown => {
            bail!("无法识别该文件的真实格式（可能已损坏或并非有效的文档容器）")
        }
    }
}

/// Parse RTF text paragraphs cleanly, honoring `\par`, `\line`, `\tab`, `\uN` Unicode
/// escapes, `\ucN` fallback skip counts, `\'hh` CP1252 escapes, and skipping metadata groups.
pub fn parse_rtf_paragraphs(bytes: &[u8]) -> Vec<String> {
    #[derive(Clone, Copy)]
    struct GroupState {
        uc: usize,
        skip: bool,
    }
    let mut stack = vec![GroupState { uc: 1, skip: false }];
    let mut out = String::new();
    let mut i = 0usize;
    let len = bytes.len();

    while i < len && out.len() < MAX_EXTRACT_CHARS {
        let b = bytes[i];
        match b {
            b'{' => {
                let top = *stack.last().unwrap_or(&GroupState { uc: 1, skip: false });
                stack.push(top);
                i += 1;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= len {
                    break;
                }
                let next = bytes[i];
                if next == b'*' {
                    if let Some(top) = stack.last_mut() {
                        top.skip = true;
                    }
                    i += 1;
                    continue;
                }
                if matches!(next, b'\\' | b'{' | b'}') {
                    if !stack.last().is_some_and(|s| s.skip) {
                        out.push(next as char);
                    }
                    i += 1;
                    continue;
                }
                if next == b'~' {
                    if !stack.last().is_some_and(|s| s.skip) {
                        out.push('\u{00A0}');
                    }
                    i += 1;
                    continue;
                }
                if next == b'\r' || next == b'\n' {
                    if !stack.last().is_some_and(|s| s.skip) {
                        out.push('\n');
                    }
                    i += 1;
                    continue;
                }
                if next == b'\'' {
                    if i + 2 < len {
                        if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                            if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                                if !stack.last().is_some_and(|s| s.skip) {
                                    out.push(cp1252_char(val));
                                }
                            }
                        }
                        i += 3;
                    } else {
                        i = len;
                    }
                    continue;
                }
                if !next.is_ascii_alphabetic() {
                    i += 1;
                    continue;
                }
                let word_start = i;
                while i < len && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word = &bytes[word_start..i];
                let num_start = i;
                if i < len && (bytes[i] == b'-' || bytes[i].is_ascii_digit()) {
                    i += 1;
                    while i < len && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let param = if i > num_start {
                    std::str::from_utf8(&bytes[num_start..i])
                        .ok()
                        .and_then(|s| s.parse::<i32>().ok())
                } else {
                    None
                };
                // Control words consume one optional trailing delimiter space.
                if i < len && bytes[i] == b' ' {
                    i += 1;
                }
                if matches!(
                    word,
                    b"fonttbl"
                        | b"colortbl"
                        | b"stylesheet"
                        | b"info"
                        | b"pict"
                        | b"object"
                        | b"header"
                        | b"footer"
                        | b"listtable"
                        | b"listoverridetable"
                        | b"revtbl"
                        | b"rsidtbl"
                        | b"generator"
                        | b"themedata"
                        | b"colorschememapping"
                        | b"latentstyles"
                        | b"datastore"
                ) {
                    if let Some(top) = stack.last_mut() {
                        top.skip = true;
                    }
                    continue;
                }
                if word == b"uc" {
                    if let Some(n) = param {
                        if let Some(top) = stack.last_mut() {
                            top.uc = n.clamp(0, 16) as usize;
                        }
                    }
                    continue;
                }
                if stack.last().is_some_and(|s| s.skip) {
                    continue;
                }
                match word {
                    b"par" | b"line" | b"row" => out.push('\n'),
                    b"tab" | b"cell" => out.push('\t'),
                    b"emdash" => out.push('—'),
                    b"endash" => out.push('–'),
                    b"lquote" => out.push('‘'),
                    b"rquote" => out.push('’'),
                    b"ldblquote" => out.push('“'),
                    b"rdblquote" => out.push('”'),
                    b"bullet" => out.push('•'),
                    b"u" => {
                        if let Some(n) = param {
                            let code = if n < 0 { (n + 65536) as u32 } else { n as u32 };
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                            }
                            let skip_count = stack.last().map_or(1, |s| s.uc);
                            i = skip_rtf_fallback_chars(bytes, i, skip_count);
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                if !stack.last().is_some_and(|s| s.skip) && (b >= 0x20 || b == b'\t') {
                    out.push(cp1252_char(b));
                }
                i += 1;
            }
        }
    }

    out.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn skip_rtf_fallback_chars(bytes: &[u8], mut i: usize, count: usize) -> usize {
    for _ in 0..count {
        if i >= bytes.len() || matches!(bytes[i], b'{' | b'}') {
            break;
        }
        if bytes[i] == b'\\' && i + 3 < bytes.len() && bytes[i + 1] == b'\'' {
            i += 4;
        } else {
            i += 1;
        }
    }
    i
}

fn cp1252_char(b: u8) -> char {
    match b {
        0x80 => '€',
        0x82 => '‚',
        0x83 => 'ƒ',
        0x84 => '„',
        0x85 => '…',
        0x86 => '†',
        0x87 => '‡',
        0x88 => 'ˆ',
        0x89 => '‰',
        0x8A => 'Š',
        0x8B => '‹',
        0x8C => 'Œ',
        0x8E => 'Ž',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x95 => '•',
        0x96 => '–',
        0x97 => '—',
        0x98 => '˜',
        0x99 => '™',
        0x9A => 'š',
        0x9B => '›',
        0x9C => 'œ',
        0x9E => 'ž',
        0x9F => 'Ÿ',
        _ => b as char,
    }
}

fn parse_odf_content(path: &Path) -> Result<(Vec<String>, Vec<Vec<Vec<String>>>)> {
    let mut arch = ZipArchive::new(File::open(path)?)?;
    let entry = arch
        .by_name("content.xml")
        .context("ODF archive missing content.xml")?;
    let mut reader = Reader::from_reader(BufReader::new(entry));
    let mut buf = Vec::new();
    let mut paragraphs = Vec::new();
    let mut tables = Vec::new();
    let mut cur_para = String::new();
    let mut in_para = false;
    let mut in_table = false;
    let mut cur_table: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_cell = String::new();
    let mut in_cell = false;
    let mut repeat_cols = 1usize;

    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => match e.local_name().as_ref() {
                "table" => {
                    in_table = true;
                    cur_table.clear();
                }
                "table-row" if in_table => {
                    cur_row.clear();
                }
                "table-cell" if in_table => {
                    in_cell = true;
                    cur_cell.clear();
                    repeat_cols = 1;
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == "number-columns-repeated" {
                            if let Ok(v) = a.value.as_ref().parse::<usize>() {
                                repeat_cols = v.clamp(1, 64);
                            }
                        }
                    }
                }
                "p" | "h" => {
                    in_para = true;
                    cur_para.clear();
                }
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                "tab" if in_para => cur_para.push('\t'),
                "line-break" if in_para => cur_para.push('\n'),
                "s" if in_para => cur_para.push(' '),
                "table-cell" if in_table => {
                    let mut rep = 1usize;
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == "number-columns-repeated" {
                            if let Ok(v) = a.value.as_ref().parse::<usize>() {
                                rep = v.clamp(1, 32);
                            }
                        }
                    }
                    if cur_row.len() < 128 {
                        for _ in 0..rep.min(128 - cur_row.len()) {
                            cur_row.push(String::new());
                        }
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_para => {
                cur_para.push_str(t.as_ref());
            }
            Event::End(e) => match e.local_name().as_ref() {
                "p" | "h" if in_para => {
                    in_para = false;
                    let text = std::mem::take(&mut cur_para);
                    if in_cell {
                        if !cur_cell.is_empty() && !text.is_empty() {
                            cur_cell.push('\n');
                        }
                        cur_cell.push_str(&text);
                    } else if !text.trim().is_empty() {
                        paragraphs.push(text);
                    }
                }
                "table-cell" if in_cell => {
                    in_cell = false;
                    let val = std::mem::take(&mut cur_cell);
                    let effective = if val.is_empty() {
                        repeat_cols.min(8)
                    } else {
                        repeat_cols
                    };
                    for _ in 0..effective {
                        if cur_row.len() < 256 {
                            cur_row.push(val.clone());
                        }
                    }
                }
                "table-row" if in_table => {
                    while cur_row.last().is_some_and(String::is_empty) {
                        cur_row.pop();
                    }
                    if !cur_row.is_empty() {
                        cur_table.push(std::mem::take(&mut cur_row));
                    }
                }
                "table" if in_table => {
                    in_table = false;
                    if !cur_table.is_empty() {
                        tables.push(std::mem::take(&mut cur_table));
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok((paragraphs, tables))
}

fn parse_word_2003_xml(path: &Path) -> Result<(Vec<String>, Vec<Vec<Vec<String>>>)> {
    let mut reader = Reader::from_file(path)?;
    let mut buf = Vec::new();
    let mut paragraphs = Vec::new();
    let mut tables = Vec::new();
    let mut cur_para = String::new();
    let mut in_text = false;
    let mut in_tbl = false;
    let mut in_tc = false;
    let mut cur_tbl = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur_cell = String::new();

    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => match e.local_name().as_ref() {
                "tbl" => {
                    in_tbl = true;
                    cur_tbl.clear();
                }
                "tr" if in_tbl => cur_row.clear(),
                "tc" if in_tbl => {
                    in_tc = true;
                    cur_cell.clear();
                }
                "p" => cur_para.clear(),
                "t" => in_text = true,
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                "tab" => cur_para.push('\t'),
                "br" => cur_para.push('\n'),
                _ => {}
            },
            Event::Text(t) if in_text => {
                cur_para.push_str(t.as_ref());
            }
            Event::End(e) => match e.local_name().as_ref() {
                "t" => in_text = false,
                "p" => {
                    let text = std::mem::take(&mut cur_para);
                    if in_tc {
                        if !cur_cell.is_empty() && !text.is_empty() {
                            cur_cell.push('\n');
                        }
                        cur_cell.push_str(&text);
                    } else if !text.trim().is_empty() {
                        paragraphs.push(text);
                    }
                }
                "tc" if in_tc => {
                    in_tc = false;
                    cur_row.push(std::mem::take(&mut cur_cell));
                }
                "tr" if in_tbl => {
                    if !cur_row.is_empty() {
                        cur_tbl.push(std::mem::take(&mut cur_row));
                    }
                }
                "tbl" if in_tbl => {
                    in_tbl = false;
                    if !cur_tbl.is_empty() {
                        tables.push(std::mem::take(&mut cur_tbl));
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok((paragraphs, tables))
}

fn parse_excel_2003_xml(path: &Path) -> Result<Vec<Vec<Vec<String>>>> {
    let mut reader = Reader::from_file(path)?;
    let mut buf = Vec::new();
    let mut tables = Vec::new();
    let mut cur_table = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur_cell = String::new();
    let mut in_data = false;

    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => match e.local_name().as_ref() {
                "Table" => cur_table.clear(),
                "Row" => cur_row.clear(),
                "Cell" => cur_cell.clear(),
                "Data" => in_data = true,
                _ => {}
            },
            Event::Text(t) if in_data => {
                cur_cell.push_str(t.as_ref());
            }
            Event::End(e) => match e.local_name().as_ref() {
                "Data" => in_data = false,
                "Cell" => cur_row.push(std::mem::take(&mut cur_cell)),
                "Row" => {
                    if !cur_row.is_empty() {
                        cur_table.push(std::mem::take(&mut cur_row));
                    }
                }
                "Table" => {
                    if !cur_table.is_empty() {
                        tables.push(std::mem::take(&mut cur_table));
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(tables)
}

fn parse_html_paragraphs(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut in_tag = false;
    let mut in_skip = false;
    let mut tag = String::new();
    for ch in text.chars() {
        if out.len() >= MAX_EXTRACT_CHARS {
            break;
        }
        if ch == '<' {
            in_tag = true;
            tag.clear();
            continue;
        }
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let t = tag.trim().to_ascii_lowercase();
                let name = t.split_whitespace().next().unwrap_or("");
                match name {
                    "script" | "style" | "head" | "title" => in_skip = true,
                    "/script" | "/style" | "/head" | "/title" => in_skip = false,
                    "p" | "/p" | "br" | "br/" | "div" | "/div" | "tr" | "/tr" | "li" | "h1"
                    | "h2" | "h3" | "h4" | "h5" | "h6" => out.push('\n'),
                    "td" | "th" => out.push('\t'),
                    _ => {}
                }
            } else if tag.len() < 64 {
                tag.push(ch);
            }
            continue;
        }
        if !in_skip {
            out.push(ch);
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"");
    decoded
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Best-effort text salvage from binary Word 97-2003 (`WordDocument` CFB stream)
/// when LibreOffice is absent. Extracts readable UTF-16LE and ASCII text runs.
fn salvage_binary_doc_text(path: &Path) -> Result<Vec<String>> {
    let mut cfb = cfb::open(path)?;
    let mut stream = cfb
        .open_stream("WordDocument")
        .context("missing WordDocument stream")?;
    let mut raw = Vec::new();
    stream
        .by_ref()
        .take(MAX_FALLBACK_BYTES)
        .read_to_end(&mut raw)?;

    // MS-DOC FIB header starts with wIdent = 0xA5EC; text typically starts after FIB (>= 0x200).
    let start = if raw.len() > 0x200 && raw[0] == 0xEC && raw[1] == 0xA5 {
        0x200
    } else {
        0
    };
    let slice = &raw[start..];

    // Prefer UTF-16LE readable runs (handles Chinese + modern Word 97-2003 text cleanly).
    let mut utf16_runs = Vec::new();
    let mut cur = String::new();
    for pair in slice.chunks_exact(2) {
        let code = u16::from_le_bytes([pair[0], pair[1]]);
        match code {
            0x000D | 0x000A | 0x000B | 0x000C => {
                let t = cur.trim();
                if t.chars().count() >= 2 {
                    utf16_runs.push(t.to_owned());
                }
                cur.clear();
            }
            0x0009
            | 0x0020..=0x007E
            | 0x2000..=0x206F
            | 0x3000..=0x303F
            | 0x4E00..=0x9FFF
            | 0xFF00..=0xFFEF => {
                if let Some(ch) = char::from_u32(u32::from(code)) {
                    cur.push(ch);
                }
            }
            _ => {
                let t = cur.trim();
                if t.chars().count() >= 4 {
                    utf16_runs.push(t.to_owned());
                }
                cur.clear();
            }
        }
        if utf16_runs.len() >= 4096 {
            break;
        }
    }
    if cur.trim().chars().count() >= 2 {
        utf16_runs.push(cur.trim().to_owned());
    }
    if !utf16_runs.is_empty() {
        return Ok(utf16_runs);
    }

    // Fallback to ASCII runs for older single-byte .doc files.
    let mut ascii_runs = Vec::new();
    let mut run = String::new();
    for &b in slice {
        if matches!(b, b'\r' | b'\n') {
            if run.trim().len() >= 3 {
                ascii_runs.push(run.trim().to_owned());
            }
            run.clear();
        } else if matches!(b, b'\t' | 0x20..=0x7E) {
            run.push(b as char);
        } else {
            if run.trim().len() >= 6 {
                ascii_runs.push(run.trim().to_owned());
            }
            run.clear();
        }
    }
    if run.trim().len() >= 3 {
        ascii_runs.push(run.trim().to_owned());
    }
    Ok(ascii_runs)
}
