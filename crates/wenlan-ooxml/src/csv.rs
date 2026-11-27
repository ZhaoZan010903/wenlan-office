//! Disk CSV/TSV exchange. Records can be visited one at a time and retain their original terminators.
use crate::opc::invalid;
use encoding_rs::{DecoderResult, EncoderResult};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use wenlan_calc::{FormulaBook, GridRead, Rect};
use wenlan_model::id::SheetId;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Gbk,
    Gb18030,
    Utf16Le,
    Utf16Be,
}
impl Encoding {
    fn codec(self) -> &'static encoding_rs::Encoding {
        match self {
            Self::Utf8 => encoding_rs::UTF_8,
            Self::Gbk => encoding_rs::GBK,
            Self::Gb18030 => encoding_rs::GB18030,
            Self::Utf16Le => encoding_rs::UTF_16LE,
            Self::Utf16Be => encoding_rs::UTF_16BE,
        }
    }
    fn signature(self) -> &'static [u8] {
        match self {
            Self::Utf8 => b"\xef\xbb\xbf",
            Self::Utf16Le => b"\xff\xfe",
            Self::Utf16Be => b"\xfe\xff",
            _ => b"",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Tab,
}
impl Delimiter {
    fn as_char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Tab => '\t',
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub encoding: Encoding,
    pub delimiter: Delimiter,
    pub bom: bool,
}
impl Default for Format {
    fn default() -> Self {
        Self {
            encoding: Encoding::Utf8,
            delimiter: Delimiter::Comma,
            bom: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    CrLf,
    Lf,
    Cr,
    None,
}
impl Ending {
    fn text(self) -> &'static str {
        match self {
            Self::CrLf => "\r\n",
            Self::Lf => "\n",
            Self::Cr => "\r",
            Self::None => "",
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    pub fields: Vec<String>,
    pub ending: Ending,
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bytes: u64,
    pub max_rows: usize,
    pub max_columns: usize,
    pub max_field_bytes: usize,
    pub max_cells: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 1 << 30,
            max_rows: 1_048_576,
            max_columns: 16_384,
            max_field_bytes: 16 << 20,
            max_cells: 16_000_000,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Document {
    pub format: Format,
    pub records: Vec<Record>,
}
impl Document {
    pub fn read(
        input: impl Read,
        encoding: Option<Encoding>,
        delimiter: Delimiter,
        limits: Limits,
    ) -> io::Result<Self> {
        Self::read_with(input, encoding, Some(delimiter), limits)
    }
    /// Detect a comma or tab dialect from up to eight records and 64 KiB of the
    /// input. Explicit delimiters remain available through `read` for ambiguous files.
    pub fn read_auto(
        input: impl Read,
        encoding: Option<Encoding>,
        limits: Limits,
    ) -> io::Result<Self> {
        Self::read_with(input, encoding, None, limits)
    }
    fn read_with(
        input: impl Read,
        encoding: Option<Encoding>,
        delimiter: Option<Delimiter>,
        limits: Limits,
    ) -> io::Result<Self> {
        let mut records = Vec::new();
        let format = visit_with(input, encoding, delimiter, limits, |r| {
            records.push(r);
            Ok(())
        })?;
        Ok(Self { format, records })
    }
    pub fn write(&self, out: impl Write) -> io::Result<()> {
        let mut writer = RecordWriter::new(out, self.format)?;
        for (i, row) in self.records.iter().enumerate() {
            if row.ending == Ending::None && i + 1 != self.records.len() {
                return Err(invalid("a nonfinal CSV record requires a terminator"));
            }
            writer.row(&row.fields, row.ending)?;
        }
        writer.finish()
    }
}
/// BOM takes precedence. Unmarked, ambiguous GBK/GB18030 inputs can be given an
/// explicit encoding. Unmarked UTF-16 requires alternating NULs in ASCII text
/// and separators; otherwise the complete stream is checked for UTF-8, then GB18030.
pub fn visit(
    input: impl Read,
    hint: Option<Encoding>,
    delimiter: Delimiter,
    limits: Limits,
    visitor: impl FnMut(Record) -> io::Result<()>,
) -> io::Result<Format> {
    visit_with(input, hint, Some(delimiter), limits, visitor)
}
fn visit_with(
    mut input: impl Read,
    hint: Option<Encoding>,
    delimiter: Option<Delimiter>,
    limits: Limits,
    visitor: impl FnMut(Record) -> io::Result<()>,
) -> io::Result<Format> {
    let mut spool = tempfile::tempfile()?;
    let len = io::copy(
        &mut (&mut input).take(limits.max_bytes.saturating_add(1)),
        &mut spool,
    )?;
    if len > limits.max_bytes {
        return Err(invalid("CSV input byte budget exceeded"));
    }
    spool.rewind()?;
    let prefix_len = if hint.is_some() && delimiter.is_some() {
        3
    } else {
        65536
    };
    let mut prefix = vec![0; len.min(prefix_len) as usize];
    spool.read_exact(&mut prefix)?;
    let bom = [Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be]
        .into_iter()
        .find(|e| prefix.starts_with(e.signature()));
    let encoding = if let Some(enc) = bom.or(hint).or_else(|| unmarked_utf16(&prefix)) {
        enc
    } else {
        spool.rewind()?;
        match decode(&mut spool, Encoding::Utf8, |_| Ok(())) {
            Ok(()) => Encoding::Utf8,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Encoding::Gb18030,
            Err(e) => return Err(e),
        }
    };
    let skip = bom.map_or(0, |e| e.signature().len());
    spool.seek(SeekFrom::Start(skip as u64))?;
    let delimiter = match delimiter {
        Some(d) => d,
        None => sniff_delimiter(encoding, &prefix[skip..], prefix.len() as u64 == len)?,
    };
    let format = Format {
        encoding,
        delimiter,
        bom: bom.is_some(),
    };
    let mut parser = Parser::new(delimiter, limits, visitor);
    decode(spool, encoding, |s| parser.feed(s))?;
    parser.finish()?;
    Ok(format)
}

fn unmarked_utf16(bytes: &[u8]) -> Option<Encoding> {
    let mut ascii = [0usize; 2];
    let mut separators = [0usize; 2];
    for pair in bytes.chunks_exact(2) {
        for (endian, character, nul) in [(0, pair[0], pair[1]), (1, pair[1], pair[0])] {
            if nul == 0
                && (character.is_ascii_graphic()
                    || matches!(character, b' ' | b'\t' | b'\r' | b'\n'))
            {
                ascii[endian] += 1;
                if matches!(character, b',' | b'\t' | b'\n' | b'\r') {
                    separators[endian] += 1;
                }
            }
        }
    }
    [Encoding::Utf16Le, Encoding::Utf16Be]
        .into_iter()
        .enumerate()
        .find_map(|(i, enc)| {
            (separators[i] > 0 && ascii[i] >= 2 && ascii[i] > 4 * ascii[1 - i]).then_some(enc)
        })
}
fn sniff_delimiter(enc: Encoding, bytes: &[u8], complete: bool) -> io::Result<Delimiter> {
    let mut decoder = enc.codec().new_decoder_without_bom_handling();
    let mut sample = String::with_capacity(
        decoder
            .max_utf8_buffer_length_without_replacement(bytes.len())
            .ok_or_else(|| invalid("CSV sample too large"))?,
    );
    let (result, _) = decoder.decode_to_string_without_replacement(bytes, &mut sample, complete);
    if result != DecoderResult::InputEmpty {
        return Err(invalid("malformed CSV encoding sample"));
    }
    let comma = dialect_score(&sample, ',', complete);
    let tab = dialect_score(&sample, '\t', complete);
    Ok(if tab > comma {
        Delimiter::Tab
    } else {
        Delimiter::Comma
    })
}
// Score each dialect independently. Only field separators outside quoted
// fields count. Consistent row widths take precedence over punctuation density.
fn dialect_score(sample: &str, sep: char, complete: bool) -> (usize, usize, usize) {
    let mut iter = sample.chars().peekable();
    let mut counts = Vec::with_capacity(8);
    let (mut quoted, mut after, mut start) = (false, false, true);
    let mut separators = 0usize;
    while let Some(c) = iter.next() {
        if quoted {
            if c == '"' {
                if iter.peek() == Some(&'"') {
                    iter.next();
                } else {
                    quoted = false;
                    after = true;
                }
            }
            continue;
        }
        if c == sep {
            separators += 1;
            start = true;
            after = false;
        } else if matches!(c, '\r' | '\n') {
            if c == '\r' && iter.peek() == Some(&'\n') {
                iter.next();
            }
            counts.push(separators);
            separators = 0;
            start = true;
            after = false;
            if counts.len() == 8 {
                break;
            }
        } else if c == '"' && start {
            quoted = true;
            start = false;
        } else if after || c == '"' {
            return (0, 0, 0);
        } else {
            start = false;
        }
    }
    if counts.len() < 8 && separators > 0 && (complete || counts.is_empty()) {
        counts.push(separators);
    }
    let rows = counts.iter().filter(|&&n| n > 0).count();
    let consistency = counts
        .iter()
        .filter(|&&n| n > 0)
        .map(|width| counts.iter().filter(|&n| n == width).count())
        .max()
        .unwrap_or(0);
    (consistency, rows, counts.iter().sum())
}
fn decode(
    mut input: impl Read,
    encoding: Encoding,
    mut emit: impl FnMut(&str) -> io::Result<()>,
) -> io::Result<()> {
    let mut decoder = encoding.codec().new_decoder_without_bom_handling();
    let mut buf = [0; 8192];
    let mut out = [0; 8192];
    loop {
        let n = input.read(&mut buf)?;
        let mut consumed = 0;
        loop {
            let (result, r, w) =
                decoder.decode_to_utf8_without_replacement(&buf[consumed..n], &mut out, n == 0);
            consumed += r;
            emit(std::str::from_utf8(&out[..w]).map_err(invalid)?)?;
            match result {
                DecoderResult::Malformed(_, _) => {
                    return Err(invalid(format!("malformed {encoding:?} input")));
                }
                DecoderResult::OutputFull => (),
                DecoderResult::InputEmpty => break,
            }
        }
        if n == 0 {
            return Ok(());
        }
    }
}
#[derive(PartialEq)]
enum State {
    Plain,
    Quoted,
    AfterQuote,
}
struct Parser<F> {
    visitor: F,
    delimiter: char,
    limits: Limits,
    state: State,
    rows: usize,
    cells: u64,
    fields: Vec<String>,
    field: String,
    started: bool,
    cr: bool,
}
impl<F: FnMut(Record) -> io::Result<()>> Parser<F> {
    fn new(delimiter: Delimiter, limits: Limits, visitor: F) -> Self {
        Self {
            visitor,
            delimiter: delimiter.as_char(),
            limits,
            state: State::Plain,
            rows: 0,
            cells: 0,
            fields: vec![],
            field: String::new(),
            started: false,
            cr: false,
        }
    }
    fn field(&mut self) -> io::Result<()> {
        if self.fields.len() >= self.limits.max_columns || self.cells >= self.limits.max_cells {
            return Err(invalid("CSV column/cell budget exceeded"));
        }
        self.fields.push(std::mem::take(&mut self.field));
        self.cells += 1;
        self.state = State::Plain;
        Ok(())
    }
    fn row(&mut self, ending: Ending) -> io::Result<()> {
        self.field()?;
        self.rows += 1;
        if self.rows > self.limits.max_rows {
            return Err(invalid("CSV row budget exceeded"));
        }
        self.started = false;
        self.cr = false;
        (self.visitor)(Record {
            fields: std::mem::take(&mut self.fields),
            ending,
        })
    }
    fn feed(&mut self, chunk: &str) -> io::Result<()> {
        for c in chunk.chars() {
            if self.cr {
                if c == '\n' {
                    self.row(Ending::CrLf)?;
                    continue;
                }
                self.row(Ending::Cr)?;
            }
            self.started = true;
            match (&self.state, c) {
                (State::Quoted, '"') => self.state = State::AfterQuote,
                (State::AfterQuote, '"') => {
                    self.field.push('"');
                    self.state = State::Quoted
                }
                (State::Quoted, _) => self.field.push(c),
                (_, c) if c == self.delimiter => self.field()?,
                (_, '\r') => self.cr = true,
                (_, '\n') => self.row(Ending::Lf)?,
                (State::AfterQuote, _) => {
                    return Err(invalid(format!(
                        "unexpected character after closing quote at record {}",
                        self.rows + 1
                    )));
                }
                (State::Plain, '"') if self.field.is_empty() => self.state = State::Quoted,
                (State::Plain, '"') => return Err(invalid("quote inside unquoted CSV field")),
                (_, _) => self.field.push(c),
            }
            if self.field.len() > self.limits.max_field_bytes {
                return Err(invalid("CSV field exceeds budget"));
            }
        }
        Ok(())
    }
    fn finish(&mut self) -> io::Result<()> {
        if self.state == State::Quoted {
            return Err(invalid(format!(
                "unclosed quote at record {}, field {}",
                self.rows + 1,
                self.fields.len() + 1
            )));
        }
        if self.cr {
            self.row(Ending::Cr)?
        } else if self.started {
            self.row(Ending::None)?
        }
        Ok(())
    }
}
struct RecordWriter<W: Write> {
    out: BufWriter<W>,
    format: Format,
}
impl<W: Write> RecordWriter<W> {
    fn new(out: W, format: Format) -> io::Result<Self> {
        let mut out = BufWriter::new(out);
        if format.bom {
            if format.encoding.signature().is_empty() {
                return Err(invalid("this encoding has no BOM"));
            }
            out.write_all(format.encoding.signature())?;
        }
        Ok(Self { out, format })
    }
    fn text(&mut self, s: &str) -> io::Result<()> {
        match self.format.encoding {
            Encoding::Utf8 => self.out.write_all(s.as_bytes()),
            e @ (Encoding::Utf16Le | Encoding::Utf16Be) => {
                for u in s.encode_utf16() {
                    let b = if e == Encoding::Utf16Le {
                        u.to_le_bytes()
                    } else {
                        u.to_be_bytes()
                    };
                    self.out.write_all(&b)?
                }
                Ok(())
            }
            e => {
                let mut enc = e.codec().new_encoder();
                let mut buf = [0; 4096];
                let mut offset = 0;
                loop {
                    let (result, r, w) =
                        enc.encode_from_utf8_without_replacement(&s[offset..], &mut buf, true);
                    offset += r;
                    self.out.write_all(&buf[..w])?;
                    match result {
                        EncoderResult::InputEmpty => return Ok(()),
                        EncoderResult::OutputFull => (),
                        EncoderResult::Unmappable(c) => {
                            return Err(invalid(format!("{c} cannot be represented in {e:?}")));
                        }
                    }
                }
            }
        }
    }
    fn row(&mut self, fields: &[String], ending: Ending) -> io::Result<()> {
        if fields.is_empty() {
            return Err(invalid("CSV records must have at least one field"));
        }
        for (i, s) in fields.iter().enumerate() {
            self.field(s, i == 0, fields.len() == 1 && ending == Ending::None)?;
        }
        self.text(ending.text())
    }
    fn field(&mut self, s: &str, first: bool, single_unterminated: bool) -> io::Result<()> {
        let sep = self.format.delimiter.as_char();
        if !first {
            self.text(if sep == ',' { "," } else { "\t" })?
        }
        if s.contains([sep, '\r', '\n', '"']) || (s.is_empty() && single_unterminated) {
            self.text("\"")?;
            let mut first = true;
            for chunk in s.split('"') {
                if !first {
                    self.text("\"\"")?
                }
                self.text(chunk)?;
                first = false
            }
            self.text("\"")?;
        } else {
            self.text(s)?
        }
        Ok(())
    }
    fn finish(mut self) -> io::Result<()> {
        self.out.flush()
    }
}
struct ByteBudget<W> {
    out: W,
    remaining: u64,
}
impl<W: Write> Write for ByteBudget<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(invalid("encoded CSV export byte budget exceeded"));
        }
        let written = self.out.write(bytes)?;
        self.remaining -= written as u64;
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
/// Export one explicitly selected sheet a field at a time. Field limits are
/// measured in UTF-8, as on import. The file limit counts all encoded bytes.
pub fn export_sheet(
    book: &mut FormulaBook,
    sheet: SheetId,
    area: Rect,
    format: Format,
    limits: Limits,
    out: impl Write,
) -> io::Result<()> {
    Rect::new(area.top, area.left, area.bottom, area.right).map_err(invalid)?;
    let rows = (area.bottom - area.top + 1) as usize;
    let cols = (area.right - area.left + 1) as usize;
    if book.sheet_name(sheet).is_none()
        || rows > limits.max_rows
        || cols > limits.max_columns
        || rows as u64 * cols as u64 > limits.max_cells
    {
        return Err(invalid("invalid CSV sheet or export bounds"));
    }
    book.recalculate();
    let mut writer = RecordWriter::new(
        ByteBudget {
            out,
            remaining: limits.max_bytes,
        },
        format,
    )?;
    for r in area.top..=area.bottom {
        for c in area.left..=area.right {
            let text = book.cell(sheet, r, c).to_string();
            if text.len() > limits.max_field_bytes {
                return Err(invalid("CSV export field exceeds UTF-8 budget"));
            }
            writer.field(&text, c == area.left, cols == 1 && r == area.bottom)?;
        }
        if r != area.bottom {
            writer.text(Ending::CrLf.text())?;
        }
    }
    writer.finish()
}
