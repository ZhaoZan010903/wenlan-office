//! Data shared by WenLan's native editors, file adapters and local workspace.
//! IDs and time enter through the caller. Creating and validating a model does
//! not touch the filesystem, network, a graphics device, or a global clock.

#[macro_use]
mod codec;
pub mod base;
pub mod board;
pub mod deck;
pub mod document;
pub mod drawing;
pub mod files;
pub mod id;
pub mod links;
pub mod parts;
pub mod sheet;
pub mod workspace;

pub use codec::{FORMAT_VERSION, decode, encode, read_record};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelError(String);
impl ModelError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}
impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ModelError {}

/// Checks the invariants of this aggregate. The workspace also resolves
/// references whose targets live outside an individual document.
pub trait Validate {
    fn validate(&self) -> Result<(), ModelError>;
}

/// Sealed family of values with stable version-1 frame identifiers.
#[allow(private_bounds)]
pub trait ModelValue: Validate + codec::Wire {
    const KIND: u16;
}

macro_rules! record_types {
    ($($ty:ty = $kind:literal),+ $(,)?) => {
        $(impl ModelValue for $ty { const KIND: u16 = $kind; })+
    };
}
record_types!(
    workspace::Workspace = 1,
    document::Document = 2,
    sheet::Workbook = 3,
    base::Base = 4,
    deck::Deck = 5,
    board::Board = 6,
    drawing::DisplayList = 7,
    files::FileMetadata = 8,
    drawing::Theme = 9,
);

/// Linear number of parent traversals; the explicit trail handles deeply nested trees.
pub(crate) fn validate_forest<I: Copy + Ord>(
    edges: impl IntoIterator<Item = (I, Option<I>)>,
) -> Result<(), ModelError> {
    let mut parents = BTreeMap::new();
    for (id, parent) in edges {
        if parents.insert(id, parent).is_some() {
            return Err(ModelError::new("duplicate entity in hierarchy"));
        }
    }
    let mut completed = BTreeSet::new();
    for &start in parents.keys() {
        let mut trail = BTreeSet::new();
        let mut next = Some(start);
        while let Some(id) = next {
            if completed.contains(&id) {
                break;
            }
            if !trail.insert(id) {
                return Err(ModelError::new("cycle in hierarchy"));
            }
            next = *parents
                .get(&id)
                .ok_or_else(|| ModelError::new("unknown parent in hierarchy"))?;
        }
        completed.extend(trail);
    }
    Ok(())
}
