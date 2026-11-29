use super::*;
use anyhow::{Result, bail};
use std::io::Write;
use wenlan_calc::Scalar;
use wenlan_ooxml::{
    docx,
    opc::Package,
    xlsx::{Cell, Spreadsheet, Worksheet},
};
use wenlan_storage::conversion::{
    Converter, DetectedLegacy, FallbackDocument, extract_fallback_document, sniff_legacy_file,
};

pub fn import_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            ["html", "htm", "mht", "mhtml", "xml"]
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s))
        })
}

pub fn open(
    hint: FileFormat,
    mut reader: impl Read,
    converter: Option<&Converter>,
) -> Result<Preview> {
    // Both sniffing and extraction must see the exact snapshot acquired at open.
    let mut file = tempfile::NamedTempFile::new()?;
    io::copy(&mut reader, &mut file)?;
    file.flush()?;
    let path = file.path();
    let detected = sniff_legacy_file(path)?;
    let (format, data, note) = match detected {
        DetectedLegacy::EncryptedContainer => {
            bail!("此 Office 文件受密码保护。请在原应用中使用密码打开，再将解密后的副本交给文澜。")
        }
        DetectedLegacy::ModernOoxml(mut format) => {
            let bytes = std::fs::read(path)?;
            if format == FileFormat::Xlsx {
                let pkg = Package::open(Cursor::new(&bytes), Default::default())?;
                if pkg
                    .names()
                    .any(|n| n.eq_ignore_ascii_case("xl/vbaProject.bin"))
                {
                    format = FileFormat::Xlsm;
                }
            }
            (
                format,
                bytes,
                format!(
                    "已识别为 {} 文档，可保存为正确的扩展名。",
                    format.extension().to_uppercase()
                ),
            )
        }
        detected => {
            let from = match detected {
                DetectedLegacy::Rtf => FileFormat::Rtf,
                DetectedLegacy::OpenDocument(f) | DetectedLegacy::CompoundBinary(f) => f,
                DetectedLegacy::ExcelXml => FileFormat::Xls,
                _ => hint,
            };
            let target = from.conversion_target().unwrap_or(FileFormat::Docx);
            if let Some(mut out) = converter.and_then(|c| c.convert(path, from, target).ok()) {
                let mut bytes = Vec::new();
                out.read_to_end(&mut bytes)?;
                (
                    target,
                    bytes,
                    format!(
                        "已转换为 {}，保存副本可保留原文件。",
                        target.extension().to_uppercase()
                    ),
                )
            } else {
                let fallback = extract_fallback_document(path, from)?;
                let (format, bytes) = build_fallback(&fallback, target)?;
                (format, bytes, fallback.notice)
            }
        }
    };
    let mut preview = if matches!(detected, DetectedLegacy::ModernOoxml(_)) {
        Preview::desktop(format, Cursor::new(data))?
    } else {
        Preview::open(format, Cursor::new(data))?
    };
    if !preview.editable() {
        preview.zoomed = true;
    }
    preview.import_notice = Some(note);
    Ok(preview)
}

fn build_fallback(f: &FallbackDocument, target: FileFormat) -> Result<(FileFormat, Vec<u8>)> {
    anyhow::ensure!(
        !f.paragraphs.is_empty() || !f.tables.is_empty(),
        "文件中没有可提取的正文或表格"
    );
    let mut bytes = Vec::new();
    if target == FileFormat::Xlsx {
        let mut book = Spreadsheet::new(sheet(0)?);
        for (i, rows) in f.tables.iter().enumerate() {
            if i > 0 {
                book.sheets.push(sheet(i)?);
            }
            let s = &mut book.sheets[i];
            for (r, row) in rows.iter().enumerate() {
                for (c, value) in row.iter().enumerate() {
                    if !value.is_empty() {
                        s.cells.insert(
                            (r.try_into()?, c.try_into()?),
                            Cell::new(Scalar::Text(value.clone())),
                        );
                    }
                }
            }
        }
        if !f.paragraphs.is_empty() {
            let i = f.tables.len();
            if i > 0 {
                book.sheets.push(sheet(i)?);
            }
            for (r, value) in f.paragraphs.iter().enumerate() {
                book.sheets[i]
                    .cells
                    .insert((r.try_into()?, 0), Cell::new(Scalar::Text(value.clone())));
            }
        }
        book.write(&mut bytes)?;
        Ok((FileFormat::Xlsx, bytes))
    } else {
        let mut doc = docx::Document::new();
        for p in &f.paragraphs {
            doc.insert_block(docx::paragraph(p))?;
        }
        for table in &f.tables {
            let mut t = docx::Element::word("tbl");
            for row in table {
                let mut r = docx::Element::word("tr");
                for v in row {
                    r.push(docx::Element::word("tc").with(docx::paragraph(v)));
                }
                t.push(r);
            }
            doc.insert_block(t)?;
        }
        doc.write_new(&mut bytes)?;
        Ok((FileFormat::Docx, bytes))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opendocument_and_office_2003_xml_extract_content_without_a_converter() -> Result<()> {
        let word_xml = r#"<?xml version="1.0"?><w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml"><w:body><w:p><w:r><w:t>文澜兼容校样</w:t></w:r></w:p></w:body></w:wordDocument>"#;
        let excel_xml = r#"<?xml version="1.0"?><Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Worksheet ss:Name="Test"><Table><Row><Cell><Data ss:Type="String">文澜兼容校样</Data></Cell></Row></Table></Worksheet></Workbook>"#;
        for (hint, bytes, expected) in [
            (
                FileFormat::Odt,
                include_bytes!("../../tests/fixtures/fallback.odt").as_slice(),
                FileFormat::Docx,
            ),
            (
                FileFormat::Ods,
                include_bytes!("../../tests/fixtures/fallback.ods").as_slice(),
                FileFormat::Xlsx,
            ),
            (FileFormat::Doc, word_xml.as_bytes(), FileFormat::Docx),
            (FileFormat::Doc, excel_xml.as_bytes(), FileFormat::Xlsx),
        ] {
            let preview = open(hint, bytes, None)?;
            assert_eq!(preview.format(), expected);
            assert!(preview.import_notice.is_some());
            let mut pkg = Package::open(Cursor::new(preview.bytes()?), Default::default())?;
            let content = if expected == FileFormat::Xlsx {
                let book = Spreadsheet::read(&mut pkg)?;
                book.sheets[0].cells[&(0, 0)].value.to_string()
            } else {
                docx::Document::read(&mut pkg)?.try_body()?.text()
            };
            assert!(content.contains("文澜兼容校样"), "{hint:?}: {content}");
        }
        Ok(())
    }

    #[test]
    fn modern_sheet_and_slides_under_old_extensions_keep_the_original_package() -> Result<()> {
        let mut excel = Vec::new();
        Spreadsheet::new(sheet(0)?).write(&mut excel)?;
        let mut ppt = Vec::new();
        wenlan_ooxml::pptx::DeckBuilder::default().write(&mut ppt)?;
        for (hint, bytes, expected) in [
            (FileFormat::Xls, excel, FileFormat::Xlsx),
            (FileFormat::Ppt, ppt, FileFormat::Pptx),
        ] {
            let preview = open(hint, bytes.as_slice(), None)?;
            assert!(preview.editable());
            assert_eq!(preview.format(), expected);
            assert_eq!(&*preview.bytes()?, bytes);
        }
        Ok(())
    }

    #[test]
    fn renamed_ooxml_and_rtf_open_without_a_converter() -> Result<()> {
        let mut bytes = Vec::new();
        let mut doc = docx::Document::new();
        doc.insert_block(docx::paragraph("Native office"))?;
        doc.write_new(&mut bytes)?;
        let native = open(FileFormat::Doc, Cursor::new(&bytes), None)?;
        assert_eq!(native.bytes()?.as_ref(), bytes);
        let extracted = open(FileFormat::Doc, &br"{\rtf1 Hello\par World}"[..], None)?;
        let mut pkg = Package::open(Cursor::new(extracted.bytes()?), Default::default())?;
        let doc = docx::Document::read(&mut pkg)?;
        let body = doc.try_body()?.text();
        assert!(body.contains("Hello") && body.contains("World"));
        assert!(extracted.import_notice.is_some());
        Ok(())
    }
}
fn sheet(index: usize) -> Result<Worksheet> {
    let n = index + 1;
    Ok(Worksheet::new(
        wenlan_model::id::SheetId::from_u128(n as u128)?,
        format!("工作表{n}"),
        format!("xl/worksheets/sheet{n}.xml"),
    ))
}
