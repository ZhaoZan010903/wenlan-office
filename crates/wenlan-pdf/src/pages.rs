//! Page edits are a local transaction over immutable input revisions. Physical
//! replacement, backup and external-modification checking belong to storage.
mod assemble;
mod destinations;
use crate::{
    PageId, PdfDocument, Point, Quad, Rect,
    annotations::{self, Annotation},
    cancelled, invalid,
};
use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{self, Read, Seek, Write},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};
use wenlan_model::drawing::Rgba;
use wenlan_model::id::FileId;

pub fn blank_page(width: f64, height: f64) -> io::Result<Vec<u8>> {
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return Err(invalid("invalid blank page dimensions"));
    }
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let page=doc.add_object(dictionary!{"Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),width.into(),height.into()],"Resources"=>Dictionary::new()});
    doc.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>vec![Object::Reference(page)],"Count"=>1}.into(),
    );
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    doc.trailer.set("Root", root);
    let mut bytes = vec![];
    doc.save_to(&mut bytes)?;
    Ok(bytes)
}

/// Provenance at a zero-based output ordinal. Source ordinals refer to the
/// immutable source revision even after further edits to the selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageOrigin {
    pub output_index: usize,
    pub source_index: usize,
    pub source_file: FileId,
    pub source_page: PageId,
    pub source_revision: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageBinding {
    pub origin: PageOrigin,
    pub output_file: FileId,
    pub output_page: PageId,
}

/// The digest covers exactly the bytes sent to the staging sink or copy.
#[derive(Debug)]
pub struct EditReceipt {
    pub revision: [u8; 32],
    pub origins: Vec<PageOrigin>,
    pub invalidated_signatures: bool,
}
impl EditReceipt {
    pub fn bind(&self, reopened: &PdfDocument) -> io::Result<Vec<PageBinding>> {
        if reopened.revision() != self.revision || reopened.pages.len() != self.origins.len() {
            return Err(invalid("output revision does not match PDF edit receipt"));
        }
        Ok(self
            .origins
            .iter()
            .zip(reopened.pages())
            .map(|(&origin, page)| PageBinding {
                origin,
                output_file: reopened.file_id(),
                output_page: page.id,
            })
            .collect())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignaturePolicy {
    Preserve,
    /// The caller has disclosed loss of signature validity. Only an independent
    /// output may be published; signed widgets and certification references are removed.
    InvalidateInNewCopy,
}
#[derive(Clone)]
struct Slot {
    source: usize,
    page: usize,
    turn: i32,
    additions: Vec<Arc<Annotation>>,
    annotation_bytes: usize,
}
pub struct PageEdits<'a> {
    sources: Vec<&'a PdfDocument>,
    slots: Vec<Slot>,
    copy_required: bool,
    annotation_bytes: usize,
}
impl PdfDocument {
    pub fn edit_pages(&self) -> PageEdits<'_> {
        PageEdits {
            sources: vec![self],
            slots: (0..self.pages.len())
                .map(|page| Slot {
                    source: 0,
                    page,
                    turn: 0,
                    additions: vec![],
                    annotation_bytes: 0,
                })
                .collect(),
            copy_required: false,
            annotation_bytes: 0,
        }
    }
}
/// Parse a one-based page selection into zero-based indices in requested order.
pub fn parse_page_range(input: &str, page_count: usize) -> io::Result<Vec<usize>> {
    let normalized = input.replace('、', ",").replace('–', "-");
    let mut selected = BTreeSet::new();
    let mut result = Vec::new();
    for part in normalized.split(',') {
        let parse = |s: &str| -> io::Result<usize> {
            let s = s.trim();
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid("expected a one-based page number"));
            }
            let n = s.parse::<usize>().map_err(invalid)?;
            if n == 0 || n > page_count {
                return Err(invalid("page number outside document"));
            }
            Ok(n - 1)
        };
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (parse(a)?, parse(b)?),
            None => {
                let a = parse(part)?;
                (a, a)
            }
        };
        if a > b {
            return Err(invalid("page range must be ascending"));
        }
        for n in a..=b {
            if !selected.insert(n) {
                return Err(invalid("duplicate selected page"));
            }
            result.push(n);
        }
    }
    Ok(result)
}
fn indices(order: &[usize], len: usize) -> io::Result<BTreeSet<usize>> {
    if order.is_empty() || order.len() > len {
        return Err(invalid("invalid page selection"));
    }
    let set: BTreeSet<_> = order.iter().copied().collect();
    if set.len() != order.len() || set.last().is_some_and(|i| *i >= len) {
        return Err(invalid("duplicate or out-of-range page selection"));
    }
    Ok(set)
}
impl<'a> PageEdits<'a> {
    pub fn origins(&self) -> impl Iterator<Item = PageOrigin> + '_ {
        self.slots.iter().enumerate().map(|(output_index, slot)| {
            let src = self.sources[slot.source];
            PageOrigin {
                output_index,
                source_index: slot.page,
                source_file: src.file_id(),
                source_page: src.pages[slot.page].id,
                source_revision: src.revision(),
            }
        })
    }
    pub fn len(&self) -> usize {
        self.slots.len()
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    pub fn reorder(&mut self, order: &[usize]) -> io::Result<()> {
        if order.len() != self.len() {
            return Err(invalid("reordering requires a full page permutation"));
        }
        indices(order, self.len())?;
        self.slots = order.iter().map(|i| self.slots[*i].clone()).collect();
        Ok(())
    }
    pub fn remove(&mut self, pages: &[usize]) -> io::Result<()> {
        let remove = indices(pages, self.len())?;
        if remove.len() == self.len() {
            return Err(invalid("cannot remove every page"));
        }
        let mut n = 0;
        self.slots.retain(|_| {
            n += 1;
            !remove.contains(&(n - 1))
        });
        self.annotation_bytes = self.slots.iter().map(|p| p.annotation_bytes).sum();
        Ok(())
    }
    pub fn extract(&self, pages: &[usize]) -> io::Result<Self> {
        indices(pages, self.len())?;
        Ok(Self {
            sources: self.sources.clone(),
            slots: pages.iter().map(|i| self.slots[*i].clone()).collect(),
            copy_required: true,
            annotation_bytes: pages.iter().map(|i| self.slots[*i].annotation_bytes).sum(),
        })
    }
    pub fn append(&mut self, source: &'a PdfDocument) -> io::Result<()> {
        if self.len().saturating_add(source.pages.len()) > self.sources[0].limits.max_pages
            || self
                .sources
                .iter()
                .map(|s| s.parsed.objects.len())
                .try_fold(source.parsed.objects.len(), usize::checked_add)
                .is_none_or(|n| n > self.sources[0].limits.max_objects)
            || self
                .sources
                .iter()
                .map(|s| s.snapshot_len())
                .try_fold(source.snapshot_len(), usize::checked_add)
                .is_none_or(|n| n > self.sources[0].limits.max_input_bytes)
        {
            return Err(invalid("merged source count exceeds configured PDF budget"));
        }
        let next = self.sources.len();
        self.sources.push(source);
        self.slots.extend((0..source.pages.len()).map(|page| Slot {
            source: next,
            page,
            turn: 0,
            additions: vec![],
            annotation_bytes: 0,
        }));
        self.copy_required = true;
        Ok(())
    }
    pub fn rotate(&mut self, pages: &[usize], clockwise_degrees: i32) -> io::Result<()> {
        if clockwise_degrees % 90 != 0 {
            return Err(invalid("rotation must be a multiple of 90 degrees"));
        }
        indices(pages, self.len())?;
        for p in pages {
            self.slots[*p].turn = (self.slots[*p].turn + clockwise_degrees.rem_euclid(360)) % 360;
        }
        Ok(())
    }
    pub fn add_highlight(&mut self, page: usize, quads: &[Quad], color: Rgba) -> io::Result<()> {
        if quads.len() > 65536 {
            return Err(invalid("too many highlight quads"));
        }
        self.add(
            page,
            Annotation::Highlight {
                quads: quads.to_vec(),
                color,
            },
        )
    }
    pub fn add_text_line(
        &mut self,
        page: usize,
        quads: &[Quad],
        color: Rgba,
        strike: bool,
    ) -> io::Result<()> {
        if quads.len() > 65536 {
            return Err(invalid("too many annotation quads"));
        }
        self.add(
            page,
            Annotation::TextLine {
                quads: quads.to_vec(),
                color,
                strike,
            },
        )
    }
    pub fn add_note(&mut self, page: usize, point: Point, contents: &str) -> io::Result<()> {
        if contents.len() > 1 << 20 {
            return Err(invalid("note exceeds PDF budget"));
        }
        self.add(
            page,
            Annotation::Note {
                rect: Rect {
                    x: point.x,
                    y: point.y,
                    width: 18.,
                    height: 18.,
                },
                contents: contents.into(),
            },
        )
    }
    fn add(&mut self, page: usize, item: Annotation) -> io::Result<()> {
        annotations::validate(&item)?;
        let target = self
            .slots
            .get_mut(page)
            .ok_or_else(|| invalid("annotation page outside selection"))?;
        if target.additions.len() >= self.sources[0].limits.max_objects / 2 {
            return Err(invalid("too many page annotations"));
        }
        // Include the appearance stream and serialized coordinates in the edit budget.
        let bytes = match &item {
            Annotation::Note { contents, .. } => 512 + contents.len() * 4,
            Annotation::Highlight { quads, .. } | Annotation::TextLine { quads, .. } => {
                512 + quads.len() * 256
            }
        };
        let total = self
            .annotation_bytes
            .checked_add(bytes)
            .filter(|&v| v <= self.sources[0].limits.max_decoded_bytes)
            .ok_or_else(|| invalid("pending annotations exceed PDF budget"))?;
        target.annotation_bytes += bytes;
        self.annotation_bytes = total;
        target.additions.push(Arc::new(item));
        Ok(())
    }
    fn render(
        &self,
        policy: SignaturePolicy,
        cancel: &AtomicBool,
        writer: &mut impl Write,
        progress: &mut dyn FnMut(usize, usize),
    ) -> io::Result<EditReceipt> {
        cancelled(cancel)?;
        if self.sources.iter().any(|s| s.is_signed())
            && policy != SignaturePolicy::InvalidateInNewCopy
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "signed PDF requires explicit signature invalidation in a new copy",
            ));
        }
        let mut doc = assemble::build(self, cancel, progress)?;
        let mut limited = BoundedOutput {
            inner: writer,
            left: self.sources[0].limits.max_input_bytes,
            cancel,
            hash: Sha256::new(),
        };
        let encoded = doc.save_to(&mut limited);
        cancelled(cancel)?;
        encoded?;
        Ok(EditReceipt {
            revision: limited.hash.finalize().into(),
            origins: self.origins().collect(),
            invalidated_signatures: self.sources.iter().any(|s| s.is_signed()),
        })
    }
    /// Never replaces an existing path. Data and cancellation checks complete
    /// before the new directory entry is published.
    pub fn save_copy(
        &self,
        destination: impl AsRef<Path>,
        policy: SignaturePolicy,
        cancel: &AtomicBool,
    ) -> io::Result<EditReceipt> {
        self.save_copy_with_progress(destination, policy, cancel, &mut |_, _| {})
    }
    /// Reports completed output pages and a final publication step. Callbacks can also request cancellation.
    pub fn save_copy_with_progress(
        &self,
        destination: impl AsRef<Path>,
        policy: SignaturePolicy,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> io::Result<EditReceipt> {
        let path = destination.as_ref();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        let receipt = self.render(policy, cancel, temp.as_file_mut(), progress)?;
        temp.as_file().sync_all()?;
        cancelled(cancel)?;
        temp.persist_noclobber(path).map_err(|e| e.error)?;
        progress(self.len() + 1, self.len() + 1);
        Ok(receipt)
    }
    /// Serialize a single-source edit into storage's write-intent staging sink.
    /// Storage must compare the external disk digest with expected again when committing.
    pub fn stage_writeback(
        &self,
        expected: [u8; 32],
        mut staged: impl Write,
        cancel: &AtomicBool,
    ) -> io::Result<EditReceipt> {
        if self.copy_required || self.sources.len() != 1 || self.sources[0].is_signed() {
            return Err(invalid("this edit requires an independent output file"));
        }
        if self.sources[0].revision() != expected {
            return Err(invalid("stale source PDF revision"));
        }
        let mut file = tempfile::tempfile()?;
        let receipt = self.render(SignaturePolicy::Preserve, cancel, &mut file, &mut |_, _| {})?;
        file.rewind()?;
        let mut buffer = [0u8; 32 * 1024];
        loop {
            cancelled(cancel)?;
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            staged.write_all(&buffer[..count])?;
        }
        Ok(receipt)
    }
}
struct BoundedOutput<'a, W> {
    inner: &'a mut W,
    left: usize,
    cancel: &'a AtomicBool,
    hash: Sha256,
}
impl<W: Write> Write for BoundedOutput<'_, W> {
    fn write(&mut self, v: &[u8]) -> io::Result<usize> {
        // std::io::Write::write_all retries Interrupted indefinitely. Stop the
        // serializer with a terminal error; render translates our flag back to Interrupted.
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(io::Error::other("PDF serialization cancelled"));
        }
        if v.len() > self.left {
            return Err(invalid("serialized PDF exceeds output budget"));
        }
        let n = self.inner.write(v)?;
        self.hash.update(&v[..n]);
        self.left -= n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
fn dict<'a>(doc: &'a Document, o: &'a Object) -> io::Result<&'a Dictionary> {
    doc.dereference(o)
        .and_then(|(_, o)| o.as_dict())
        .map_err(invalid)
}
fn arr<'a>(d: &'a Document, o: &'a Object) -> io::Result<&'a Vec<Object>> {
    d.dereference(o)
        .and_then(|(_, o)| o.as_array())
        .map_err(invalid)
}
fn ref_id(o: &Object) -> io::Result<ObjectId> {
    o.as_reference().map_err(invalid)
}
#[cfg(test)]
mod cancellation_tests {
    use super::*;
    #[test]
    fn cancelled_serialization_does_not_ask_write_all_to_retry() {
        let cancel = AtomicBool::new(false);
        let mut bytes = Vec::new();
        let mut writer = BoundedOutput {
            inner: &mut bytes,
            left: 100,
            cancel: &cancel,
            hash: Sha256::new(),
        };
        writer.write_all(b"prefix").unwrap();
        cancel.store(true, std::sync::atomic::Ordering::Release);
        assert_ne!(
            writer.write(b"tail").unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(bytes, b"prefix");
    }
}
