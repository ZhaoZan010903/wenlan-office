use std::{
    io::{self, Read, Seek, Write},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};
use wenlan_model::{drawing::Rgba, id::FileId};
use wenlan_pdf::{
    Limits, PageId, PdfDocument, Point, Quad,
    navigation::Navigation,
    pages::{PageEdits, SignaturePolicy},
};

pub(super) fn invalid(s: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.to_string())
}
pub(super) struct Original {
    pub pdf: PdfDocument,
    pub nav: Navigation,
}
impl Original {
    pub fn open(source: impl Read + Seek) -> io::Result<Arc<Self>> {
        let cancel = AtomicBool::new(false);
        let pdf = PdfDocument::open(source, Limits::default(), &cancel)?;
        let nav = pdf.navigation(&cancel)?;
        Ok(Arc::new(Self { pdf, nav }))
    }
}
#[derive(Clone)]
pub(super) enum Change {
    Rotate(usize, i32),
    Move(usize, usize),
    Delete(usize),
    Highlight(usize, Arc<[Quad]>, Rgba),
    TextLine(usize, Arc<[Quad]>, Rgba, bool),
    InsertBlank(usize, Arc<Original>),
    Note(usize, Point, String),
    Append(Arc<Original>),
}
#[derive(Clone)]
pub(super) enum Mark {
    Highlight(Arc<[Quad]>, Rgba),
    TextLine(Arc<[Quad]>, Rgba, bool),
    Note(Point, String),
}
#[derive(Clone)]
pub(super) struct Sheet {
    pub source: Arc<Original>,
    pub index: usize,
    pub turn: u16,
    pub marks: Vec<Mark>,
}
impl Sheet {
    pub fn id(&self) -> Option<PageId> {
        self.source.pdf.pages().get(self.index).map(|p| p.id)
    }
}
#[derive(Clone)]
pub struct PdfSnapshot {
    source: Arc<Original>,
    changes: Vec<Change>,
    pub(super) expected: [u8; 32],
}
#[derive(Clone)]
pub enum CopyTool {
    Watermark(wenlan_pdf::WatermarkOptions),
    Encrypt { user: String, owner: String },
}
impl std::fmt::Debug for CopyTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Watermark(_) => "Watermark",
            Self::Encrypt { .. } => "Encrypt",
        })
    }
}
impl PdfSnapshot {
    /// Transform the current page order and annotations, then atomically publish an independent file.
    pub fn export_tool(
        &self,
        tool: &CopyTool,
        path: &Path,
        ack: bool,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let scratch = tempfile::tempdir_in(parent)?;
        let staged = scratch.path().join("pages.pdf");
        self.export_copy(None, &staged, ack, cancel, &mut |_, _| {})?;
        let source = std::fs::File::open(staged)?;
        let bytes = match tool {
            CopyTool::Watermark(opts) => PdfDocument::open(source, Limits::default(), cancel)?
                .apply_text_watermark(opts, cancel)?,
            CopyTool::Encrypt { user, owner } => {
                PdfDocument::encrypt_bytes(source, user, owner, Limits::default(), cancel)?
            }
        };
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        for chunk in bytes.chunks(64 * 1024) {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            temp.write_all(chunk)?;
        }
        temp.as_file().sync_all()?;
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        temp.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
    fn edits(&self) -> io::Result<PageEdits<'_>> {
        self.edits_checked(&AtomicBool::new(false))
    }
    fn edits_checked(&self, cancel: &AtomicBool) -> io::Result<PageEdits<'_>> {
        let mut edits = self.source.pdf.edit_pages();
        for op in &self.changes {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            match op {
                Change::Rotate(page, d) => edits.rotate(&[*page], *d)?,
                Change::Move(from, to) => {
                    let mut order: Vec<_> = (0..edits.len()).collect();
                    if *from >= order.len() || *to >= order.len() {
                        return Err(invalid("页码无效"));
                    }
                    let n = order.remove(*from);
                    order.insert(*to, n);
                    edits.reorder(&order)?;
                }
                Change::Delete(page) => edits.remove(&[*page])?,
                Change::Highlight(page, qs, c) => edits.add_highlight(*page, qs, *c)?,
                Change::Note(page, p, s) => edits.add_note(*page, *p, s)?,
                Change::TextLine(page, qs, c, strike) => {
                    edits.add_text_line(*page, qs, *c, *strike)?
                }
                Change::InsertBlank(page, doc) => {
                    let mut order: Vec<_> = (0..edits.len()).collect();
                    if *page > order.len() || doc.pdf.pages().len() != 1 {
                        return Err(invalid("插入页码无效"));
                    }
                    order.insert(*page, edits.len());
                    edits.append(&doc.pdf)?;
                    edits.reorder(&order)?;
                }
                Change::Append(doc) => edits.append(&doc.pdf)?,
            }
        }
        Ok(edits)
    }
    pub fn copy_only(&self) -> bool {
        self.source.pdf.is_signed()
            || self
                .changes
                .iter()
                .any(|c| matches!(c, Change::Append(_) | Change::InsertBlank(..)))
    }
    pub fn signed(&self) -> bool {
        self.source.pdf.is_signed()
            || self
                .changes
                .iter()
                .any(|c| matches!(c,Change::Append(doc) if doc.pdf.is_signed()))
    }
    pub fn save_copy(
        &self,
        path: &Path,
        invalidate_signature: bool,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        self.export_copy(None, path, invalidate_signature, cancel, &mut |_, _| {})
    }
    pub fn export_copy(
        &self,
        pages: Option<&[usize]>,
        path: &Path,
        invalidate_signature: bool,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> io::Result<()> {
        if self.changes.is_empty() && pages.is_none() {
            let fresh = FileId::from_u128(uuid::Uuid::now_v7().as_u128()).map_err(invalid)?;
            return self
                .source
                .pdf
                .copy_original_with_progress(path, fresh, cancel, progress)
                .map(|_| ());
        }
        let edits = self.edits_checked(cancel)?;
        let output = if let Some(pages) = pages {
            edits.extract(pages)?
        } else {
            edits
        };
        output
            .save_copy_with_progress(path, signature(invalidate_signature), cancel, progress)
            .map(|_| ())
    }
    pub fn extract_copy(
        &self,
        pages: &[usize],
        path: &Path,
        invalidate_signature: bool,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        self.export_copy(
            Some(pages),
            path,
            invalidate_signature,
            cancel,
            &mut |_, _| {},
        )
    }
    /// Only storage is allowed to publish to the bound original after digest verification and backup.
    pub fn stage_writeback(
        &self,
        expected: [u8; 32],
        staged: impl Write,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        if expected != self.expected {
            return Err(invalid("磁盘绑定摘要已改变"));
        }
        self.edits()?
            .stage_writeback(self.source.pdf.revision(), staged, cancel)
            .map(|_| ())
    }
}
fn signature(ack: bool) -> SignaturePolicy {
    if ack {
        SignaturePolicy::InvalidateInNewCopy
    } else {
        SignaturePolicy::Preserve
    }
}

pub(super) struct History {
    source: Arc<Original>,
    changes: Vec<(u64, Change)>,
    pos: usize,
    next: u64,
    saved: u64,
    expected: [u8; 32],
    pub sheets: Vec<Sheet>,
}
fn originals(doc: &Arc<Original>) -> Vec<Sheet> {
    (0..doc.pdf.pages().len())
        .map(|index| Sheet {
            source: doc.clone(),
            index,
            turn: 0,
            marks: vec![],
        })
        .collect()
}
fn project(sheets: &mut Vec<Sheet>, c: &Change) {
    match c {
        Change::Rotate(i, delta) => {
            sheets[*i].turn = (i32::from(sheets[*i].turn) + delta).rem_euclid(360) as u16
        }
        Change::Move(from, to) => {
            let sheet = sheets.remove(*from);
            sheets.insert(*to, sheet);
        }
        Change::Delete(i) => {
            sheets.remove(*i);
        }
        Change::Highlight(i, q, color) => sheets[*i].marks.push(Mark::Highlight(q.clone(), *color)),
        Change::Note(i, p, s) => sheets[*i].marks.push(Mark::Note(*p, s.clone())),
        Change::TextLine(i, qs, c, strike) => {
            sheets[*i]
                .marks
                .push(Mark::TextLine(qs.clone(), *c, *strike))
        }
        Change::InsertBlank(i, doc) => sheets.insert(*i, originals(doc).remove(0)),
        Change::Append(doc) => sheets.extend(originals(doc)),
    }
}
impl History {
    pub fn new(source: Arc<Original>) -> Self {
        Self {
            sheets: originals(&source),
            expected: source.pdf.revision(),
            source,
            changes: vec![],
            pos: 0,
            next: 1,
            saved: 0,
        }
    }
    pub fn change(&mut self, c: Change) -> io::Result<()> {
        let mut trial = self.snapshot();
        trial.changes.push(c.clone());
        trial.edits()?; // Validate geometry, page identity, signature-independent edit and cumulative budgets.
        let revision = self.next;
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| invalid("PDF 修订已满"))?;
        self.changes.truncate(self.pos);
        self.changes.push((revision, c.clone()));
        self.pos += 1;
        project(&mut self.sheets, &c);
        Ok(())
    }
    pub fn undo(&mut self, redo: bool) -> bool {
        if redo {
            if self.pos == self.changes.len() {
                return false;
            }
            project(&mut self.sheets, &self.changes[self.pos].1);
            self.pos += 1;
        } else {
            if self.pos == 0 {
                return false;
            }
            self.pos -= 1;
            self.sheets = originals(&self.source);
            for (_, op) in &self.changes[..self.pos] {
                project(&mut self.sheets, op);
            }
        }
        true
    }
    pub fn revision(&self) -> u64 {
        self.pos.checked_sub(1).map_or(0, |i| self.changes[i].0)
    }
    pub fn dirty(&self) -> bool {
        self.revision() != self.saved
    }
    pub fn available(&self, redo: bool) -> bool {
        if redo {
            self.pos < self.changes.len()
        } else {
            self.pos > 0
        }
    }
    pub fn signed(&self) -> bool {
        self.source.pdf.is_signed()
            || self.changes[..self.pos]
                .iter()
                .any(|(_, op)| matches!(op,Change::Append(s) if s.pdf.is_signed()))
    }
    pub fn copy_only(&self) -> bool {
        self.source.pdf.is_signed()
            || self.changes[..self.pos]
                .iter()
                .any(|(_, op)| matches!(op, Change::Append(_) | Change::InsertBlank(..)))
    }
    pub fn saved(&mut self, rev: u64, digest: [u8; 32]) {
        self.saved = rev;
        self.expected = digest;
    }
    pub fn snapshot(&self) -> PdfSnapshot {
        PdfSnapshot {
            source: self.source.clone(),
            changes: self.changes[..self.pos]
                .iter()
                .map(|(_, c)| c.clone())
                .collect(),
            expected: self.expected,
        }
    }
}
