//! A reversible, same-volume file center recycle operation. The ordinary rename
//! journal reconciles the physical move. The receipt records the original name
//! before the move so a crash can never strand the item without a destination.
use super::*;
const RECEIPTS: &str = "CREATE TABLE IF NOT EXISTS library_recycle(
    receipt TEXT PRIMARY KEY, root TEXT NOT NULL, relative TEXT NOT NULL,
    parked TEXT NOT NULL UNIQUE, identity BLOB NOT NULL)";
impl FileCenter<'_> {
    /// Retain the actual directory entry on its own volume, with its stable file bindings.
    pub fn recycle_relative(&self, relative: &str) -> Result<()> {
        ensure!(!relative.is_empty(), "cannot recycle library root");
        let src = self.relative(relative)?;
        self.check_external(&src)?;
        let root = self.root()?.context("choose a local directory first")?;
        let receipt = Uuid::now_v7().to_string();
        let name = format!(
            ".wenlan-recycled-{receipt}{}",
            src.extension()
                .and_then(|s| s.to_str())
                .map(|s| format!(".{s}"))
                .unwrap_or_default()
        );
        let dst = root.join(name);
        let ident = paths::object_identity(&src)?.context("source is missing")?;
        self.conn.write_immediate(|db| {
            db.execute_batch(RECEIPTS)?;
            db.execute(
                "INSERT INTO library_recycle VALUES(?,?,?,?,?)",
                params![receipt, text(&root)?, relative, text(&dst)?, ident],
            )?;
            Ok(())
        })?;
        // Keep the receipt on error; a move may have reached disk before the journal commit.
        self.relocate(&src, &dst)
    }
    pub fn recycled_entries(&self) -> Result<Vec<(String, PathBuf)>> {
        if !self.has_recycle_receipts()? {
            return Ok(Vec::new());
        }
        let Some(root) = self.root()? else {
            return Ok(Vec::new());
        };
        let mut q=self.conn.prepare("SELECT receipt,relative,parked,identity FROM library_recycle WHERE root=? ORDER BY receipt DESC")?;
        let mut rows = q.query([text(&root)?])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let relative: String = row.get(1)?;
            let p = PathBuf::from(row.get::<_, String>(2)?);
            let identity: Vec<u8> = row.get(3)?;
            if within(&root, &p)? && paths::object_identity(&p)?.as_ref() == Some(&identity) {
                out.push((row.get(0)?, child(&root, &relative)?));
            }
        }
        Ok(out)
    }
    pub fn parked(&self, path: &Path) -> Result<bool> {
        if !self.has_recycle_receipts()? {
            return Ok(false);
        }
        let mut q = self.conn.prepare("SELECT parked FROM library_recycle")?;
        for p in q.query_map([], |r| r.get::<_, String>(0))? {
            if within(Path::new(&p?), path)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn has_recycle_receipts(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='library_recycle' AND type='table')",
            [], |row| row.get(0),
        )?)
    }
    pub fn purge_recycled(&self, receipt: &str) -> Result<()> {
        let root = self.root()?.context("请先选择原来的文件夹")?;
        let _parent = DirectoryGuard::acquire(&root)?;
        let _lock = self.location_lock()?;
        self.recover_locations_locked()?;
        let (parked, expected): (String, Vec<u8>) = self.conn.query_row(
            "SELECT parked,identity FROM library_recycle WHERE receipt=? AND root=?",
            params![receipt, text(&root)?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let path = Path::new(&parked);
        let uuid = Uuid::parse_str(receipt)?;
        ensure!(
            path.parent() == Some(root.as_path())
                && path.file_stem().and_then(|s| s.to_str())
                    == Some(&format!(".wenlan-recycled-{uuid}")),
            "回收站记录无效"
        );
        self.check_external(path)?;
        ensure!(
            paths::object_identity(path)?.as_ref() == Some(&expected),
            "文件已被替换"
        );
        self.record_location(path, None)?;
        let deleted = if fs::symlink_metadata(path)?.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        if let Err(error) = deleted {
            self.recover_locations_locked()?;
            return Err(error.into());
        }
        self.apply_location(path, None)?;
        self.conn
            .execute_immediate("DELETE FROM library_recycle WHERE receipt=?", [receipt])?;
        Ok(())
    }
    pub fn restore_recycled(&self, receipt: &str) -> Result<()> {
        ensure!(self.has_recycle_receipts()?, "unknown recycle receipt");
        let root = self.root()?.context("choose a local directory first")?;
        let (relative, parked, identity): (String, String, Vec<u8>) = self.conn.query_row(
            "SELECT relative,parked,identity FROM library_recycle WHERE receipt=? AND root=?",
            params![receipt, text(&root)?],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let src = Path::new(&parked);
        let id = Uuid::parse_str(receipt)?;
        ensure!(
            src.parent() == Some(root.as_path())
                && src.file_stem().and_then(|v| v.to_str())
                    == Some(&format!(".wenlan-recycled-{id}")),
            "invalid recycle receipt"
        );
        let target = self.relative(&relative)?;
        ensure!(
            paths::object_identity(src)?.as_ref() == Some(&identity),
            "recycled item changed"
        );
        self.relocate(src, &target)?;
        self.conn
            .execute_immediate("DELETE FROM library_recycle WHERE receipt=?", [receipt])?;
        Ok(())
    }
}
