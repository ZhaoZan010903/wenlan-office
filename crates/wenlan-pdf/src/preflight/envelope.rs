//! Check structural allocation counts before either PDF implementation builds its object table.
use super::{charge, content::Tokens, delimiter, number, unsupported};
use crate::{Limits, cancelled, invalid};
use flate2::read::ZlibDecoder;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    io::{self, Read},
    sync::atomic::AtomicBool,
};

#[derive(Default)]
struct Header<'a> {
    kind: Option<&'a [u8]>,
    length: Option<&'a [u8]>,
    size: Option<&'a [u8]>,
    count: Option<&'a [u8]>,
    first: Option<&'a [u8]>,
    index: Option<&'a [u8]>,
    filter: Option<&'a [u8]>,
    params: Option<&'a [u8]>,
    encrypt: bool,
}

fn name(token: &[u8], expected: &[u8]) -> bool {
    let Some(mut bytes) = token.strip_prefix(b"/") else {
        return false;
    };
    for &c in expected {
        let value = match bytes {
            [b'#', a, b, rest @ ..] => {
                let Some(n) = char::from(*a).to_digit(16).zip(char::from(*b).to_digit(16)) else {
                    return false;
                };
                bytes = rest;
                (n.0 * 16 + n.1) as u8
            }
            [c, rest @ ..] => {
                bytes = rest;
                *c
            }
            [] => return false,
        };
        if c != value {
            return false;
        }
    }
    bytes.is_empty()
}

struct Budget<'a> {
    limits: &'a Limits,
    cancel: &'a AtomicBool,
    allow_encrypted: bool,
    nodes: usize,
    objects: usize,
    xrefs: usize,
    expanded: usize,
    lengths: Option<BTreeMap<(usize, usize), Vec<usize>>>,
}
fn required<'a>(t: &mut Tokens<'a>) -> io::Result<&'a [u8]> {
    t.next()?.ok_or_else(|| invalid("incomplete PDF object"))
}
fn scalar(t: Option<&[u8]>, message: &str) -> io::Result<usize> {
    t.and_then(number).ok_or_else(|| invalid(message))
}

impl Budget<'_> {
    fn node(&mut self) -> io::Result<()> {
        if self.nodes % 256 == 0 {
            cancelled(self.cancel)?;
        }
        charge(
            &mut self.nodes,
            1,
            "PDF structural allocation budget exceeded",
        )
    }
    fn dict<'a>(&mut self, t: &mut Tokens<'a>, depth: usize) -> io::Result<Header<'a>> {
        let mut header = Header::default();
        loop {
            let key = required(t)?;
            if key == b">>" {
                return Ok(header);
            }
            if !key.starts_with(b"/") {
                return Err(invalid("invalid PDF dictionary key"));
            }
            let value = required(t)?;
            let at = t.i - value.len();
            self.value(t, value, depth + 1)?;
            let raw = &t.data[at..t.i];
            let field = if name(key, b"Length") {
                &mut header.length
            } else if name(key, b"Type") {
                &mut header.kind
            } else if name(key, b"Size") {
                &mut header.size
            } else if name(key, b"N") {
                &mut header.count
            } else if name(key, b"First") {
                &mut header.first
            } else if name(key, b"Index") {
                &mut header.index
            } else if name(key, b"Filter") {
                &mut header.filter
            } else if name(key, b"DecodeParms") {
                &mut header.params
            } else {
                header.encrypt |= name(key, b"Encrypt") && raw != b"null";
                continue;
            };
            if field.replace(raw).is_some() {
                return Err(invalid("ambiguous duplicate PDF structural key"));
            }
        }
    }
    fn value(&mut self, t: &mut Tokens<'_>, v: &[u8], depth: usize) -> io::Result<()> {
        self.node()?;
        if depth > 80 {
            return Err(invalid("PDF object nesting exceeds budget"));
        }
        match v {
            b"<<" => {
                self.dict(t, depth)?;
            }
            b"[" => loop {
                let token = required(t)?;
                if token == b"]" {
                    break;
                }
                self.value(t, token, depth + 1)?;
            },
            b">>" | b"]" => return Err(invalid("unexpected closing PDF delimiter")),
            _ if number(v).is_some() => {
                let mut look = *t;
                if look.next()?.and_then(number).is_some() && look.next()? == Some(b"R") {
                    *t = look;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn trailer(&self, h: &Header<'_>) -> io::Result<usize> {
        if h.encrypt && !self.allow_encrypted {
            return Err(unsupported("encrypted PDF"));
        }
        let size = scalar(h.size, "missing PDF cross-reference size")?;
        if size > self.limits.max_objects.saturating_add(1) {
            return Err(invalid("PDF xref exceeds object budget"));
        }
        Ok(size)
    }
    fn stream_len(&mut self, data: &[u8], start: usize, field: Option<&[u8]>) -> io::Result<usize> {
        let raw = field.ok_or_else(|| invalid("missing PDF stream length"))?;
        if let Some(n) = number(raw) {
            return Ok(n);
        }
        let mut t = Tokens { data: raw, i: 0 };
        let id = scalar(t.next()?, "invalid PDF length reference")?;
        let generation = scalar(t.next()?, "invalid PDF length reference")?;
        if t.next()? != Some(b"R") || t.next()?.is_some() {
            return Err(invalid("invalid PDF stream length"));
        }
        if self.lengths.is_none() {
            self.lengths = Some(integer_objects(data, self.limits.max_objects, self.cancel)?);
        }
        let candidates = self
            .lengths
            .as_ref()
            .and_then(|m| m.get(&(id, generation)))
            .ok_or_else(|| unsupported("unresolved indirect PDF stream length"))?;
        let mut found = None;
        for &len in candidates {
            let Some(end) = start.checked_add(len).filter(|p| *p <= data.len()) else {
                continue;
            };
            let p = after_layout(data, end);
            if !data[p..].starts_with(b"endstream") {
                continue;
            }
            let q = after_layout(data, p + 9);
            if !data[q..].starts_with(b"endobj") || data.get(q + 6).is_some_and(|c| !delimiter(*c))
            {
                continue;
            }
            if found.replace(len).is_some() {
                return Err(unsupported("ambiguous indirect PDF stream length"));
            }
        }
        found.ok_or_else(|| invalid("indirect PDF stream length disagrees with terminator"))
    }
    fn classic_xref(&mut self, t: &mut Tokens<'_>) -> io::Result<()> {
        loop {
            let first = required(t)?;
            if first == b"trailer" {
                return Ok(());
            }
            let start = scalar(Some(first), "invalid PDF xref subsection start")?;
            let count = scalar(t.next()?, "invalid PDF xref subsection count")?;
            if start
                .checked_add(count)
                .is_none_or(|end| end > self.limits.max_objects.saturating_add(1))
            {
                return Err(invalid("PDF xref subsection exceeds object budget"));
            }
            charge(&mut self.xrefs, count, "PDF xref entry budget exceeded")?;
            for _ in 0..count {
                self.node()?;
                scalar(t.next()?, "invalid PDF xref offset")?;
                scalar(t.next()?, "invalid PDF xref generation")?;
                if !matches!(required(t)?, b"n" | b"f") {
                    return Err(invalid("invalid PDF xref entry"));
                }
            }
        }
    }
    fn xref_stream(&mut self, h: &Header<'_>) -> io::Result<()> {
        let size = self.trailer(h)?;
        if let Some(index) = h.index {
            let mut t = Tokens { data: index, i: 0 };
            if required(&mut t)? != b"[" {
                return Err(invalid("invalid PDF xref index"));
            }
            loop {
                let start = required(&mut t)?;
                if start == b"]" {
                    break;
                }
                let start = scalar(Some(start), "invalid PDF xref subsection")?;
                let count = scalar(t.next()?, "invalid PDF xref count")?;
                if start.checked_add(count).is_none_or(|end| end > size) {
                    return Err(invalid("PDF xref subsection outside declared size"));
                }
                charge(&mut self.xrefs, count, "PDF xref entry budget exceeded")?;
            }
        } else {
            charge(&mut self.xrefs, size, "PDF xref entry budget exceeded")?;
        }
        Ok(())
    }
    fn object_stream(&mut self, h: &Header<'_>, raw: &[u8]) -> io::Result<()> {
        let n = scalar(h.count, "invalid object stream count")?;
        let first = scalar(h.first, "invalid object stream header length")?;
        charge(
            &mut self.objects,
            n,
            "compressed PDF objects exceed object budget",
        )?;
        let data = match h.filter {
            None => Cow::Borrowed(raw),
            Some(filter) if single_flate(filter)? && h.params.is_none_or(|p| p == b"null") => {
                let mut result = Vec::new();
                let mut block = [0; 8192];
                let mut decoder = ZlibDecoder::new(raw);
                loop {
                    cancelled(self.cancel)?;
                    let len = decoder.read(&mut block)?;
                    if len == 0 {
                        break;
                    }
                    if result.len().saturating_add(len) > self.expanded {
                        return Err(invalid("PDF structural streams exceed decoded byte budget"));
                    }
                    result.extend_from_slice(&block[..len]);
                }
                Cow::Owned(result)
            }
            _ => {
                return Err(unsupported(
                    "object stream filter requires an external bounded structural decoder",
                ));
            }
        };
        charge(
            &mut self.expanded,
            data.len(),
            "PDF structural streams exceed decoded byte budget",
        )?;
        let (header, body) = data
            .split_at_checked(first)
            .ok_or_else(|| invalid("invalid PDF object stream start"))?;
        // Read adjacent offsets one at a time. An incorrect /N cannot cause
        // the backend to materialize a longer table than the one admitted here.
        let mut index = Tokens { data: header, i: 0 };
        let mut previous = None;
        for _ in 0..n {
            self.node()?;
            let id = scalar(index.next()?, "invalid compressed object number")?;
            let offset = scalar(index.next()?, "invalid compressed object offset")?;
            if id > self.limits.max_objects || offset >= body.len() {
                return Err(invalid("compressed PDF object outside admitted bounds"));
            }
            if let Some(a) = previous {
                self.member(
                    body.get(a..offset)
                        .ok_or_else(|| invalid("unordered object stream offsets"))?,
                )?;
            }
            previous = Some(offset);
        }
        if index.next()?.is_some() {
            return Err(invalid("incorrect PDF object stream count"));
        }
        if let Some(a) = previous {
            self.member(&body[a..])?;
        }
        Ok(())
    }
    fn member(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut t = Tokens { data: bytes, i: 0 };
        let first = required(&mut t)?;
        self.value(&mut t, first, 0)?;
        if t.next()?.is_some() {
            return Err(invalid("invalid trailing data in compressed PDF object"));
        }
        Ok(())
    }
}
fn single_flate(raw: &[u8]) -> io::Result<bool> {
    if name(raw, b"FlateDecode") {
        return Ok(true);
    }
    let mut t = Tokens { data: raw, i: 0 };
    Ok(t.next()? == Some(b"[")
        && t.next()?.is_some_and(|v| name(v, b"FlateDecode"))
        && t.next()? == Some(b"]"))
}

fn after_layout(data: &[u8], mut i: usize) -> usize {
    loop {
        while data
            .get(i)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == 0)
        {
            i += 1;
        }
        if data.get(i) != Some(&b'%') {
            return i;
        }
        i += data[i..]
            .iter()
            .position(|b| matches!(b, b'\n' | b'\r'))
            .unwrap_or(data.len() - i);
    }
}

/// Locate scalar indirect lengths, including older incremental revisions.
/// A length is accepted only if the stream's exact end also has both PDF markers.
fn integer_objects(
    data: &[u8],
    limit: usize,
    cancel: &AtomicBool,
) -> io::Result<BTreeMap<(usize, usize), Vec<usize>>> {
    let mut map = BTreeMap::new();
    let mut remaining = limit;
    let mut from = 0;
    while let Some(delta) = data[from..].iter().position(|b| *b == b'o') {
        let i = from + delta;
        from = i + 1;
        cancelled(cancel)?;
        if !data[i..].starts_with(b"obj")
            || i == 0
            || !delimiter(data[i - 1])
            || data.get(i + 3).is_none_or(|c| !delimiter(*c))
        {
            continue;
        }
        let mut p = i;
        let mut back = || {
            while p > 0 && (data[p - 1].is_ascii_whitespace() || data[p - 1] == 0) {
                p -= 1;
            }
            let end = p;
            while p > 0 && data[p - 1].is_ascii_digit() {
                p -= 1;
            }
            if p > 0 && !delimiter(data[p - 1]) {
                return None;
            }
            number(&data[p..end])
        };
        let Some(gen_nr) = back() else { continue };
        let Some(id) = back() else { continue };
        // An arbitrary binary object can contain the letters 'obj'. Restrict
        // the fast path to unsigned numbers before invoking PDF token parsing.
        let start = after_layout(data, i + 3);
        let mut end = start;
        while data.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        let Some(length) = number(&data[start..end]) else {
            continue;
        };
        let boundary = after_layout(data, end);
        if !data[boundary..].starts_with(b"endobj")
            || data.get(boundary + 6).is_some_and(|b| !delimiter(*b))
        {
            continue;
        }
        let lengths = map.entry((id, gen_nr)).or_insert_with(Vec::new);
        if !lengths.contains(&length) {
            charge(
                &mut remaining,
                1,
                "PDF indirect length references exceed budget",
            )?;
            if lengths.len() >= 64 {
                return Err(unsupported(
                    "too many revisions of an indirect PDF stream length",
                ));
            }
            lengths.push(length);
        }
    }
    Ok(map)
}

pub(crate) fn envelope(data: &[u8], limits: &Limits, cancel: &AtomicBool) -> io::Result<()> {
    envelope_with_options(data, limits, cancel, false)
}

pub(crate) fn envelope_with_options(
    data: &[u8],
    limits: &Limits,
    cancel: &AtomicBool,
    allow_encrypted: bool,
) -> io::Result<()> {
    cancelled(cancel)?;
    if !data.starts_with(b"%PDF-")
        || !data[data.len().saturating_sub(1024)..]
            .windows(5)
            .any(|s| s == b"%%EOF")
    {
        return Err(invalid("invalid PDF header or incomplete end marker"));
    }
    let mut budget = Budget {
        limits,
        cancel,
        allow_encrypted,
        nodes: limits
            .max_objects
            .saturating_mul(64)
            .min((limits.max_decoded_bytes / size_of::<lopdf::Object>()).max(1024)),
        objects: limits.max_objects,
        xrefs: limits.max_objects.saturating_mul(4).saturating_add(4),
        expanded: limits.max_decoded_bytes,
        lengths: None,
    };
    let mut t = Tokens { data, i: 0 };
    let mut trailer = false;
    while let Some(token) = t.next()? {
        budget.node()?;
        if token == b"trailer" {
            trailer = true;
            continue;
        }
        if token == b"xref" {
            budget.classic_xref(&mut t)?;
            trailer = true;
            continue;
        }
        if token == b"obj" {
            charge(&mut budget.objects, 1, "PDF exceeds object budget")?;
        }
        if token == b"<<" {
            let h = budget.dict(&mut t, 0)?;
            if trailer {
                budget.trailer(&h)?;
                trailer = false;
            }
            let mut look = t;
            if look.next()? != Some(b"stream") {
                continue;
            }
            t = look;
            if data.get(t.i) == Some(&b'\r') {
                t.i += 1;
                if data.get(t.i) == Some(&b'\n') {
                    t.i += 1;
                }
            } else if data.get(t.i) == Some(&b'\n') {
                t.i += 1;
            } else {
                return Err(invalid("missing PDF stream line break"));
            }
            let len = budget.stream_len(data, t.i, h.length)?;
            let end =
                t.i.checked_add(len)
                    .ok_or_else(|| invalid("PDF stream length overflow"))?;
            let raw = data
                .get(t.i..end)
                .ok_or_else(|| invalid("PDF stream extends beyond file"))?;
            t.i = end;
            if t.next()? != Some(b"endstream") || t.next()? != Some(b"endobj") {
                return Err(invalid("incorrect PDF stream length or terminator"));
            }
            if h.kind.is_some_and(|v| name(v, b"ObjStm")) {
                if allow_encrypted {
                    let n = scalar(h.count, "invalid object stream count")?;
                    charge(
                        &mut budget.objects,
                        n,
                        "compressed PDF objects exceed object budget",
                    )?;
                } else {
                    budget.object_stream(&h, raw)?;
                }
            }
            if h.kind.is_some_and(|v| name(v, b"XRef")) {
                budget.xref_stream(&h)?;
            }
        } else if token == b"[" {
            budget.value(&mut t, token, 0)?;
        }
    }
    Ok(())
}
