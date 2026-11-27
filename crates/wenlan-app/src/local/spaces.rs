use super::*;
use rusqlite::Transaction;

#[derive(Clone, Debug)]
pub struct SpaceRow {
    pub id: Id,
    pub title: String,
}

pub(super) fn initialize(tx: &Transaction<'_>) -> Result<Id> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS desktop_spaces(
            ws_id BLOB PRIMARY KEY REFERENCES workspaces(ws_id) ON DELETE CASCADE, title TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS desktop_active_space(
            slot INTEGER PRIMARY KEY CHECK(slot=1), ws_id BLOB NOT NULL REFERENCES desktop_spaces(ws_id));
         CREATE TABLE IF NOT EXISTS desktop_recent_pages(
            opened INTEGER PRIMARY KEY, doc_id BLOB NOT NULL UNIQUE REFERENCES documents(doc_id) ON DELETE CASCADE);"
    )?;
    // Existing databases and imported generations can already own pages. Give
    // those workspaces names while preserving their IDs, hierarchy and journal.
    tx.execute(
        "INSERT OR IGNORE INTO desktop_spaces(ws_id,title)
         SELECT ws_id,CASE WHEN n=1 THEN '我的空间' ELSE '空间 ' || n END
         FROM (SELECT ws_id,row_number() OVER (ORDER BY rowid) n FROM workspaces WHERE ws_id<>?)",
        [DISK_WS],
    )?;
    tx.execute("INSERT OR IGNORE INTO desktop_active_space SELECT 1,ws_id FROM desktop_spaces ORDER BY rowid LIMIT 1", [])?;
    Ok(tx.query_row(
        "SELECT ws_id FROM desktop_active_space WHERE slot=1",
        [],
        |r| r.get(0),
    )?)
}

impl Local {
    pub fn workspace_id(&self) -> Id {
        self.workspace
    }
    pub fn spaces(&self) -> Result<Vec<SpaceRow>> {
        let mut query = self
            .db
            .connection()
            .prepare("SELECT ws_id,title FROM desktop_spaces ORDER BY rowid")?;
        Ok(query
            .query_map([], |r| {
                Ok(SpaceRow {
                    id: r.get(0)?,
                    title: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn create_space(&mut self, title: &str) -> Result<Id> {
        let title = title.trim();
        ensure!(!title.is_empty(), "请输入空间名称");
        let ws = new_id();
        let tx = self
            .db
            .connection_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO workspaces(ws_id) VALUES(?)", [ws])?;
        tx.execute("INSERT INTO desktop_spaces VALUES(?,?)", params![ws, title])?;
        tx.execute("UPDATE desktop_active_space SET ws_id=? WHERE slot=1", [ws])?;
        tx.commit()?;
        self.workspace = ws;
        Ok(ws)
    }
    pub fn switch_space(&mut self, ws: Id) -> Result<()> {
        let changed = self.db.connection().execute_immediate(
            "UPDATE desktop_active_space SET ws_id=?1 WHERE slot=1 AND EXISTS(SELECT 1 FROM desktop_spaces WHERE ws_id=?1)", [ws])?;
        ensure!(changed == 1, "找不到这个空间");
        self.workspace = ws;
        Ok(())
    }
    /// A queued search stays in the originating window's space even if
    /// another window has selected a different default for the next launch.
    pub fn worker_in(profile: &Path, ws: Id) -> Result<Self> {
        let mut worker = Self::worker(profile)?;
        worker.workspace = worker.db.connection().query_row(
            "SELECT ws_id FROM desktop_spaces WHERE ws_id=?",
            [ws],
            |r| r.get(0),
        )?;
        Ok(worker)
    }
}
