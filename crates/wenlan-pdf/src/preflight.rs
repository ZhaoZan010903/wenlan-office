//! Admission checks before the object loader and before lazy renderer decoders.
mod content;
mod image;
use crate::{Limits, cancelled, invalid};
use flate2::read::ZlibDecoder;
use lopdf::{Dictionary, Document, Object, Stream};
use std::{
    io::{self, Read},
    sync::atomic::AtomicBool,
};

fn delimiter(b: u8) -> bool {
    b.is_ascii_whitespace() || b == 0 || b"()<>[]{}/%".contains(&b)
}
fn unsupported(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, s)
}
fn number(bytes: &[u8]) -> Option<usize> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

mod envelope;
pub(super) use envelope::{envelope, envelope_with_options};

fn charge(left: &mut usize, n: usize, why: &str) -> io::Result<()> {
    *left = left.checked_sub(n).ok_or_else(|| invalid(why))?;
    Ok(())
}

fn image_bytes(width: usize, height: usize) -> io::Result<usize> {
    if width == 0 || height == 0 || width > 65535 || height > 65535 {
        return Err(invalid("invalid PDF image dimensions"));
    }
    width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(8))
        .ok_or_else(|| invalid("PDF image dimension overflow"))
}

fn stream(s: &Stream, d: &Document, left: &mut usize, cancel: &AtomicBool) -> io::Result<()> {
    if s.dict
        .get(b"Subtype")
        .and_then(|o| d.dereference(o))
        .and_then(|(_, o)| o.as_name())
        .ok()
        == Some(b"Image")
    {
        return image::admit(s, d, left, cancel);
    }
    let filters = if s.dict.has(b"Filter") {
        s.filters().map_err(invalid)?
    } else {
        Vec::new()
    };
    match filters.as_slice() {
        [] => charge(left, s.content.len(), "PDF streams exceed byte budget"),
        [b"FlateDecode"] if !s.dict.has(b"DecodeParms") => {
            let mut r = ZlibDecoder::new(&*s.content);
            let mut chunk = [0; 16384];
            loop {
                cancelled(cancel)?;
                let n = r.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                charge(left, n, "inflated PDF streams exceed byte budget")?;
            }
            Ok(())
        }
        _ if filters.iter().all(|f| {
            matches!(
                *f,
                b"FlateDecode"
                    | b"LZWDecode"
                    | b"ASCII85Decode"
                    | b"ASCIIHexDecode"
                    | b"RunLengthDecode"
            )
        }) =>
        {
            let bytes = s.decompressed_content_with_limit(*left).map_err(invalid)?;
            charge(left, bytes.len(), "decoded PDF streams exceed byte budget")
        }
        _ => Err(unsupported(
            "PDF stream filter has no bounded decoder in this profile",
        )),
    }
}

fn dictionary_signed(d: &Dictionary, doc: &Document) -> bool {
    d.has(b"ByteRange")
        || [b"Type".as_slice(), b"FT"].iter().any(|key| {
            d.get(key)
                .and_then(|v| doc.dereference(v))
                .and_then(|(_, v)| v.as_name())
                .is_ok_and(|v| v == b"Sig" || v == b"DocTimeStamp")
        })
        || d.has(b"DocMDP")
}

pub(super) fn objects(doc: &Document, limits: &Limits, cancel: &AtomicBool) -> io::Result<bool> {
    if doc.objects.len() > limits.max_objects
        || doc.reference_table.entries.len() > limits.max_objects.saturating_add(1)
    {
        return Err(invalid("PDF exceeds parsed object budget"));
    }
    let mut signed = false;
    let mut left = limits.max_decoded_bytes;
    let mut nodes = limits.max_objects.saturating_mul(64);
    let mut stack: Vec<(&Object, usize)> = Vec::new();
    for obj in doc.objects.values() {
        cancelled(cancel)?;
        stack.push((obj, 0));
        while let Some((obj, depth)) = stack.pop() {
            charge(&mut nodes, 1, "PDF container entry budget exceeded")?;
            if depth > 80 {
                return Err(invalid("PDF object nesting exceeds budget"));
            }
            let dict = match obj {
                Object::Array(items) => {
                    if items.len() > nodes {
                        return Err(invalid("PDF array size exceeds budget"));
                    }
                    stack.extend(items.iter().map(|v| (v, depth + 1)));
                    continue;
                }
                Object::Dictionary(dict) => dict,
                Object::Stream(s) => {
                    stream(s, doc, &mut left, cancel)?;
                    &s.dict
                }
                _ => continue,
            };
            signed |= dictionary_signed(dict, doc);
            stack.extend(dict.iter().map(|(_, v)| (v, depth + 1)));
        }
    }
    content::programs(doc, limits, &mut left, cancel)?;
    Ok(signed)
}
