//! Each generated one-page PDF owns its font subsets. Only its reachable objects are
//! live while copying; content and subset streams go straight to the staging file.
//! The cross-reference offsets use a separate anonymous temporary file.

use super::{Bookmark, ExportOptions, FontBook, Page, guard, invalid, render};
use lopdf::{Dictionary, Document, Object, ObjectId, Writer, dictionary, text_string};
use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    sync::atomic::{AtomicBool, AtomicU64},
};

const CATALOG: u32 = 1;
const PAGES: u32 = 2;

/// Read dimensions before constructing a Krilla image. Charge both the decoded raster
/// and a second working raster; a small compressed stream can describe a huge canvas.
pub(super) fn image_work_bytes(data: &[u8]) -> io::Result<usize> {
    let (w, h, pixel_bytes) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let header = data
            .get(8..29)
            .ok_or_else(|| invalid("truncated PNG IHDR"))?;
        if header[..8] != *b"\0\0\0\rIHDR" {
            return Err(invalid("missing PNG IHDR"));
        }
        let w = u32::from_be_bytes(header[8..12].try_into().map_err(invalid)?);
        let h = u32::from_be_bytes(header[12..16].try_into().map_err(invalid)?);
        (w, h, if header[16] == 16 { 8usize } else { 4usize })
    } else if data.starts_with(b"\xff\xd8") {
        let mut i = 2;
        let dims = loop {
            if data.get(i) != Some(&0xff) {
                return Err(invalid("invalid JPEG marker"));
            }
            while data.get(i) == Some(&0xff) {
                i += 1
            }
            let m = *data
                .get(i)
                .ok_or_else(|| invalid("truncated JPEG marker"))?;
            i += 1;
            if m == 0xd9 || m == 0xda {
                return Err(invalid("JPEG lacks frame dimensions"));
            }
            if matches!(m, 0x01 | 0xd0..=0xd7) {
                continue;
            }
            let bytes = data
                .get(i..i + 2)
                .ok_or_else(|| invalid("truncated JPEG segment"))?;
            let n = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
            if n < 2 {
                return Err(invalid("invalid JPEG segment length"));
            }
            let segment = data
                .get(i..i + n)
                .ok_or_else(|| invalid("truncated JPEG segment"))?;
            if matches!(m,0xc0..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf) {
                if segment.len() < 7 {
                    return Err(invalid("truncated JPEG frame"));
                }
                let h = u16::from_be_bytes([segment[3], segment[4]]);
                let w = u16::from_be_bytes([segment[5], segment[6]]);
                break (u32::from(w), u32::from(h), 4usize);
            }
            i += n;
        };
        dims
    } else {
        return Err(invalid("unsupported embedded image encoding"));
    };
    if w == 0 || h == 0 {
        return Err(invalid("empty image dimensions"));
    }
    Ok((w as usize)
        .saturating_mul(h as usize)
        .saturating_mul(2 * pixel_bytes)
        .saturating_add(data.len()))
}
fn reference(id: u32) -> Object {
    Object::Reference((id, 0))
}
fn ordinal(n: usize) -> io::Result<u32> {
    u32::try_from(n).map_err(invalid)
}
fn add_id(a: u32, b: u32) -> io::Result<u32> {
    a.checked_add(b)
        .ok_or_else(|| invalid("PDF object number exhausted"))
}

struct Counted<W> {
    inner: W,
    position: u64,
}
impl<W: Write> Write for Counted<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(b)?;
        self.position += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct Objects<'a> {
    output: Counted<BufWriter<&'a mut File>>,
    offsets: File,
    next: u32,
}
impl<'a> Objects<'a> {
    fn new(file: &'a mut File, next: u32) -> io::Result<Self> {
        file.rewind()?;
        file.set_len(0)?;
        let mut output = Counted {
            inner: BufWriter::new(file),
            position: 0,
        };
        output.write_all(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n")?;
        Ok(Self {
            output,
            offsets: tempfile::tempfile()?,
            next,
        })
    }
    fn reserve(&mut self) -> io::Result<u32> {
        let id = self.next;
        self.next = add_id(id, 1)?;
        Ok(id)
    }
    fn record(&mut self, id: u32, value: &Object) -> io::Result<()> {
        self.offsets.seek(SeekFrom::Start(u64::from(id) * 8))?;
        self.offsets
            .write_all(&self.output.position.to_be_bytes())?;
        writeln!(self.output, "{id} 0 obj")?;
        Writer::write_object(&mut self.output, value)?;
        self.output.write_all(b"\nendobj\n")
    }
    fn finish(mut self, mut current: impl FnMut() -> io::Result<()>) -> io::Result<()> {
        let start = self.output.position;
        writeln!(self.output, "xref\n0 {}\n0000000000 65535 f ", self.next)?;
        self.offsets.seek(SeekFrom::Start(8))?;
        let mut offsets = BufReader::new(self.offsets);
        for id in 1..self.next {
            if id % 512 == 0 {
                current()?
            }
            let mut buf = [0; 8];
            offsets.read_exact(&mut buf)?;
            let pos = u64::from_be_bytes(buf);
            if pos == 0 || pos > 9_999_999_999 {
                return Err(invalid(
                    "missing object offset or PDF exceeds classic xref limit",
                ));
            }
            writeln!(self.output, "{pos:010} 00000 n ")?;
        }
        writeln!(
            self.output,
            "trailer\n<< /Size {} /Root {CATALOG} 0 R >>\nstartxref\n{start}\n%%EOF",
            self.next
        )?;
        self.output.flush()?;
        current()
    }
}

fn inherit(doc: &Document, page: &mut Dictionary) -> io::Result<()> {
    let mut parent = page.remove(b"Parent");
    let mut seen = std::collections::HashSet::new();
    while let Some(obj) = parent {
        let id = obj.as_reference().map_err(invalid)?;
        if !seen.insert(id) {
            return Err(invalid("cyclic generated page tree"));
        }
        let ancestor = doc.get_dictionary(id).map_err(invalid)?;
        for key in [b"Resources".as_slice(), b"MediaBox", b"CropBox", b"Rotate"] {
            if !page.has(key)
                && let Ok(v) = ancestor.get(key)
            {
                page.set(key, v.clone())
            }
        }
        parent = ancestor.get(b"Parent").ok().cloned();
    }
    Ok(())
}

fn remap(
    value: &mut Object,
    map: &mut HashMap<ObjectId, u32>,
    pending: &mut VecDeque<ObjectId>,
    objects: &mut Objects<'_>,
) -> io::Result<()> {
    match value {
        Object::Reference(old) => {
            let new = if let Some(v) = map.get(old) {
                *v
            } else {
                let id = objects.reserve()?;
                map.insert(*old, id);
                pending.push_back(*old);
                id
            };
            *value = reference(new);
        }
        Object::Array(values) => {
            for v in values {
                remap(v, map, pending, objects)?;
            }
        }
        Object::Dictionary(d) => {
            for (_, v) in d.iter_mut() {
                remap(v, map, pending, objects)?;
            }
        }
        Object::Stream(s) => {
            for (_, v) in s.dict.iter_mut() {
                remap(v, map, pending, objects)?;
            }
        }
        _ => {}
    }
    Ok(())
}

// An indirect reference is assigned exactly once even when annotations or resources
// share links or reference their own page. The stale single-page Pages tree is cut.
fn import(
    doc: &mut Document,
    id: u32,
    objects: &mut Objects<'_>,
    mut current: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let old = doc
        .page_iter()
        .next()
        .ok_or_else(|| invalid("renderer returned a PDF without a page"))?;
    let mut map = HashMap::from([(old, id)]);
    let mut queue = VecDeque::from([old]);
    while let Some(key) = queue.pop_front() {
        current()?;
        let mut value = doc
            .objects
            .remove(&key)
            .ok_or_else(|| invalid("unresolved generated PDF resource"))?;
        if key == old {
            inherit(doc, value.as_dict_mut().map_err(invalid)?)?;
        }
        remap(&mut value, &mut map, &mut queue, objects)?;
        if key == old {
            value
                .as_dict_mut()
                .map_err(invalid)?
                .set("Parent", reference(PAGES));
        }
        objects.record(map[&key], &value)?;
    }
    Ok(())
}

pub(super) fn write(
    out: &mut File,
    pages: &[Page],
    fonts: &FontBook,
    marks: &[Bookmark],
    o: &ExportOptions,
    revision: &AtomicU64,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let current = || guard(o, revision, cancel);
    current()?;
    let page_base = 3;
    let page_end = add_id(page_base, ordinal(pages.len())?)?;
    let outline = page_end;
    let mark_base = add_id(outline, 1)?;
    let next = if marks.is_empty() {
        page_end
    } else {
        add_id(mark_base, ordinal(marks.len())?)?
    };
    let mut objects = Objects::new(out, next)?;
    let mut catalog = dictionary! {"Type"=>"Catalog","Pages"=>reference(PAGES)};
    if !marks.is_empty() {
        catalog.set("Outlines", reference(outline));
    }
    objects.record(CATALOG, &Object::Dictionary(catalog))?;
    let kids = (page_base..page_end).map(reference).collect();
    objects.record(PAGES,&Object::Dictionary(dictionary!{"Type"=>"Pages","Count"=>i64::from(page_end-page_base),"Kids"=>Object::Array(kids)}))?;
    if !marks.is_empty() {
        objects.record(outline,&Object::Dictionary(dictionary!{"Type"=>"Outlines","First"=>reference(mark_base),"Last"=>reference(next-1),"Count"=>i64::from(next-mark_base)}))?;
    }
    for (i, m) in marks.iter().enumerate() {
        current()?;
        let p = pages
            .get(m.page)
            .ok_or_else(|| invalid("outline destination out of range"))?;
        let id = add_id(mark_base, ordinal(i)?)?;
        let dest = Object::Array(vec![
            reference(add_id(page_base, ordinal(m.page)?)?),
            Object::Name(b"XYZ".to_vec()),
            Object::Real(m.x as f32),
            Object::Real((p.display.page.height - m.y) as f32),
            Object::Null,
        ]);
        let mut item =
            dictionary! {"Title"=>text_string(&m.title),"Parent"=>reference(outline),"Dest"=>dest};
        if i > 0 {
            item.set("Prev", reference(id - 1))
        }
        if i + 1 < marks.len() {
            item.set("Next", reference(id + 1))
        }
        objects.record(id, &Object::Dictionary(item))?;
    }
    for (i, p) in pages.iter().enumerate() {
        current()?;
        let one = std::slice::from_ref(p);
        let bytes = render(one, fonts, &[], o, revision, cancel)?;
        if bytes.len() > o.max_page_bytes {
            return Err(invalid("serialized page exceeds export budget"));
        }
        let mut single = Document::load_mem(&bytes).map_err(invalid)?;
        drop(bytes);
        import(
            &mut single,
            add_id(page_base, ordinal(i)?)?,
            &mut objects,
            current,
        )?;
    }
    objects.finish(current)
}
