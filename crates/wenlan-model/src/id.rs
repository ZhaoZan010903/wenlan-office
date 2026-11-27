//! Typed identities. The caller supplies UUID bits from its own ID source.
//! The canonical byte representation has network byte order (UUID order).
//!
//! ```compile_fail
//! use wenlan_model::id::{BlockId, DocumentId};
//! fn open_page(_: DocumentId) {}
//! open_page(BlockId::from_u128(7).unwrap());
//! ```
use crate::codec::{Decoder, Wire, invalid};
use crate::{ModelError, ModelValue, Validate};
use std::fmt;
use std::io::{self, Write};
use std::num::NonZeroU128;

macro_rules! identities {
    ($($name:ident = $tag:literal),+ $(,)?) => {$(
        #[repr(transparent)]
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(NonZeroU128);

        impl $name {
            pub fn from_u128(value: u128) -> Result<Self, ModelError> {
                NonZeroU128::new(value).map(Self)
                    .ok_or_else(|| ModelError::new(concat!(stringify!($name), " cannot be zero")))
            }
            pub const fn get(self) -> u128 { self.0.get() }
            pub const fn to_bytes(self) -> [u8; 16] { self.get().to_be_bytes() }
            pub fn from_bytes(bytes: [u8; 16]) -> Result<Self, ModelError> {
                Self::from_u128(u128::from_be_bytes(bytes))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{:032x}", self.get())
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self)
            }
        }
        impl Wire for $name {
            fn write_to(&self, w: &mut dyn Write) -> io::Result<()> { w.write_all(&self.to_bytes()) }
            fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
                Self::from_bytes(<[u8; 16]>::read_from(r)?).map_err(invalid)
            }
        }
        impl Validate for $name {
            fn validate(&self) -> Result<(), ModelError> {
                Self::from_bytes(self.to_bytes()).map(|_| ())
            }
        }
        impl ModelValue for $name { const KIND: u16 = $tag; }
    )+};
}

identities!(
    WorkspaceId = 101,
    DocumentId = 102,
    BlockId = 103,
    SheetId = 104,
    AxisRunId = 105,
    FieldId = 106,
    OptionId = 107,
    RecordId = 108,
    ViewId = 109,
    SlideId = 110,
    MasterId = 111,
    SlideObjectId = 112,
    EffectId = 113,
    NodeId = 114,
    EdgeId = 115,
    StrokeId = 116,
    FileId = 117,
    AssetId = 118,
    GroupId = 119,
    PortId = 120,
    LinkId = 121,
    SheetObjectId = 122,
);
