use super::*;
use wenlan_model::document::{Block, BlockContent};
#[derive(Clone, Debug)]
pub enum NoteMeta {
    Title(String),
    Parent(Option<DocumentId>),
    Favorite(bool),
}
#[derive(Clone, Debug)]
pub struct PageRow {
    pub id: DocumentId,
    pub parent: Option<DocumentId>,
    pub title: String,
    pub kind: String,
    pub favorite: bool,
    pub trashed: bool,
    pub revision: u64,
}
#[derive(Clone, Debug)]
pub struct SearchRow {
    pub doc: DocumentId,
    pub title: String,
    pub snippet: String,
    pub start_byte: u64,
    pub kind: String,
    pub entity: Vec<u8>,
    pub revision: u64,
}
impl Local {
    pub fn tree(&self) -> Result<Vec<PageRow>> {
        self.page_rows(false)
    }
    pub fn recent_pages(&self) -> Result<Vec<PageRow>> {
        self.page_rows(true)
    }
    pub fn record_page_open(&self, id: DocumentId) -> Result<()> {
        let changed = self.db.connection().execute_immediate(
            "INSERT OR REPLACE INTO desktop_recent_pages(doc_id)
             SELECT doc_id FROM documents WHERE ws_id=? AND doc_id=? AND deleted_at IS NULL",
            params![self.workspace, id.to_bytes()],
        )?;
        ensure!(changed == 1, "找不到文稿");
        Ok(())
    }
    fn page_rows(&self, recent: bool) -> Result<Vec<PageRow>> {
        let mut q=self.db.connection().prepare("WITH RECURSIVE tree(id,hidden,level,sort_key) AS (
           SELECT doc_id,deleted_at IS NOT NULL,0,printf('%020d:%s',order_key,hex(doc_id)) FROM documents WHERE ws_id=?1 AND parent_id IS NULL
            UNION ALL SELECT d.doc_id,t.hidden OR d.deleted_at IS NOT NULL,t.level+1,t.sort_key || '/' || printf('%020d:%s',d.order_key,hex(d.doc_id))
              FROM documents d JOIN tree t ON d.parent_id=t.id WHERE d.ws_id=?1)
           SELECT d.doc_id,d.parent_id,d.title,d.kind,d.favorite,t.hidden,d.doc_rev FROM tree t JOIN documents d ON d.doc_id=t.id
           LEFT JOIN desktop_recent_pages h ON h.doc_id=d.doc_id WHERE NOT ?2 OR (NOT t.hidden AND h.doc_id IS NOT NULL)
           ORDER BY CASE WHEN ?2 THEN h.opened END DESC,t.sort_key LIMIT CASE WHEN ?2 THEN 50 ELSE -1 END")?;
        let mut rows = q.query(params![self.workspace, recent])?;
        let mut out = vec![];
        while let Some(row) = rows.next()? {
            out.push(PageRow {
                id: DocumentId::from_bytes(row.get(0)?)?,
                parent: row
                    .get::<_, Option<Id>>(1)?
                    .map(DocumentId::from_bytes)
                    .transpose()?,
                title: row.get(2)?,
                kind: row.get(3)?,
                favorite: row.get(4)?,
                trashed: row.get(5)?,
                revision: row.get(6)?,
            });
        }
        Ok(out)
    }
    fn order(&self, parent: Option<DocumentId>) -> Result<i64> {
        Ok(self.db.connection().query_row(
            "SELECT COALESCE(MAX(order_key),0)+1 FROM documents WHERE ws_id=? AND parent_id IS ?",
            params![self.workspace, parent.map(|v| v.to_bytes())],
            |r| r.get(0),
        )?)
    }
    pub fn page_rev(&self, id: DocumentId) -> Result<u64> {
        Ok(self.db.connection().query_row(
            "SELECT doc_rev FROM documents WHERE ws_id=? AND doc_id=?",
            params![self.workspace, id.to_bytes()],
            |r| r.get(0),
        )?)
    }
    pub fn create_note(
        &mut self,
        title: &str,
        parent: Option<DocumentId>,
        source: &str,
    ) -> Result<DocumentId> {
        let id = DocumentId::from_bytes(new_id())?;
        let block = Block {
            id: BlockId::from_bytes(new_id())?,
            parent: None,
            content: BlockContent::Source(source.to_owned()),
        };
        self.insert_page(id, title, parent, Change::block(id.to_bytes(), &block, 0)?)
    }
    pub fn create_page(
        &mut self,
        kind: &str,
        title: &str,
        parent: Option<DocumentId>,
    ) -> Result<DocumentId> {
        use wenlan_model::{
            base::Base,
            deck::{Deck, Slide},
            id::{AxisRunId, FieldId, SheetId, SlideId, ViewId},
            sheet::{Sheet, Workbook},
            workspace::PageContent,
        };
        let content = match kind {
            "document" => return self.create_note(title, parent, ""),
            "spreadsheet" => PageContent::Spreadsheet(Workbook::new(Sheet::new(
                SheetId::from_bytes(new_id())?,
                "工作表1",
                AxisRunId::from_bytes(new_id())?,
                AxisRunId::from_bytes(new_id())?,
            )?)),
            "database" => PageContent::Database(Base::new(
                FieldId::from_bytes(new_id())?,
                ViewId::from_bytes(new_id())?,
            )),
            "presentation" => PageContent::Presentation(Deck {
                slides: vec![Slide {
                    id: SlideId::from_bytes(new_id())?,
                    master: None,
                    background: None,
                    objects: vec![],
                    notes: String::new(),
                    transition: Default::default(),
                    effects: vec![],
                }],
                ..Default::default()
            }),
            "board" => PageContent::Board(Default::default()),
            _ => anyhow::bail!("未知的澜阁文稿类型"),
        };
        let id = DocumentId::from_bytes(new_id())?;
        self.insert_page(id, title, parent, Change::content(id.to_bytes(), &content)?)
    }
    fn insert_page(
        &mut self,
        id: DocumentId,
        title: &str,
        parent: Option<DocumentId>,
        content: Change,
    ) -> Result<DocumentId> {
        ensure!(!title.trim().is_empty(), "请输入文稿名称");
        if let Some(p) = parent {
            self.page_rev(p)?;
        }
        self.change(
            self.workspace,
            &[
                Change::CreateDocument {
                    id: id.to_bytes(),
                    title: title.into(),
                    parent: parent.map(|p| p.to_bytes()),
                    order: self.order(parent)?,
                    now: unix_time(),
                },
                content,
            ],
        )?;
        Ok(id)
    }
    /// Workspace editor owns a single Source block. Other structural documents
    /// can be read or exported; rich history is never flattened on write.
    pub fn note(&self, id: DocumentId) -> Result<String> {
        ensure!(
            self.db.connection().query_row(
                "SELECT kind='document' FROM documents WHERE ws_id=? AND doc_id=?",
                params![self.workspace, id.to_bytes()],
                |r| r.get::<_, bool>(0)
            )?,
            "this workspace format uses its own editor"
        );
        let mut q = self
            .db
            .connection()
            .prepare("SELECT block_id FROM blocks WHERE doc_id=? ORDER BY order_key,block_id")?;
        let mut rows = q.query([id.to_bytes()])?;
        let mut text = String::new();
        let mut first = true;
        while let Some(row) = rows.next()? {
            if !first {
                text.push('\n')
            }
            first = false;
            text.push_str(&wenlan_storage::database::read_block_text(
                self.db.connection(),
                &row.get(0)?,
            )?)
        }
        Ok(text)
    }
    pub fn editable_note(&self, id: DocumentId) -> Result<bool> {
        Ok(self.db.connection().query_row(
            "SELECT count(*)=1 AND COALESCE(min(kind='source'),0) FROM blocks WHERE doc_id=?",
            [id.to_bytes()],
            |r| r.get(0),
        )?)
    }
    pub fn commit_note(&mut self, id: DocumentId, source: &str) -> Result<()> {
        let rev = self.page_rev(id)?;
        self.commit_note_at(id, rev, source)?;
        Ok(())
    }
    pub fn commit_note_at(&mut self, id: DocumentId, expected: u64, source: &str) -> Result<u64> {
        // Capture head before testing the page revision. A competing writer
        // after this check makes the database reject the operation's base.
        let head = self.db.revision(self.workspace)?;
        ensure!(self.page_rev(id)? == expected, "workspace page has changed");
        ensure!(
            self.editable_note(id)?,
            "structured document requires the block editor; export a copy"
        );
        let block = self.db.connection().query_row(
            "SELECT block_id FROM blocks WHERE doc_id=?",
            [id.to_bytes()],
            |r| r.get(0),
        )?;
        let original = wenlan_storage::database::read_block_text(self.db.connection(), &block)?;
        if source == original {
            return Ok(expected);
        }
        let mut prefix = original
            .bytes()
            .zip(source.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while !source.is_char_boundary(prefix) {
            prefix -= 1
        }
        let mut suffix = original[prefix..]
            .bytes()
            .rev()
            .zip(source[prefix..].bytes().rev())
            .take_while(|(a, b)| a == b)
            .count();
        while !source.is_char_boundary(source.len() - suffix)
            || !original.is_char_boundary(original.len() - suffix)
        {
            suffix -= 1
        }
        Ok(self.db.commit(
            self.workspace,
            new_id(),
            head,
            &[Change::Splice {
                document: id.to_bytes(),
                block,
                start: prefix as u64,
                removed: (original.len() - prefix - suffix) as u64,
                inserted: source[prefix..source.len() - suffix].to_owned(),
            }],
        )? as u64)
    }
    pub fn rename_note(&mut self, id: DocumentId, title: &str) -> Result<()> {
        self.set_note_meta_at(id, self.page_rev(id)?, NoteMeta::Title(title.into()))?;
        Ok(())
    }
    pub fn move_note(&mut self, id: DocumentId, parent: Option<DocumentId>) -> Result<()> {
        self.set_note_meta_at(id, self.page_rev(id)?, NoteMeta::Parent(parent))?;
        Ok(())
    }
    pub fn favorite(&mut self, id: DocumentId, value: bool) -> Result<()> {
        self.set_note_meta_at(id, self.page_rev(id)?, NoteMeta::Favorite(value))?;
        Ok(())
    }
    pub fn set_note_meta_at(
        &mut self,
        id: DocumentId,
        expected: u64,
        edit: NoteMeta,
    ) -> Result<u64> {
        let head = self.db.revision(self.workspace)?;
        ensure!(self.page_rev(id)? == expected, "workspace page has changed");
        let document = id.to_bytes();
        let change = match edit {
            NoteMeta::Title(title) => {
                ensure!(!title.trim().is_empty(), "page title is empty");
                Change::Rename { document, title }
            }
            NoteMeta::Parent(parent) => {
                if let Some(p) = parent {
                    self.page_rev(p)?;
                }
                Change::Move {
                    document,
                    parent: parent.map(|p| p.to_bytes()),
                    order: self.order(parent)?,
                }
            }
            NoteMeta::Favorite(value) => Change::Favorite { document, value },
        };
        Ok(self.db.commit(self.workspace, new_id(), head, &[change])? as u64)
    }
    pub fn recycle_note(&mut self, id: DocumentId, recycle: bool) -> Result<()> {
        self.change(
            self.workspace,
            &[Change::Recycle {
                document: id.to_bytes(),
                deleted_at: recycle.then(unix_time),
            }],
        )?;
        Ok(())
    }
    pub fn import_note(&mut self, file: &DiskFile, source: &str) -> Result<DocumentId> {
        self.create_note(
            file.path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("invalid title")?,
            None,
            source,
        )
    }
    pub fn export_note(&self, id: DocumentId, target: &Path) -> Result<OpenFile> {
        let extension = target
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default();
        ensure!(
            extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("txt"),
            "工作区笔记的文本导出支持 .md 或 .txt"
        );
        self.save_as(target, self.note(id)?.as_bytes())
    }
    pub fn search(&mut self, query: &str) -> Result<Vec<SearchRow>> {
        let ws = Uuid::from_bytes(self.workspace);
        if query.trim().is_empty() {
            return Ok(vec![]);
        }
        // Bound work during a keystroke; the independent index worker drains the remaining queue.
        wenlan_storage::search::index_pending(self.db.connection_mut(), 16)?;
        let hits = wenlan_storage::search::search(self.db.connection_mut(), ws, query, 50)?;
        let mut out = vec![];
        for h in hits {
            let Some(snippet) = h.snippet(self.db.connection(), ws)? else {
                continue;
            };
            let id = DocumentId::from_bytes(*h.document.as_bytes())?;
            let title = self.db.connection().query_row(
                "SELECT title FROM documents WHERE doc_id=?",
                [id.to_bytes()],
                |r| r.get(0),
            )?;
            out.push(SearchRow {
                doc: id,
                title,
                snippet,
                // A title hit opens the beginning of the document; its byte
                // offset belongs to the title, outside the edited source.
                start_byte: if h.kind == "documents" {
                    0
                } else {
                    h.start_byte
                },
                kind: h.kind,
                entity: h.entity,
                revision: h.revision as u64,
            })
        }
        Ok(out)
    }
}
