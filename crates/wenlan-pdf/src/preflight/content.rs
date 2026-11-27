//! Verify text-run scratch sizes and inline-image allocations before entering Hayro.
use super::{charge, delimiter, image_bytes, unsupported};
use crate::{Limits, cancelled, invalid};
use lopdf::{Document, Object, ObjectId, Stream};
use std::{borrow::Cow, collections::BTreeSet, io, sync::atomic::AtomicBool};

fn whitespace(b: u8) -> bool {
    b == 0 || b.is_ascii_whitespace()
}

#[derive(Clone, Copy)]
pub(super) struct Tokens<'a> {
    pub(super) data: &'a [u8],
    pub(super) i: usize,
}
impl<'a> Tokens<'a> {
    pub(super) fn next(&mut self) -> io::Result<Option<&'a [u8]>> {
        let d = self.data;
        loop {
            while self.i < d.len() && whitespace(d[self.i]) {
                self.i += 1;
            }
            if d.get(self.i) != Some(&b'%') {
                break;
            }
            while self.i < d.len() && !matches!(d[self.i], b'\r' | b'\n') {
                self.i += 1;
            }
        }
        let start = self.i;
        let Some(&first) = d.get(start) else {
            return Ok(None);
        };
        self.i += 1;
        match first {
            b'(' => {
                let mut depth = 1;
                while self.i < d.len() && depth > 0 {
                    let c = d[self.i];
                    self.i += 1;
                    match c {
                        b'\\' => self.i = (self.i + 1).min(d.len()),
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                }
                if depth != 0 {
                    return Err(invalid("invalid content literal"));
                }
            }
            b'<' if d.get(self.i) != Some(&b'<') => {
                self.i += d[self.i..]
                    .iter()
                    .position(|b| *b == b'>')
                    .ok_or_else(|| invalid("unclosed content hex string"))?
                    + 1;
            }
            b'<' | b'>' if d.get(self.i) == Some(&first) => self.i += 1,
            b'/' => {
                while self.i < d.len() && !delimiter(d[self.i]) {
                    self.i += 1;
                }
            }
            b if !delimiter(b) => {
                while self.i < d.len() && !delimiter(d[self.i]) {
                    self.i += 1;
                }
            }
            _ => {}
        }
        Ok(Some(&d[start..self.i]))
    }

    fn inline(&mut self, left: &mut usize) -> io::Result<()> {
        let (mut w, mut h, mut bpc, mut components, mut mask) = (None, None, None, None, false);
        loop {
            let key = self
                .next()?
                .ok_or_else(|| invalid("incomplete inline PDF image"))?;
            if key == b"ID" {
                break;
            }
            let value = self
                .next()?
                .ok_or_else(|| invalid("incomplete inline PDF image parameter"))?;
            let uint = || {
                std::str::from_utf8(value)
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
            };
            match key {
                b"/W" | b"/Width" => w = uint(),
                b"/H" | b"/Height" => h = uint(),
                b"/BPC" | b"/BitsPerComponent" => bpc = uint(),
                b"/CS" | b"/ColorSpace" => {
                    components = match value {
                        b"/G" | b"/DeviceGray" => Some(1),
                        b"/RGB" | b"/DeviceRGB" => Some(3),
                        b"/CMYK" | b"/DeviceCMYK" => Some(4),
                        _ => None,
                    }
                }
                b"/IM" | b"/ImageMask" => mask = value == b"true",
                b"/I" | b"/Interpolate" => {}
                _ => {
                    return Err(unsupported(
                        "filtered inline images or non-device inline color spaces require an external bounded decoder",
                    ));
                }
            }
        }
        let (w, h) = (
            w.ok_or_else(|| invalid("missing inline image width"))?,
            h.ok_or_else(|| invalid("missing inline image height"))?,
        );
        charge(left, image_bytes(w, h)?, "inline images exceed byte budget")?;
        let (c, b) = if mask {
            (1, 1)
        } else {
            (
                components.ok_or_else(|| unsupported("unsupported inline image color space"))?,
                bpc.ok_or_else(|| invalid("missing inline bit depth"))?,
            )
        };
        if ![1, 2, 4, 8, 16].contains(&b) {
            return Err(invalid("invalid inline bit depth"));
        }
        let byte_count = (w * c * b).div_ceil(8) * h;
        if !self.data.get(self.i).copied().is_some_and(whitespace) {
            return Err(invalid("missing inline image separator"));
        }
        if self.data[self.i..].starts_with(b"\r\n") {
            self.i += 2;
        } else {
            self.i += 1;
        }
        self.i = self
            .i
            .checked_add(byte_count)
            .filter(|n| *n <= self.data.len())
            .ok_or_else(|| invalid("truncated inline image"))?;
        if self.next()? != Some(b"EI") {
            return Err(invalid("inline image length mismatch"));
        }
        Ok(())
    }
}

fn scan(s: &Stream, limits: &Limits, left: &mut usize, token: &AtomicBool) -> io::Result<()> {
    let bytes = if s.dict.has(b"Filter") {
        Cow::Owned(
            s.decompressed_content_with_limit(limits.max_decoded_bytes)
                .map_err(invalid)?,
        )
    } else {
        Cow::Borrowed(s.content.as_slice())
    };
    let mut tokens = Tokens { data: &bytes, i: 0 };
    let mut raw = 0usize;
    let mut next_poll = 0;
    let mut operators = 0usize;
    // The interpreter assembles a glyph vector before calling the device.
    // Bound a single operator independently of the public extraction budget.
    let max_operand_bytes = (limits.max_decoded_bytes / 256).min(65_536);
    while let Some(t) = tokens.next()? {
        if tokens.i >= next_poll {
            cancelled(token)?;
            next_poll = tokens.i + 32768;
        }
        if t == b"BI" {
            tokens.inline(left)?;
            continue;
        }
        if (t.starts_with(b"(") || t.starts_with(b"<")) && t != b"<<" {
            raw = raw.saturating_add(t.len().saturating_sub(2));
            continue;
        }
        if t == b"/" || t == b"[" || t == b"]" || t.starts_with(b"/") {
            continue;
        }
        if t.first()
            .is_some_and(|b| b.is_ascii_alphabetic() || matches!(*b, b'\'' | b'"' | b'*'))
        {
            if matches!(t, b"Tj" | b"TJ" | b"'" | b"\"") && raw > max_operand_bytes {
                return Err(invalid(
                    "single PDF glyph run exceeds decoder scratch budget",
                ));
            }
            operators += 1;
            if operators > limits.max_decoded_bytes / 48 {
                return Err(invalid("PDF content operator budget exceeded"));
            }
            raw = 0;
        }
    }
    Ok(())
}

fn collect(
    d: &Document,
    v: &Object,
    ids: &mut BTreeSet<ObjectId>,
    visited: &mut BTreeSet<ObjectId>,
    depth: u32,
) -> io::Result<()> {
    if depth > 64 {
        return Err(invalid("content array nesting exceeds budget"));
    }
    match v {
        Object::Reference(id) => {
            if !visited.insert(*id) {
                return Ok(());
            }
            let obj = d.get_object(*id).map_err(invalid)?;
            if matches!(obj, Object::Stream(_)) {
                ids.insert(*id);
            } else {
                collect(d, obj, ids, visited, depth + 1)?;
            }
        }
        Object::Array(a) => {
            for o in a {
                collect(d, o, ids, visited, depth + 1)?;
            }
        }
        Object::Null => {}
        _ => return Err(invalid("PDF content must refer to a stream")),
    }
    Ok(())
}

pub(super) fn programs(
    d: &Document,
    limits: &Limits,
    left: &mut usize,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut ids = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for (&id, o) in &d.objects {
        cancelled(cancel)?;
        match o {
            Object::Dictionary(dict)
                if dict.get(b"Type").and_then(Object::as_name).ok() == Some(b"Page") =>
            {
                if let Ok(v) = dict.get(b"Contents") {
                    collect(d, v, &mut ids, &mut visited, 0)?;
                }
            }
            Object::Dictionary(dict)
                if dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Type3") =>
            {
                let cp = d
                    .dereference(dict.get(b"CharProcs").map_err(invalid)?)
                    .map_err(invalid)?
                    .1
                    .as_dict()
                    .map_err(invalid)?;
                for (_, v) in cp.iter() {
                    collect(d, v, &mut ids, &mut visited, 0)?;
                }
            }
            Object::Stream(s)
                if s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Form")
                    || s.dict.has(b"PatternType") =>
            {
                ids.insert(id);
            }
            _ => {}
        }
    }
    for id in ids {
        scan(
            d.get_object(id)
                .and_then(Object::as_stream)
                .map_err(invalid)?,
            limits,
            left,
            cancel,
        )?;
    }
    Ok(())
}
