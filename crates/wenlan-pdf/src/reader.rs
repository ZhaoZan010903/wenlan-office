use crate::{PageGeometry, Rect, cancelled, invalid, preflight};
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{Arc, Condvar, Mutex, atomic::AtomicBool},
    time::Duration,
};
use wenlan_model::id::FileId;

/// Per-snapshot budgets. Pixel/cache limits are measured in pixels and bytes respectively.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_objects: usize,
    pub max_pages: usize,
    pub max_page_points: f64,
    pub max_decoded_bytes: usize,
    pub max_glyphs: usize,
    pub max_parallel_decodes: usize,
    pub max_tile_pixels: usize,
    pub max_cache_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 64 << 20,
            max_objects: 200_000,
            max_pages: 10_000,
            max_page_points: 14_400.,
            max_decoded_bytes: 128 << 20,
            max_glyphs: 500_000,
            max_parallel_decodes: 2,
            max_tile_pixels: 2_097_152,
            max_cache_bytes: 32 << 20,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageId(pub u128);
#[derive(Clone, Debug)]
pub struct PageInfo {
    pub id: PageId,
    pub geometry: PageGeometry,
    pub(crate) object: ObjectId,
}

pub struct PdfDocument {
    pub(crate) syntax: hayro_syntax::Pdf,
    pub(crate) parsed: Document,
    pub(crate) pages: Vec<PageInfo>,
    pub(crate) limits: Limits,
    snapshot: Arc<Vec<u8>>,
    file_id: FileId,
    digest: [u8; 32],
    signed: bool,
    permits: (Mutex<usize>, Condvar),
}

impl PdfDocument {
    pub fn open(source: impl Read + Seek, limits: Limits, cancel: &AtomicBool) -> io::Result<Self> {
        Self::load(source, None, limits, cancel)
    }

    pub fn open_bound(
        source: impl Read + Seek,
        file_id: FileId,
        limits: Limits,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        Self::load(source, Some(file_id), limits, cancel)
    }

    fn load(
        mut source: impl Read + Seek,
        binding: Option<FileId>,
        limits: Limits,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        cancelled(cancel)?;
        if limits.max_parallel_decodes == 0
            || !limits.max_page_points.is_finite()
            || limits.max_page_points <= 0.
        {
            return Err(invalid("invalid PDF decoding limits"));
        }
        let length = source.seek(SeekFrom::End(0))?;
        if length > limits.max_input_bytes as u64 {
            return Err(invalid("PDF input exceeds byte budget"));
        }
        source.rewind()?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(length as usize)
            .map_err(io::Error::other)?;
        let mut hash = Sha256::new();
        let mut block = [0; 32 * 1024];
        loop {
            cancelled(cancel)?;
            let n = source.read(&mut block)?;
            if n == 0 {
                break;
            }
            if buf.len().saturating_add(n) > length as usize {
                return Err(invalid("PDF source changed while reading"));
            }
            hash.update(&block[..n]);
            buf.extend_from_slice(&block[..n]);
        }
        if buf.len() != length as usize {
            return Err(invalid("incomplete PDF source"));
        }
        let digest: [u8; 32] = hash.finalize().into();
        let file_id = match binding {
            Some(id) => id,
            None => FileId::from_u128(
                u128::from_be_bytes(digest[..16].try_into().map_err(invalid)?).max(1),
            )
            .map_err(invalid)?,
        };
        preflight::envelope(&buf, &limits, cancel)?;
        let parsed = Document::load_mem_with_options(
            &buf,
            LoadOptions {
                strict: true,
                max_decompressed_size: Some(limits.max_decoded_bytes),
                ..Default::default()
            },
        )
        .map_err(invalid)?;
        if parsed.is_encrypted() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "encrypted PDF"));
        }
        let signed = preflight::objects(&parsed, &limits, cancel)?;
        let mut tree = PageTree {
            doc: &parsed,
            limits,
            cancel,
            file_id,
            seen: HashSet::new(),
            pages: Vec::new(),
        };
        let root = parsed
            .catalog()
            .and_then(|d| d.get(b"Pages"))
            .and_then(Object::as_reference)
            .map_err(invalid)?;
        tree.walk(root, None, Inherited::default(), 0)?;
        let pages = tree.pages;
        if pages.is_empty() {
            return Err(invalid("empty PDF page tree"));
        }
        let snapshot = Arc::new(buf);
        cancelled(cancel)?;
        let syntax = hayro_syntax::Pdf::new(Arc::clone(&snapshot))
            .map_err(|e| invalid(format!("PDF syntax: {e:?}")))?;
        if syntax.pages().len() != pages.len() {
            return Err(invalid("inconsistent PDF page tree in rendering view"));
        }
        cancelled(cancel)?;
        Ok(Self {
            syntax,
            parsed,
            pages,
            limits,
            snapshot,
            digest,
            file_id,
            signed,
            permits: (Mutex::new(0), Condvar::new()),
        })
    }

    pub fn page(&self, index: usize) -> io::Result<&PageInfo> {
        self.pages
            .get(index)
            .ok_or_else(|| invalid("PDF page index out of range"))
    }
    pub fn pages(&self) -> &[PageInfo] {
        &self.pages
    }
    pub fn file_id(&self) -> FileId {
        self.file_id
    }
    pub fn revision(&self) -> [u8; 32] {
        self.digest
    }
    /// Metadata suitable for the file library. The immutable PDF bytes stay on disk.
    pub fn metadata(
        &self,
        path: impl Into<String>,
        modified_unix_ms: Option<i64>,
    ) -> io::Result<wenlan_model::files::FileMetadata> {
        use wenlan_model::{
            Validate,
            files::{DiskRevision, FileFormat, FileMetadata, FormatDetails, PdfInfo},
        };
        let metadata = FileMetadata {
            id: self.file_id,
            path: path.into(),
            format: FileFormat::Pdf,
            observed: Some(DiskRevision {
                sha256: self.digest,
                byte_length: self.snapshot.len() as u64,
                modified_unix_ms,
            }),
            details: FormatDetails::Pdf(PdfInfo {
                pages: Some(self.pages.len().try_into().map_err(invalid)?),
                encrypted: false,
            }),
        };
        metadata.validate().map_err(invalid)?;
        Ok(metadata)
    }
    pub fn is_signed(&self) -> bool {
        self.signed
    }
    pub(crate) fn snapshot_len(&self) -> usize {
        self.snapshot.len()
    }

    /// Save the immutable original as an exclusive, separately bound file-center copy.
    /// Reading/annotating the in-memory snapshot never writes to its source.
    pub fn copy_original(
        &self,
        destination: &Path,
        new_id: FileId,
        cancel: &AtomicBool,
    ) -> io::Result<FileId> {
        self.copy_original_with_progress(destination, new_id, cancel, &mut |_, _| {})
    }
    pub fn copy_original_with_progress(
        &self,
        destination: &Path,
        new_id: FileId,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> io::Result<FileId> {
        if new_id == self.file_id {
            return Err(invalid("a PDF copy needs its own file identity"));
        }
        cancelled(cancel)?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut stage = tempfile::NamedTempFile::new_in(parent)?;
        let mut written = 0;
        for chunk in self.snapshot.chunks(32 * 1024) {
            cancelled(cancel)?;
            stage.write_all(chunk)?;
            written += chunk.len();
            progress(written, self.snapshot.len());
        }
        stage.as_file().sync_all()?;
        cancelled(cancel)?;
        stage.persist_noclobber(destination).map_err(|e| e.error)?;
        Ok(new_id)
    }

    pub(crate) fn acquire_decode(&self, cancel: &AtomicBool) -> io::Result<Permit<'_>> {
        let (lock, wake) = &self.permits;
        let mut count = lock
            .lock()
            .map_err(|_| io::Error::other("PDF decoder lock poisoned"))?;
        loop {
            cancelled(cancel)?;
            if *count < self.limits.max_parallel_decodes {
                *count += 1;
                return Ok(Permit(self));
            }
            count = wake
                .wait_timeout(count, Duration::from_millis(20))
                .map_err(|_| io::Error::other("PDF decoder lock poisoned"))?
                .0;
        }
    }
}

pub(crate) struct Permit<'a>(&'a PdfDocument);
#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;
    use std::{
        io::Cursor,
        sync::{Barrier, atomic::Ordering},
        thread,
    };

    #[test]
    fn a_waiting_decoder_can_cancel_and_permits_are_reusable() -> io::Result<()> {
        let cancel = AtomicBool::new(false);
        let mut d = Document::with_version("1.7");
        let root = d.new_object_id();
        let page=d.add_object(dictionary!{"Type"=>"Page","Parent"=>root,"MediaBox"=>vec![0.into(),0.into(),50.into(),50.into()]});
        d.objects.insert(
            root,
            dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
        );
        let catalog = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
        d.trailer.set("Root", catalog);
        let mut bytes = vec![];
        d.save_to(&mut bytes)?;
        let pdf = PdfDocument::open(
            Cursor::new(bytes),
            Limits {
                max_parallel_decodes: 1,
                ..Limits::default()
            },
            &cancel,
        )?;
        let active = pdf.acquire_decode(&cancel)?;
        let meeting = Barrier::new(2);
        thread::scope(|scope| {
            let waiter = scope.spawn(|| {
                meeting.wait();
                pdf.acquire_decode(&cancel).err().map(|e| e.kind())
            });
            meeting.wait();
            cancel.store(true, Ordering::Release);
            assert_eq!(waiter.join().unwrap(), Some(io::ErrorKind::Interrupted));
        });
        drop(active);
        cancel.store(false, Ordering::Release);
        let _reused = pdf.acquire_decode(&cancel)?;
        Ok(())
    }
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let (lock, wake) = &self.0.permits;
        let mut count = lock.lock().unwrap_or_else(|err| err.into_inner());
        *count -= 1;
        wake.notify_one();
    }
}

#[derive(Clone, Copy, Default)]
struct Inherited {
    media: Option<Rect>,
    crop: Option<Rect>,
    rotation: i64,
}
struct PageTree<'a> {
    doc: &'a Document,
    limits: Limits,
    cancel: &'a AtomicBool,
    file_id: FileId,
    seen: HashSet<ObjectId>,
    pages: Vec<PageInfo>,
}
impl PageTree<'_> {
    fn walk(
        &mut self,
        id: ObjectId,
        parent: Option<ObjectId>,
        mut state: Inherited,
        depth: usize,
    ) -> io::Result<usize> {
        cancelled(self.cancel)?;
        if depth > 64 || !self.seen.insert(id) {
            return Err(invalid("cyclic, shared or too deep PDF page tree"));
        }
        let doc = self.doc;
        let d = doc.get_dictionary(id).map_err(invalid)?;
        if let Some(parent) = parent
            && d.get(b"Parent").and_then(Object::as_reference).ok() != Some(parent)
        {
            return Err(invalid("inconsistent PDF page parent"));
        }
        if let Some(value) = self.entry(d, b"MediaBox")? {
            state.media = Some(self.rect(value)?);
        }
        if let Some(value) = self.entry(d, b"CropBox")? {
            state.crop = Some(self.rect(value)?);
        }
        if let Some(value) = self.entry(d, b"Rotate")? {
            state.rotation = value.as_i64().map_err(invalid)?;
        }
        if let Some(value) = self.entry(d, b"Resources")? {
            value.as_dict().map_err(invalid)?;
        }
        match d.get(b"Type").and_then(Object::as_name).map_err(invalid)? {
            b"Pages" => {
                let kids = doc
                    .dereference(d.get(b"Kids").map_err(invalid)?)
                    .map_err(invalid)?
                    .1
                    .as_array()
                    .map_err(invalid)?;
                let mut count = 0;
                for kid in kids {
                    count += self.walk(
                        kid.as_reference().map_err(invalid)?,
                        Some(id),
                        state,
                        depth + 1,
                    )?;
                }
                if self.entry(d, b"Count")?.and_then(|v| v.as_i64().ok()) != Some(count as i64) {
                    return Err(invalid("incorrect PDF page count"));
                }
                Ok(count)
            }
            b"Page" => {
                if self.pages.len() >= self.limits.max_pages {
                    return Err(invalid("PDF exceeds page count budget"));
                }
                let media = state.media.ok_or_else(|| invalid("missing PDF MediaBox"))?;
                let crop = state.crop.unwrap_or(media);
                let user_unit = self
                    .entry(d, b"UserUnit")?
                    .map(|v| v.as_float().map(f64::from).map_err(invalid))
                    .transpose()?
                    .unwrap_or(1.);
                if state.rotation % 90 != 0
                    || !(0.0..=75_000.).contains(&user_unit)
                    || user_unit == 0.
                    || media.width.max(media.height) * user_unit > self.limits.max_page_points
                    || crop.x.max(media.x) >= (crop.x + crop.width).min(media.x + media.width)
                    || crop.y.max(media.y) >= (crop.y + crop.height).min(media.y + media.height)
                {
                    return Err(invalid(
                        "invalid rotation, viewport or PDF page size exceeds budget",
                    ));
                }
                // Hayro 0.9 reads page rectangle coordinates through f32. Retain
                // the original integer geometry and diagnose a page whose physical
                // origin cannot resolve adjacent points at a one-pixel-per-pt viewport.
                for bounds in [media, crop] {
                    for v in [
                        bounds.x,
                        bounds.y,
                        bounds.x + bounds.width,
                        bounds.y + bounds.height,
                    ] {
                        let f = v.abs() as f32;
                        if f64::from(f.next_up() - f) * user_unit > 1.0 {
                            return Err(io::Error::new(
                                io::ErrorKind::Unsupported,
                                "PDF page origin exceeds renderer coordinate precision",
                            ));
                        }
                    }
                }
                let mut key = Sha256::new();
                key.update(self.file_id.to_bytes());
                key.update(id.0.to_be_bytes());
                key.update(id.1.to_be_bytes());
                let page_id = PageId(u128::from_be_bytes(
                    key.finalize()[..16].try_into().map_err(invalid)?,
                ));
                self.pages.push(PageInfo {
                    id: page_id,
                    object: id,
                    geometry: PageGeometry {
                        media,
                        crop,
                        rotation: state.rotation.rem_euclid(360) as u16,
                        user_unit,
                    },
                });
                Ok(1)
            }
            _ => Err(invalid("invalid PDF page tree node type")),
        }
    }
    fn entry<'a>(&'a self, d: &'a Dictionary, key: &[u8]) -> io::Result<Option<&'a Object>> {
        if !d.has(key) {
            return Ok(None);
        }
        let v = d.get(key).map_err(invalid)?;
        Ok(Some(self.doc.dereference(v).map_err(invalid)?.1))
    }
    fn rect(&self, v: &Object) -> io::Result<Rect> {
        let a = v.as_array().map_err(invalid)?;
        let [left, bottom, right, top] = a.as_slice() else {
            return Err(invalid("invalid PDF page box"));
        };
        let num = |v: &Object| -> io::Result<f64> {
            match self.doc.dereference(v).map_err(invalid)?.1 {
                Object::Integer(v) if f64::from(*v as f32) != *v as f64 => Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "PDF box integer exceeds renderer coordinate precision",
                )),
                Object::Integer(v) => Ok(*v as f64),
                Object::Real(v) => Ok(f64::from(*v)),
                _ => Err(invalid("PDF page box coordinate must be numeric")),
            }
        };
        let (x1, y1, x2, y2) = (num(left)?, num(bottom)?, num(right)?, num(top)?);
        let r = Rect {
            x: x1.min(x2),
            y: y1.min(y2),
            width: (x2 - x1).abs(),
            height: (y2 - y1).abs(),
        };
        if ![r.x, r.y, r.width, r.height]
            .into_iter()
            .all(f64::is_finite)
            || r.width == 0.
            || r.height == 0.
        {
            return Err(invalid("invalid PDF page box"));
        }
        Ok(r)
    }
}
