//! Local PDF reading and editing. Public coordinates are unrotated PDF user-space units.
pub mod annotations;
mod fonts;
pub mod geometry;
pub mod navigation;
pub mod pages;
mod preflight;
mod reader;
pub mod text_layer;
pub mod tiles;
pub mod toolkit;

pub use geometry::{PageGeometry, Quad};
pub use reader::{Limits, PageId, PageInfo, PdfDocument};
pub use toolkit::WatermarkOptions;
pub use wenlan_model::drawing::{Point, Rect};

use std::{
    fmt, io,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) fn invalid(message: impl fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

pub(crate) fn cancelled(token: &AtomicBool) -> io::Result<()> {
    if token.load(Ordering::Acquire) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "PDF operation cancelled",
        ))
    } else {
        Ok(())
    }
}
