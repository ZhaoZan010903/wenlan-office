use super::*;
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
};
use wenlan_doc::text::TextDocument;
use wenlan_model::files::FileFormat;

#[derive(Clone, Debug)]
pub enum SourceLocation {
    Text(std::ops::Range<usize>),
    Pdf(wenlan_pdf::text_layer::TextHit),
}

#[derive(Clone, Debug)]
pub struct SourceMatch {
    pub location: SourceLocation,
    pub excerpt: String,
}

impl SourceMatch {
    pub fn in_text(doc: &TextDocument, query: &str, cancel: &AtomicBool) -> Result<Option<Self>> {
        let mut first = None;
        doc.search(query, cancel, |range| {
            first = Some(range);
            Ok(false)
        })?;
        let Some(range) = first else { return Ok(None) };
        let excerpt =
            doc.slice_utf16(range.start..doc.len_utf16().min(range.start.saturating_add(70)))?;
        Ok(Some(Self {
            location: SourceLocation::Text(range),
            excerpt: String::from_utf16_lossy(&excerpt)
                .lines()
                .next()
                .unwrap_or(query)
                .into(),
        }))
    }
    pub fn in_markdown(source: &str, query: &str) -> Option<Self> {
        let at = source.find(query)?;
        let start = source[..at].encode_utf16().count();
        Some(Self {
            location: SourceLocation::Text(start..start + query.encode_utf16().count()),
            excerpt: source[at..].lines().next()?.chars().take(70).collect(),
        })
    }
}

pub struct BackupPreview {
    pub text: String,
    pub bytes: u64,
}

impl Local {
    pub fn backup_history_enabled(&self) -> Result<bool> {
        Ok(self.db.connection().query_row(
            "SELECT COALESCE((SELECT value FROM file_settings WHERE key='keep_backup_history'),'1') = '1'",
            [], |row| row.get(0),
        )?)
    }
    pub fn set_backup_history(&self, enabled: bool) -> Result<()> {
        self.db.connection().execute_immediate(
            "INSERT INTO file_settings(key,value) VALUES('keep_backup_history',?1)
            ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [if enabled { "1" } else { "0" }],
        )?;
        Ok(())
    }
    pub fn pinned_files(&self) -> Result<BTreeSet<PathBuf>> {
        let mut q = self.db.connection().prepare(
            "SELECT COALESCE(f.path,p.path) FROM desktop_pins p LEFT JOIN files f USING(file_id)
             WHERE f.file_id IS NULL OR f.trashed=0",
        )?;
        Ok(q.query_map([], |row| row.get::<_, String>(0))?
            .map(|s| s.map(PathBuf::from))
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn toggle_pin(&self, path: &Path) -> Result<()> {
        let path = path.to_str().context("无法识别此文件名")?;
        self.db.connection().write_immediate(|conn| {
            let removed = conn.execute(
                "DELETE FROM desktop_pins WHERE path=?1 COLLATE NOCASE OR file_id IN
                (SELECT file_id FROM files WHERE path=?1 COLLATE NOCASE AND trashed=0)",
                [path],
            )?;
            if removed == 0 {
                conn.execute(
                    "INSERT INTO desktop_pins(path,file_id) VALUES(?1,
                    (SELECT file_id FROM files WHERE path=?1 COLLATE NOCASE AND trashed=0))",
                    [path],
                )?;
            }
            Ok(())
        })
    }

    pub fn purge_recycled(&self, receipt: &str) -> Result<()> {
        self.db.file_center()?.purge_recycled(receipt)
    }

    pub fn verify_backup(&self, id: FileId, digest: [u8; 32]) -> Result<()> {
        let _file = self.db.file_center()?.backup_version(id, digest)?;
        Ok(())
    }
    pub fn preview_backup(
        &self,
        id: FileId,
        digest: [u8; 32],
        path: &Path,
    ) -> Result<BackupPreview> {
        let mut file = self.db.file_center()?.backup_version(id, digest)?;
        let bytes = file.metadata()?.len();
        let format = path
            .extension()
            .and_then(|e| e.to_str())
            .and_then(FileFormat::from_extension);
        let cancel = AtomicBool::new(false);
        let text = match format {
            Some(FileFormat::Md | FileFormat::Txt | FileFormat::Csv) => {
                use wenlan_doc::text::{EncodingPreview, TextEncoding};
                let preview = EncodingPreview::read(&mut file)?;
                if format == Some(FileFormat::Md) {
                    preview.text(TextEncoding::Utf8)?
                } else if let [enc] = preview.detection.candidates[..] {
                    preview.text(enc)?
                } else {
                    let mut lines = vec!["此版本可能使用以下编码".into()];
                    for &enc in &preview.detection.candidates {
                        if let Ok(sample) = preview.text(enc) {
                            lines.push(format!(
                                "{}\n{}",
                                crate::writing::encoding_name(enc),
                                sample.chars().take(350).collect::<String>()
                            ));
                        }
                    }
                    lines.join("\n\n")
                }
            }
            Some(FileFormat::Pdf) => {
                let pdf = wenlan_pdf::PdfDocument::open(file, Default::default(), &cancel)?;
                let layer = pdf.text_layer(0, &cancel)?;
                format!(
                    "第 1 页 / 共 {} 页\n\n{}",
                    pdf.pages().len(),
                    layer.text.chars().take(4096).collect::<String>()
                )
            }
            Some(FileFormat::Docx) => {
                let mut pkg = wenlan_ooxml::opc::Package::open(file, Default::default())?;
                let doc = wenlan_ooxml::docx::Document::read(&mut pkg)?;
                doc.body()
                    .descendants("w", "p")
                    .into_iter()
                    .take(60)
                    .map(|p| p.text())
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Some(FileFormat::Xlsx | FileFormat::Xlsm) => {
                let mut package = wenlan_ooxml::opc::Package::open(file, Default::default())?;
                let book = wenlan_ooxml::xlsx::Spreadsheet::read(&mut package)?;
                let mut lines = Vec::new();
                for sheet in book.sheets.iter().take(4) {
                    lines.push(format!("工作表  {}", sheet.name));
                    for ((row, col), cell) in sheet.cells.iter().take(24) {
                        lines.push(format!(
                            "{}    {}",
                            wenlan_model::sheet::Address::new(*row, *col)?,
                            cell.value
                        ));
                    }
                }
                lines.join("\n")
            }
            Some(FileFormat::Pptx) => {
                let mut deck = wenlan_ooxml::pptx::Presentation::open(file, Default::default())?;
                let mut lines = vec![format!("共 {} 张幻灯片", deck.slides().len())];
                for (i, slide) in deck
                    .slides()
                    .iter()
                    .take(4)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .enumerate()
                {
                    lines.push(format!("第 {} 张", i + 1));
                    for shape in deck.layer(&slide.part)?.objects {
                        lines.extend(shape.paragraphs.iter().take(16).map(|p| p.text()));
                    }
                }
                lines.join("\n")
            }
            _ => {
                format!(
                    "{}\n文件大小  {} 字节",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    bytes
                )
            }
        };
        Ok(BackupPreview {
            text: text.chars().take(4096).collect(),
            bytes,
        })
    }

    /// Reading for search leaves the visible recent-file order and bindings untouched.
    pub fn first_source_match(
        &self,
        path: &Path,
        query: &str,
        cancel: &AtomicBool,
    ) -> Result<Option<SourceMatch>> {
        let format = path
            .extension()
            .and_then(|e| e.to_str())
            .and_then(FileFormat::from_extension);
        if !matches!(
            format,
            Some(FileFormat::Md | FileFormat::Txt | FileFormat::Pdf)
        ) {
            return Ok(None);
        }
        let mut file = self.db.file_center()?.preview_source(path)?;
        if format == Some(FileFormat::Pdf) {
            let pdf = wenlan_pdf::PdfDocument::open(file, Default::default(), cancel)?;
            for p in 0..pdf.pages().len() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let layer = pdf.text_layer(p, cancel)?;
                if let Some(at) = layer.text.find(query) {
                    return Ok(Some(SourceMatch {
                        location: SourceLocation::Pdf(layer.select_bytes(at..at + query.len())?),
                        excerpt: layer.text[at..].chars().take(56).collect(),
                    }));
                }
            }
            return Ok(None);
        }
        if format == Some(FileFormat::Md) {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut file, &mut text)?;
            return Ok(SourceMatch::in_markdown(
                text.trim_start_matches('\u{feff}'),
                query,
            ));
        }
        let doc = TextDocument::open(&mut file, None)?;
        SourceMatch::in_text(&doc, query, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn pin_follows_registered_file_and_search_leaves_recents_untouched() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path().join("项目");
        fs::create_dir(&root)?;
        let profile = temp.path().join("profile");
        let path = root.join("原名.md");
        let other = root.join("记录.txt");
        fs::write(&path, "😀\r\n第二行查找内容")?;
        fs::write(&other, "\u{feff}😀\r\n第二行查找内容")?;
        let local = Local::open(&profile)?;
        local.select_root(&root)?;
        local.toggle_pin(&path)?;
        local.inspect(&path)?;
        local.inspect(&other)?;
        let paths =
            || -> Result<Vec<_>> { Ok(local.recent()?.into_iter().map(|r| r.path).collect()) };
        let order = paths()?;
        let cancel = AtomicBool::new(false);
        let matched = local.first_source_match(&path, "查找", &cancel)?.unwrap();
        assert!(matches!(matched.location, SourceLocation::Text(r) if r==(7..9)));
        let matched = local.first_source_match(&other, "查找", &cancel)?.unwrap();
        assert!(matches!(matched.location, SourceLocation::Text(r) if r==(6..8)));
        assert_eq!(paths()?, order);
        local.rename("原名.md", "新名.md")?;
        drop(local);
        let local = Local::open(&profile)?;
        let renamed = root.join("新名.md");
        assert_eq!(local.pinned_files()?, [renamed.clone()].into());
        local.toggle_pin(&renamed)?;
        assert!(local.pinned_files()?.is_empty());
        Ok(())
    }

    #[test]
    fn backup_preference_retains_older_history_and_one_verified_recovery_copy() -> Result<()> {
        let temp = tempdir()?;
        let profile = temp.path().join("profile");
        let path = temp.path().join("礼单.md");
        fs::write(&path, "甲")?;
        let mut local = Local::open(&profile)?;
        let first = local.inspect(&path)?.metadata;
        let mut b = local.bind(&first)?;
        local.save(&mut b, "乙".as_bytes())?;
        local.set_backup_history(false)?;
        for s in ["丙", "丁", "戊"] {
            local.save(&mut b, s.as_bytes())?
        }
        drop(local);
        let local = Local::open(&profile)?;
        let versions = local.backups()?;
        assert_eq!(versions.len(), 2);
        assert_eq!(
            local.preview_backup(first.id, first.sha256, &path)?.text,
            "甲"
        );
        let last = versions.iter().find(|v| v.latest).unwrap();
        assert_eq!(
            local.preview_backup(last.id, last.digest, &path)?.text,
            "丁"
        );
        assert_eq!(fs::read_to_string(&path)?, "戊");
        local.restore_backup_version(last.id, last.digest)?;
        assert_eq!(fs::read_to_string(&path)?, "丁");
        Ok(())
    }

    #[test]
    fn file_center_old_backup_time_uses_archived_file_metadata_after_reopen() -> Result<()> {
        let tmp = tempdir()?;
        let path = tmp.path().join("历史.md");
        let profile = tmp.path().join("profile");
        let mut local = Local::open(&profile)?;
        fs::write(&path, "原件")?;
        let mut bound = local.bind(&local.inspect(&path)?.metadata)?;
        local.save(&mut bound, "修订".as_bytes())?;
        let current = local.backups()?.pop().unwrap();
        assert!(current.time_label.starts_with("备份于 "));
        // Reopen the table layout used by profiles created before timestamps were stored.
        local
            .db
            .connection()
            .execute_immediate("DROP TABLE file_backup_times", [])?;
        drop(local);
        let local = Local::open(&profile)?;
        let old = local.backups()?.pop().unwrap();
        assert_eq!(
            (old.id, old.digest, old.path),
            (current.id, current.digest, path)
        );
        assert!(old.time_label.starts_with("归档文件修改于 "));
        assert!(old.time_label.contains(':'));
        Ok(())
    }

    #[test]
    fn purge_only_deletes_the_parked_identity_for_its_own_receipt() -> Result<()> {
        let tmp = tempdir()?;
        let root = tmp.path().join("资料");
        fs::create_dir(&root)?;
        let local = Local::open(&tmp.path().join("profile"))?;
        local.select_root(&root)?;
        let path = root.join("记录.txt");
        fs::write(&path, "原件")?;
        local.inspect(&path)?;
        local.recycle_file("记录.txt")?;
        let key = local.trash_entries()?.pop().unwrap().key;
        let parked = root.join(format!(".wenlan-recycled-{key}.txt"));
        let holding = root.join("暂存");
        fs::rename(&parked, &holding)?;
        fs::write(&parked, "同名替换")?;
        assert!(local.purge_recycled(&key).is_err());
        assert_eq!(fs::read_to_string(&parked)?, "同名替换");
        fs::remove_file(&parked)?;
        fs::rename(holding, &parked)?;
        fs::write(&path, "新文件")?;
        local.purge_recycled(&key)?;
        assert!(!parked.exists());
        assert_eq!(fs::read_to_string(&path)?, "新文件");
        local.create_dir("", "子目录")?;
        fs::write(root.join("子目录/内容.txt"), "归档")?;
        local.recycle_file("子目录")?;
        let dir = local.trash_entries()?.pop().unwrap().key;
        local.purge_recycled(&dir)?;
        assert!(local.trash_entries()?.is_empty());
        Ok(())
    }
}
