//! One record is WLMF | u16 version | u16 type | u64 payload length | payload | u32 CRC32.
//! Header integers, field numbers and trailer are little-endian. CRC covers header and payload.
//! Container lengths count elements; strings contain a byte count followed by UTF-8.
//! Type and variant tags are stable wire values, independent of Rust discriminants.
use crate::ModelValue;
use std::fmt;
use std::io::{self, Read, Write};

const MAGIC: [u8; 4] = *b"WLMF";
pub const FORMAT_VERSION: u16 = 1;

pub(crate) fn invalid(message: impl fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

pub(crate) trait Wire: Sized {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()>;
    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self>;
}

macro_rules! wire_struct {
    ($name:ident { $($field:ident),+ $(,)? }) => {
        impl $crate::codec::Wire for $name {
            fn write_to(&self, w: &mut dyn std::io::Write) -> std::io::Result<()> {
                $($crate::codec::Wire::write_to(&self.$field, w)?;)+
                Ok(())
            }
            fn read_from(r: &mut $crate::codec::Decoder<'_>) -> std::io::Result<Self> {
                Ok(Self { $($field: $crate::codec::Wire::read_from(r)?),+ })
            }
        }
    };
}
macro_rules! wire_enum {
    ($name:ident { $($variant:ident = $tag:literal),+ $(,)? }) => {
        impl $crate::codec::Wire for $name {
            fn write_to(&self, w: &mut dyn std::io::Write) -> std::io::Result<()> {
                w.write_all(&[match self { $(Self::$variant => $tag),+ }])
            }
            fn read_from(r: &mut $crate::codec::Decoder<'_>) -> std::io::Result<Self> {
                match <u8 as $crate::codec::Wire>::read_from(r)? {
                    $($tag => Ok(Self::$variant),)+
                    tag => Err($crate::codec::invalid(format!("unknown {} tag {tag}", stringify!($name)))),
                }
            }
        }
    };
}
macro_rules! wire_variants {
    ($name:ident { $($variant:ident ($ty:ty) = $tag:literal),+ $(,)? }) => {
        impl $crate::codec::Wire for $name {
            fn write_to(&self, w: &mut dyn std::io::Write) -> std::io::Result<()> {
                match self {
                    $(Self::$variant(value) => { w.write_all(&[$tag])?; $crate::codec::Wire::write_to(value, w) }),+
                }
            }
            fn read_from(r: &mut $crate::codec::Decoder<'_>) -> std::io::Result<Self> {
                match <u8 as $crate::codec::Wire>::read_from(r)? {
                    $($tag => Ok(Self::$variant(<$ty as $crate::codec::Wire>::read_from(r)?)),)+
                    tag => Err($crate::codec::invalid(format!("unknown {} tag {tag}", stringify!($name)))),
                }
            }
        }
    };
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < table.len() {
        let mut n = i as u32;
        let mut bit = 0;
        while bit < 8 {
            n = if n & 1 == 1 {
                (n >> 1) ^ 0xedb88320
            } else {
                n >> 1
            };
            bit += 1;
        }
        table[i] = n;
        i += 1;
    }
    table
}
const CRC_TABLE: [u32; 256] = crc_table();

fn update_crc(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc = CRC_TABLE[((crc as u8) ^ byte) as usize] ^ (crc >> 8);
    }
    crc
}

pub(crate) struct Decoder<'a> {
    reader: &'a mut dyn Read,
    remaining: u64,
    crc: u32,
}
impl Read for Decoder<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = self.remaining.min(buf.len() as u64) as usize;
        let n = self.reader.read(&mut buf[..size])?;
        self.crc = update_crc(self.crc, &buf[..n]);
        self.remaining -= n as u64;
        Ok(n)
    }
}

impl<const N: usize> Wire for [u8; N] {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        w.write_all(self)
    }
    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        let mut bytes = [0; N];
        r.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

macro_rules! wire_numbers {
    ($($ty:ty),+) => {$(
        impl Wire for $ty {
            fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
                w.write_all(&self.to_le_bytes())
            }
            fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
                Ok(Self::from_le_bytes(Wire::read_from(r)?))
            }
        }
    )+};
}
wire_numbers!(u8, u16, u32, u64, u128, i16, i32, i64, f32, f64);

impl Wire for bool {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        u8::from(*self).write_to(w)
    }
    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        match u8::read_from(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid boolean")),
        }
    }
}

impl<T: Wire> Wire for Option<T> {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        self.is_some().write_to(w)?;
        if let Some(value) = self {
            value.write_to(w)?;
        }
        Ok(())
    }
    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        if bool::read_from(r)? {
            Ok(Some(T::read_from(r)?))
        } else {
            Ok(None)
        }
    }
}

// Every supported field and collection element consumes at least one byte.
// A declared count is never used for an upfront allocation.
fn count(r: &mut Decoder<'_>) -> io::Result<usize> {
    let n = u64::read_from(r)?;
    if n > r.remaining {
        return Err(invalid("length exceeds remaining record"));
    }
    usize::try_from(n).map_err(invalid)
}

impl<T: Wire> Wire for Vec<T> {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        (self.len() as u64).write_to(w)?;
        for item in self {
            item.write_to(w)?;
        }
        Ok(())
    }
    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        let n = count(r)?;
        let mut items = Vec::new();
        for _ in 0..n {
            let value = T::read_from(r)?;
            items.try_reserve(1).map_err(invalid)?;
            items.push(value);
        }
        Ok(items)
    }
}

impl Wire for String {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        (self.len() as u64).write_to(w)?;
        w.write_all(self.as_bytes())
    }
    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        let n = count(r)?;
        let mut bytes = Vec::new();
        let mut scratch = [0; 4096];
        while bytes.len() < n {
            let size = scratch.len().min(n - bytes.len());
            r.read_exact(&mut scratch[..size])?;
            bytes.try_reserve(size).map_err(invalid)?;
            bytes.extend_from_slice(&scratch[..size]);
        }
        String::from_utf8(bytes).map_err(invalid)
    }
}

struct Measure(u64);
impl Write for Measure {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_add(buf.len() as u64)
            .ok_or_else(|| invalid("record too large"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct CheckedWriter<'a> {
    writer: &'a mut dyn Write,
    crc: u32,
}
impl Write for CheckedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.writer.write(bytes)?;
        self.crc = update_crc(self.crc, &bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

/// Writes one validated, typed record. A measuring pass avoids buffering or seeking.
pub fn encode<T: ModelValue>(value: &T, writer: impl Write) -> io::Result<()> {
    value.validate().map_err(invalid)?;
    encode_wire(value, T::KIND, writer)
}

pub(crate) fn encode_wire<T: Wire>(value: &T, kind: u16, mut writer: impl Write) -> io::Result<()> {
    let mut length = Measure(0);
    value.write_to(&mut length)?;
    let mut output = CheckedWriter {
        writer: &mut writer,
        crc: u32::MAX,
    };
    output.write_all(&MAGIC)?;
    FORMAT_VERSION.write_to(&mut output)?;
    kind.write_to(&mut output)?;
    length.0.write_to(&mut output)?;
    value.write_to(&mut output)?;
    let checksum = !output.crc;
    writer.write_all(&checksum.to_le_bytes())
}

/// Reads one record and leaves the reader at the next header. The caller may set
/// a per-record byte budget based on the input source and available resources.
pub fn read_record<T: ModelValue>(reader: impl Read, max_payload: u64) -> io::Result<T> {
    let value: T = read_wire(reader, max_payload, T::KIND)?;
    value.validate().map_err(invalid)?;
    Ok(value)
}

pub(crate) fn read_wire<T: Wire>(
    mut reader: impl Read,
    max_payload: u64,
    expected_kind: u16,
) -> io::Result<T> {
    let mut header = [0u8; 16];
    reader.read_exact(&mut header)?;
    if header[..4] != MAGIC {
        return Err(invalid("unknown WenLan record signature"));
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if version != FORMAT_VERSION {
        return Err(invalid(format!("unsupported record version {version}")));
    }
    let kind = u16::from_le_bytes([header[6], header[7]]);
    if kind != expected_kind {
        return Err(invalid(format!(
            "expected record kind {}, found {kind}",
            expected_kind
        )));
    }
    let len = u64::from_le_bytes(header[8..16].try_into().expect("fixed header width"));
    if len > max_payload {
        return Err(invalid("record exceeds input budget"));
    }
    let mut input = Decoder {
        reader: &mut reader,
        remaining: len,
        crc: update_crc(u32::MAX, &header),
    };
    let value = T::read_from(&mut input)?;
    if input.remaining != 0 {
        return Err(invalid("unconsumed bytes in record payload"));
    }
    let checksum = !input.crc;
    let mut trailer = [0; 4];
    reader.read_exact(&mut trailer)?;
    if u32::from_le_bytes(trailer) != checksum {
        return Err(invalid("record checksum mismatch"));
    }
    Ok(value)
}

/// Reads exactly one complete standalone value, rejecting trailing data.
pub fn decode<T: ModelValue>(mut reader: impl Read) -> io::Result<T> {
    let value = read_record(&mut reader, u64::MAX)?;
    let mut trailing = [0];
    match reader.read_exact(&mut trailing) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(value),
        Ok(()) => Err(invalid("trailing bytes after WenLan record")),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Block, BlockContent, Document};
    use crate::id::BlockId;

    /// Build a checksum-correct frame even for payloads that the public encoder refuses.
    fn document_record(data: &[u8]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        bytes.extend_from_slice(&Document::KIND.to_le_bytes());
        bytes.extend_from_slice(&(data.len() as u64).to_le_bytes());
        bytes.extend_from_slice(data);
        bytes.extend_from_slice(&(!update_crc(u32::MAX, &bytes)).to_le_bytes());
        bytes
    }

    #[test]
    fn decoder_validates_references_even_when_payload_and_checksum_are_well_formed() {
        let id = BlockId::from_u128(7).unwrap();
        let doc = Document {
            blocks: vec![Block {
                id,
                parent: Some(id),
                content: BlockContent::Source("x".into()),
            }],
        };
        let mut payload = Vec::new();
        doc.write_to(&mut payload).unwrap();
        let e = decode::<Document>(&document_record(&payload)[..]).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        assert!(e.to_string().contains("cycle"));
    }

    #[test]
    fn valid_checksum_does_not_hide_bad_option_tags_utf8_or_declared_sizes() {
        let mut block_prefix = 1_u64.to_le_bytes().to_vec();
        block_prefix.extend_from_slice(&7_u128.to_be_bytes());
        for suffix in [
            vec![2],                                            // invalid Option discriminant
            vec![0, 255],                                       // unknown block variant
            vec![0, 9, 1, 0, 0, 0, 0, 0, 0, 0, 255],            // malformed UTF-8 in a source block
            vec![0, 9, 255, 255, 255, 255, 255, 255, 255, 255], // impossible string length
        ] {
            let mut payload = block_prefix.clone();
            payload.extend(suffix);
            assert_eq!(
                decode::<Document>(&document_record(&payload)[..])
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
        assert_eq!(
            decode::<Document>(&document_record(&u64::MAX.to_le_bytes())[..])
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
