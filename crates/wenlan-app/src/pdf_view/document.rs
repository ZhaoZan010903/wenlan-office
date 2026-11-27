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
    Note(usize, Point, String),
    Append(Arc<Original>),
}
#[derive(Clone)]
pub(super) enum Mark {
    Highlight(Arc<[Quad]>, Rgba),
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
    pub fn id(&self) -> PageId {
        self.source.pdf.pages()[self.index].id
    }
}
#[derive(Clone)]
pub struct PdfSnapshot {
    source: Arc<Original>,
    changes: Vec<Change>,
    pub(super) expected: [u8; 32],
}
impl PdfSnapshot {
    fn edits(&self) -> io::Result<PageEdits<'_>> {
        let mut edits = self.source.pdf.edit_pages();
        for op in &self.changes {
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
                Change::Append(doc) => edits.append(&doc.pdf)?,
            }
        }
        Ok(edits)
    }
    pub fn copy_only(&self) -> bool {
        self.source.pdf.is_signed() || self.changes.iter().any(|c| matches!(c, Change::Append(_)))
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
        if self.changes.is_empty() {
            let fresh = FileId::from_u128(uuid::Uuid::now_v7().as_u128()).map_err(invalid)?;
            return self
                .source
                .pdf
                .copy_original(path, fresh, cancel)
                .map(|_| ());
        }
        self.edits()?
            .save_copy(path, signature(invalidate_signature), cancel)
            .map(|_| ())
    }
    pub fn extract_copy(
        &self,
        pages: &[usize],
        path: &Path,
        invalidate_signature: bool,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        self.edits()?
            .extract(pages)?
            .save_copy(path, signature(invalidate_signature), cancel)
            .map(|_| ())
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
                .any(|(_, op)| matches!(op, Change::Append(_)))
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
