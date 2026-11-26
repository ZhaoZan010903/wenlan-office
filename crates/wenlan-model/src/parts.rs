//! Checksummed records for individual rows of a normalized model. Foreign keys
//! and aggregate invariants are validated when assembling the enclosing model.
use crate::{base, board, codec, deck, document, links, sheet};
use std::io::{self, Read, Write};

#[allow(private_bounds)]
pub trait Part: codec::Wire {
    const TAG: u16;
}

macro_rules! parts {
    ($($ty:ty = $tag:literal),+ $(,)?) => { $(impl Part for $ty { const TAG: u16 = $tag; })+ };
}
parts!(
    document::BlockContent = 201,
    base::Field = 202,
    base::Record = 203,
    base::FieldValue = 204,
    base::Value = 205,
    base::View = 206,
    deck::Master = 207,
    deck::Slide = 208,
    deck::SlideObject = 209,
    deck::Effect = 210,
    board::Group = 211,
    board::Node = 212,
    board::Edge = 213,
    board::Stroke = 214,
    sheet::CellInput = 215,
    links::LocalLink = 216
);

pub fn encode<T: Part>(value: &T, writer: impl Write) -> io::Result<()> {
    codec::encode_wire(value, T::TAG, writer)
}

pub fn decode<T: Part>(mut reader: impl Read) -> io::Result<T> {
    let value = codec::read_wire(&mut reader, u64::MAX, T::TAG)?;
    let mut trailing = [0u8];
    match reader.read_exact(&mut trailing) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(value),
        Err(e) => Err(e),
        Ok(()) => Err(codec::invalid("trailing bytes after model part")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalized_rows_reject_wrong_type_corruption_and_trailing_data() {
        let cell = sheet::CellInput::Text("账簿".into());
        let mut bytes = Vec::new();
        encode(&cell, &mut bytes).unwrap();
        assert_eq!(decode::<sheet::CellInput>(&bytes[..]).unwrap(), cell);
        assert!(decode::<base::Value>(&bytes[..]).is_err());
        let mut invalid = bytes.clone();
        invalid[16] ^= 1;
        assert!(decode::<sheet::CellInput>(&invalid[..]).is_err());
        bytes.push(5);
        assert!(decode::<sheet::CellInput>(&bytes[..]).is_err());
    }
}
