//! Copy UTF-8 or UTF-16 SpreadsheetML without normalizing XML text or newlines.
//! Span positions are measured in UTF-8; valid UTF-16 has a unique encoding in
//! its original endianness, including each surrogate pair.
use super::invalid;
use encoding_rs::{Decoder, DecoderResult, UTF_8};
use quick_xml::encoding::DecodingReader;
use std::io::{self, BufReader, Cursor, Read, Write};

#[derive(Clone, Copy)]
pub(super) enum Encoding {
    Utf8,
    Little,
    Big,
}
pub(crate) struct Wire {
    encoding: Encoding,
    bom: bool,
}
impl Wire {
    fn signature(&self) -> &'static [u8] {
        match self.encoding {
            Encoding::Utf8 => b"\xef\xbb\xbf",
            Encoding::Little => b"\xff\xfe",
            Encoding::Big => b"\xfe\xff",
        }
    }
    pub fn encode(
        &self,
        writer: &mut dyn Write,
        write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.bom {
            writer.write_all(self.signature())?;
        }
        if matches!(self.encoding, Encoding::Utf8) {
            return write(writer);
        }
        let mut wide = WideWriter {
            writer,
            little: matches!(self.encoding, Encoding::Little),
            decoder: UTF_8.new_decoder_without_bom_handling(),
        };
        write(&mut wide)?;
        wide.transcode(&[], true)
    }
}
pub(crate) fn decoded<'a>(mut source: impl Read + 'a) -> io::Result<(Wire, Box<dyn Read + 'a>)> {
    let mut prefix = [0; 4];
    source.read_exact(&mut prefix)?;
    let encoding = match prefix {
        [0xff, 0xfe, ..] | [b'<', 0, _, 0] => Encoding::Little,
        [0xfe, 0xff, ..] | [0, b'<', 0, _] => Encoding::Big,
        _ => Encoding::Utf8,
    };
    let mut wire = Wire {
        encoding,
        bom: false,
    };
    let sig = wire.signature();
    wire.bom = prefix.starts_with(sig);
    let mut restored = Cursor::new(prefix);
    if wire.bom {
        restored.set_position(sig.len() as u64);
    }
    let body = restored.chain(source);
    if matches!(encoding, Encoding::Utf8) {
        return Ok((wire, Box::new(body)));
    }
    // Explicitly supply a decoder signature for an unmarked UTF-16 declaration.
    let reader = DecodingReader::new(BufReader::new(sig.chain(body)));
    Ok((wire, Box::new(reader)))
}
struct WideWriter<'a> {
    writer: &'a mut dyn Write,
    little: bool,
    decoder: Decoder,
}
impl WideWriter<'_> {
    fn transcode(&mut self, mut input: &[u8], last: bool) -> io::Result<()> {
        let mut units = [0u16; 2048];
        let mut bytes = [0u8; 4096];
        loop {
            let (status, r, w) = self
                .decoder
                .decode_to_utf16_without_replacement(input, &mut units, last);
            for (cell, &unit) in bytes.chunks_exact_mut(2).zip(&units[..w]) {
                let raw = if self.little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                cell.copy_from_slice(&raw);
            }
            self.writer.write_all(&bytes[..2 * w])?;
            input = &input[r..];
            match status {
                DecoderResult::InputEmpty => return Ok(()),
                DecoderResult::OutputFull => (),
                DecoderResult::Malformed(_, _) => {
                    return Err(invalid("invalid UTF-8 while restoring UTF-16 XML"));
                }
            }
        }
    }
}
impl Write for WideWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.transcode(bytes, false)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}
