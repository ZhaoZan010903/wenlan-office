//! Preflight image-codec input after bounded removal of PDF transport filters.
use super::{charge, image_bytes, unsupported};
use crate::{cancelled, invalid};
use hayro_ccitt::{DecodeSettings, DecoderContext, EncodingMode};
use lopdf::{Dictionary, Document, Object, Stream};
use std::{borrow::Cow, io, sync::atomic::AtomicBool};
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, options::DecoderOptions},
};

fn resolve<'a>(doc: &'a Document, obj: &'a Object) -> io::Result<&'a Object> {
    doc.dereference(obj).map(|(_, v)| v).map_err(invalid)
}
fn get<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> io::Result<Option<&'a Object>> {
    dict.get(key).ok().map(|v| resolve(doc, v)).transpose()
}

pub(super) fn admit(
    s: &Stream,
    doc: &Document,
    left: &mut usize,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let axis = |key: &[u8]| -> io::Result<usize> {
        get(doc, &s.dict, key)?
            .ok_or_else(|| invalid("missing PDF image dimension"))?
            .as_i64()
            .map_err(invalid)?
            .try_into()
            .map_err(invalid)
    };
    let size = (axis(b"Width")?, axis(b"Height")?);
    charge(
        left,
        image_bytes(size.0, size.1)?,
        "decoded PDF image exceeds byte budget",
    )?;
    if s.dict.has(b"F") || s.dict.has(b"DP") {
        return Err(unsupported(
            "external or abbreviated image stream dictionary",
        ));
    }
    let filter = get(doc, &s.dict, b"Filter")?;
    let parms = get(doc, &s.dict, b"DecodeParms")?;
    let mut stages = Vec::new();
    match filter {
        None => return charge(left, s.content.len(), "raw PDF image exceeds byte budget"),
        Some(Object::Array(items)) => {
            if items.is_empty() || items.len() > Stream::MAX_FILTERS {
                return Err(invalid("invalid PDF image filter count"));
            }
            let params = match parms {
                None | Some(Object::Null) => None,
                Some(Object::Array(v)) if v.len() == items.len() => Some(v),
                _ => return Err(invalid("PDF image filters and DecodeParms do not match")),
            };
            for (index, f) in items.iter().enumerate() {
                stages.push((
                    resolve(doc, f)?.as_name().map_err(invalid)?,
                    params.map(|v| resolve(doc, &v[index])).transpose()?,
                ));
            }
        }
        Some(f) => stages.push((f.as_name().map_err(invalid)?, parms)),
    }
    let mut bytes = Cow::Borrowed(s.content.as_slice());
    for (index, (name, params)) in stages.iter().copied().enumerate() {
        cancelled(cancel)?;
        let params = match params {
            None | Some(Object::Null) => None,
            Some(obj) => Some(obj.as_dict().map_err(invalid)?),
        };
        let is_last = index + 1 == stages.len();
        match name {
            b"DCTDecode" | b"DCT" if is_last => {
                color_channels(s, doc)?;
                jpeg(&bytes, size, left)?;
            }
            b"CCITTFaxDecode" | b"CCF" if is_last => {
                if color_channels(s, doc)? != 1 {
                    return Err(invalid("fax image must be monochrome"));
                }
                fax(&bytes, size, params, doc, left)?;
            }
            b"JPXDecode" => {
                return Err(unsupported(
                    "JPEG 2000 tile and code-block scratch memory is not bounded by this PDF profile",
                ));
            }
            b"JBIG2Decode" => {
                return Err(unsupported(
                    "JBIG2 segment and globals memory is not bounded by this PDF profile",
                ));
            }
            b"DCTDecode" | b"DCT" | b"CCITTFaxDecode" | b"CCF" => {
                return Err(unsupported("PDF image codec must be the final filter"));
            }
            _ => {
                let standard: &[u8] = match name {
                    b"ASCII85Decode" | b"A85" => b"ASCII85Decode",
                    b"ASCIIHexDecode" | b"AHx" => b"ASCIIHexDecode",
                    b"FlateDecode" | b"Fl" => b"FlateDecode",
                    b"LZWDecode" | b"LZW" => b"LZWDecode",
                    b"RunLengthDecode" | b"RL" => b"RunLengthDecode",
                    _ => return Err(unsupported("unsupported PDF image filter")),
                };
                let mut d = Dictionary::new();
                d.set("Filter", Object::Name(standard.to_vec()));
                if let Some(p) = params {
                    // Avoid decoder-specific interpretation of indirect predictor values.
                    let mut resolved = Dictionary::new();
                    for (k, v) in p.iter() {
                        if !matches!(
                            k.as_slice(),
                            b"Predictor"
                                | b"Columns"
                                | b"Colors"
                                | b"BitsPerComponent"
                                | b"EarlyChange"
                        ) {
                            return Err(unsupported("unsupported PDF transport DecodeParms"));
                        }
                        let n = resolve(doc, v)?.as_i64().map_err(invalid)?;
                        resolved.set(k.clone(), n);
                    }
                    let param = |k: &[u8], fallback: i64| {
                        resolved.get(k).and_then(Object::as_i64).unwrap_or(fallback)
                    };
                    let cols = param(b"Columns", 1);
                    let colors = param(b"Colors", 1);
                    let bpc = param(b"BitsPerComponent", 8);
                    if !(1..=65535).contains(&cols)
                        || !(1..=32).contains(&colors)
                        || ![1, 2, 4, 8, 16].contains(&bpc)
                        || ((cols * colors * bpc + 7) / 8) as usize > *left
                    {
                        return Err(invalid("PDF image predictor row exceeds budget"));
                    }
                    d.set("DecodeParms", resolved);
                }
                let wrapper = Stream::new(d, bytes.into_owned());
                let output = wrapper
                    .decompressed_content_with_limit(*left)
                    .map_err(invalid)?;
                charge(
                    left,
                    output.len(),
                    "PDF image filter chain exceeds byte budget",
                )?;
                bytes = Cow::Owned(output);
            }
        }
    }
    cancelled(cancel)
}
fn color_channels(s: &Stream, doc: &Document) -> io::Result<usize> {
    if s.dict
        .get(b"ImageMask")
        .and_then(Object::as_bool)
        .unwrap_or(false)
    {
        return Ok(1);
    }
    let value = get(doc, &s.dict, b"ColorSpace")?
        .ok_or_else(|| invalid("missing PDF image color space"))?;
    let (name, items) = match value {
        Object::Name(n) => (n.as_slice(), &[][..]),
        Object::Array(a) if !a.is_empty() => (
            resolve(doc, &a[0])?.as_name().map_err(invalid)?,
            a.as_slice(),
        ),
        _ => return Err(invalid("invalid image color space")),
    };
    let obj = |idx| {
        items
            .get(idx)
            .ok_or_else(|| invalid("incomplete image color space"))
            .and_then(|v| resolve(doc, v))
    };
    let channels = match name {
        b"DeviceGray" | b"CalGray" | b"Separation" | b"Indexed" => 1,
        b"DeviceRGB" | b"CalRGB" | b"Lab" => 3,
        b"DeviceCMYK" => 4,
        b"ICCBased" => get(doc, &obj(1)?.as_stream().map_err(invalid)?.dict, b"N")?
            .ok_or_else(|| invalid("missing profile channels"))?
            .as_i64()
            .map_err(invalid)?
            .try_into()
            .map_err(invalid)?,
        b"DeviceN" => obj(1)?.as_array().map_err(invalid)?.len(),
        _ => {
            return Err(unsupported(
                "image codec requires an explicit, bounded color space",
            ));
        }
    };
    if !matches!(channels, 1 | 3 | 4) {
        return Err(unsupported(
            "unsupported number of PDF image codec channels",
        ));
    }
    Ok(channels)
}

fn jpeg(bytes: &[u8], (w, h): (usize, usize), left: &mut usize) -> io::Result<()> {
    let options = DecoderOptions::default().set_max_width(w).set_max_height(h);
    let mut d = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    d.decode_headers()
        .map_err(|e| invalid(format!("invalid PDF JPEG header or dimensions: {e:?}")))?;
    let info = d.info().ok_or_else(|| invalid("missing PDF JPEG frame"))?;
    if (usize::from(info.width), usize::from(info.height)) != (w, h)
        || !matches!(info.components, 1 | 3 | 4)
    {
        return Err(invalid(
            "JPEG frame disagrees with PDF image dimensions or component budget",
        ));
    }
    let padded = w.div_ceil(32) * 32;
    let rows = if info.sof.is_progressive() {
        h.div_ceil(32) * 32
    } else {
        32
    };
    let scratch = padded
        .checked_mul(rows)
        .and_then(|n| n.checked_mul(usize::from(info.components) * 4))
        .ok_or_else(|| invalid("JPEG coefficient size overflow"))?;
    charge(
        left,
        scratch,
        "PDF JPEG coefficient memory exceeds byte budget",
    )?;
    if !bytes.windows(2).any(|s| s == [0xff, 0xd9]) {
        return Err(invalid("incomplete PDF JPEG codestream"));
    }
    Ok(())
}

fn fax(
    bytes: &[u8],
    (w, h): (usize, usize),
    params: Option<&Dictionary>,
    doc: &Document,
    left: &mut usize,
) -> io::Result<()> {
    let get_param = |key: &[u8]| -> io::Result<Option<&Object>> {
        match params {
            Some(p) => get(doc, p, key),
            None => Ok(None),
        }
    };
    let num = |k: &[u8], f| -> io::Result<i64> {
        Ok(get_param(k)?
            .map(Object::as_i64)
            .transpose()
            .map_err(invalid)?
            .unwrap_or(f))
    };
    let flag = |k: &[u8], f| -> io::Result<bool> {
        Ok(get_param(k)?
            .map(Object::as_bool)
            .transpose()
            .map_err(invalid)?
            .unwrap_or(f))
    };
    let rows = num(b"Rows", 0)?;
    if num(b"Columns", 1728)? != w as i64 || (rows != 0 && rows != h as i64) {
        return Err(invalid("fax geometry disagrees with PDF image"));
    }
    charge(
        left,
        w.saturating_mul(16),
        "fax row scratch exceeds byte budget",
    )?;
    let encoding = match num(b"K", 0)? {
        0 => EncodingMode::Group3_1D,
        1.. => EncodingMode::Group3_2D,
        _ => EncodingMode::Group4,
    };
    let mut ctx = DecoderContext::new(DecodeSettings {
        columns: w as u32,
        rows: h as u32,
        encoding,
        end_of_block: flag(b"EndOfBlock", true)?,
        end_of_line: flag(b"EndOfLine", false)?,
        rows_are_byte_aligned: flag(b"EncodedByteAlign", false)?,
        strict: true,
    });
    struct Count(usize);
    impl hayro_ccitt::Decoder for Count {
        fn push_row(&mut self, _: &[u32]) {
            self.0 += 1;
        }
    }
    let mut count = Count(0);
    hayro_ccitt::decode(bytes, &mut count, &mut ctx)
        .map_err(|e| invalid(format!("invalid CCITT fax image: {e:?}")))?;
    if count.0 != h {
        return Err(invalid("CCITT fax row count disagrees with PDF image"));
    }
    Ok(())
}
