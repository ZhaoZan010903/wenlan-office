//! Bounded on-demand CPU rasterization. Cache keys include the immutable file
//! revision, page identity, zoom, rotation and clipped pixel rectangle.
mod budget;
use crate::{PageGeometry, PageId, PdfDocument, Point, cancelled, invalid};
pub(crate) use budget::guard_content;
use hayro::{RenderCache, RenderSettings, kurbo::Affine, vello_cpu};
use std::{
    collections::VecDeque,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
impl PixelRect {
    fn intersect_page(self, width: u32, height: u32) -> Option<Self> {
        let width = self.width.min(width.saturating_sub(self.x));
        let height = self.height.min(height.saturating_sub(self.y));
        (width != 0 && height != 0).then_some(Self {
            width,
            height,
            ..self
        })
    }
}

#[derive(Clone, Debug)]
pub struct Tile {
    pub rect: PixelRect,
    /// sRGB8, RGBA byte order, tightly packed with an opaque paper background.
    pub rgba: Arc<[u8]>,
    /// The PDF references an unembedded East Asian font without a local substitute.
    pub missing_cid_font: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    revision: [u8; 32],
    page: PageId,
    scale: u64,
    rotation: u16,
    rect: PixelRect,
}
#[derive(Clone)]
struct Entry {
    key: Key,
    tile: Tile,
}

/// Worker-owned LRU. The byte limit applies to pixel buffers retained by this
/// cache. A caller displaying a tile keeps an independent Arc to those pixels.
#[derive(Default)]
pub struct TileRenderer {
    entries: VecDeque<Entry>,
    bytes: usize,
}

const MAX_ENTRIES: usize = 4096;
// Beyond this limit f32 raster coordinates no longer distinguish adjacent
// pixels. Only the visible tile is allocated, even at the maximum extent.
const MAX_COORD: f64 = 16_777_216.0;

fn dimensions(geometry: PageGeometry, scale: f64, rotation: u16) -> io::Result<(u32, u32)> {
    let v = geometry.viewport(scale, rotation, Point { x: 0., y: 0. })?;
    if v.width > MAX_COORD || v.height > MAX_COORD {
        return Err(invalid("raster coordinates exceed single-pixel precision"));
    }
    Ok((v.width.ceil() as u32, v.height.ceil() as u32))
}
impl TileRenderer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cached_bytes(&self) -> usize {
        self.bytes
    }
    pub fn cached_tiles(&self) -> usize {
        self.entries.len()
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
    fn trim(&mut self, max_bytes: usize, max_entries: usize) {
        while self.bytes > max_bytes || self.entries.len() > max_entries {
            if let Some(entry) = self.entries.pop_front() {
                self.bytes -= entry.tile.rgba.len();
            } else {
                break;
            }
        }
    }

    /// Clip requests at the right or bottom edge. X/Y are pixels in the rotated,
    /// scaled page, relative to its displayed top-left. Returned dimensions may
    /// therefore be smaller than the request.
    pub fn render(
        &mut self,
        doc: &PdfDocument,
        page: usize,
        scale: f64,
        rotation: u16,
        area: PixelRect,
        token: &AtomicBool,
    ) -> io::Result<Tile> {
        cancelled(token)?;
        let info = doc.page(page)?;
        let (width, height) = dimensions(info.geometry, scale, rotation)?;
        let rect = area
            .intersect_page(width, height)
            .ok_or_else(|| invalid("empty or off-page tile"))?;
        let pixels = (rect.width as usize)
            .checked_mul(rect.height as usize)
            .ok_or_else(|| invalid("tile size overflow"))?;
        if rect.width > 8192
            || rect.height > 8192
            || pixels > doc.limits.max_tile_pixels
            || pixels
                .checked_mul(16)
                .is_none_or(|n| n > doc.limits.max_decoded_bytes)
        {
            return Err(invalid("tile exceeds pixel or decode budget"));
        }
        let key = Key {
            revision: doc.revision(),
            page: info.id,
            scale: scale.to_bits(),
            rotation,
            rect,
        };
        self.trim(doc.limits.max_cache_bytes, MAX_ENTRIES);
        if let Some(index) = self.entries.iter().position(|e| e.key == key) {
            let entry = self.entries.remove(index).expect("index from this cache");
            let tile = entry.tile.clone();
            self.entries.push_back(entry);
            cancelled(token)?;
            return Ok(tile);
        }
        let _decode = doc.acquire_decode(token)?;
        cancelled(token)?;
        let (rgba, missing_cid_font) = catch_unwind(AssertUnwindSafe(|| {
            raster(doc, page, scale, rotation, rect, token)
        }))
        .map_err(|_| invalid("upstream PDF rasterizer rejected page content"))??;
        cancelled(token)?;
        let tile = Tile {
            rect,
            rgba: rgba.into(),
            missing_cid_font,
        };
        if tile.rgba.len() <= doc.limits.max_cache_bytes {
            self.trim(
                doc.limits.max_cache_bytes - tile.rgba.len(),
                MAX_ENTRIES - 1,
            );
            self.bytes += tile.rgba.len();
            self.entries.push_back(Entry {
                key,
                tile: tile.clone(),
            });
        }
        Ok(tile)
    }

    /// Visit only the grid cells intersecting a visible rectangle. Stable
    /// tile grid positions ensure that scrolling reuses already visible tiles.
    pub fn visible(
        &mut self,
        doc: &PdfDocument,
        page: usize,
        scale: f64,
        rotation: u16,
        visible: PixelRect,
        tile_side: u32,
        token: &AtomicBool,
        mut visit: impl FnMut(Tile) -> io::Result<()>,
    ) -> io::Result<()> {
        cancelled(token)?;
        if tile_side == 0 || tile_side > 8192 {
            return Err(invalid("invalid tile grid size"));
        }
        let (width, height) = dimensions(doc.page(page)?.geometry, scale, rotation)?;
        let Some(view) = visible.intersect_page(width, height) else {
            return Ok(());
        };
        let mut y = view.y / tile_side * tile_side;
        while y < view.y + view.height {
            let mut x = view.x / tile_side * tile_side;
            while x < view.x + view.width {
                let rect = PixelRect {
                    x,
                    y,
                    width: tile_side,
                    height: tile_side,
                };
                visit(self.render(doc, page, scale, rotation, rect, token)?)?;
                x += tile_side;
            }
            y += tile_side;
        }
        Ok(())
    }

    /// Fit a thumbnail inside the given pixel box, preserving aspect ratio.
    pub fn thumbnail(
        &mut self,
        doc: &PdfDocument,
        page: usize,
        width: u32,
        height: u32,
        rotation: u16,
        token: &AtomicBool,
    ) -> io::Result<Tile> {
        cancelled(token)?;
        let scale = doc
            .page(page)?
            .geometry
            .fit_page(width.into(), height.into(), rotation)?;
        self.render(
            doc,
            page,
            scale,
            rotation,
            PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
            token,
        )
    }
    /// At most one thumbnail on either side of the active page.
    pub fn adjacent_thumbnails(
        &mut self,
        doc: &PdfDocument,
        page: usize,
        width: u32,
        height: u32,
        rotation: u16,
        token: &AtomicBool,
    ) -> io::Result<Vec<(PageId, Tile)>> {
        cancelled(token)?;
        doc.page(page)?;
        let mut result = Vec::with_capacity(2);
        for index in [
            page.checked_sub(1),
            page.checked_add(1).filter(|i| *i < doc.pages().len()),
        ]
        .into_iter()
        .flatten()
        {
            result.push((
                doc.page(index)?.id,
                self.thumbnail(doc, index, width, height, rotation, token)?,
            ));
        }
        Ok(result)
    }
}

fn raster(
    doc: &PdfDocument,
    page: usize,
    scale: f64,
    rotation: u16,
    rect: PixelRect,
    token: &AtomicBool,
) -> io::Result<(Vec<u8>, bool)> {
    let geometry = doc.page(page)?.geometry;
    guard_content(
        doc,
        page,
        scale * geometry.user_unit,
        rect.width as usize * rect.height.min(256) as usize,
        token,
    )?;
    let src = doc
        .syntax
        .pages()
        .get(page)
        .ok_or_else(|| invalid("Hayro page index unavailable"))?;
    let cache = RenderCache::new();
    let mut interp = hayro_interpret::InterpreterSettings::default();
    let missing_font = crate::fonts::install_fallback(&mut interp);
    let render = RenderSettings::default();
    let stride = rect.width as usize * 4;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(stride * rect.height as usize)
        .map_err(|_| invalid("insufficient memory for PDF tile"))?;
    // Limit the lifetime/size of Vello intermediate surfaces and observe
    // cancellation between synchronous interpreter calls on larger tiles.
    let mut row = 0;
    while row < rect.height {
        cancelled(token)?;
        let band = (rect.height - row).min(256);
        let origin = Point {
            x: -f64::from(rect.x),
            y: -f64::from(rect.y + row),
        };
        let matrix = Affine::new(geometry.viewport(scale, rotation, origin)?.coefficients());
        let mut ctx = vello_cpu::RenderContext::new(rect.width as u16, band as u16);
        hayro::render_into(src, &cache, &interp, &render, &mut ctx, matrix);
        cancelled(token)?;
        ctx.flush();
        let mut output = vello_cpu::Pixmap::new(ctx.width(), ctx.height());
        ctx.render_with(
            &mut output,
            &mut vello_cpu::Resources::default(),
            vello_cpu::RasterizerSettings {
                target_init: vello_cpu::TargetInit::Clear(vello_cpu::color::palette::css::WHITE),
                ..Default::default()
            },
        );
        pixels.extend_from_slice(output.data_as_u8_slice());
        row += band;
    }
    Ok((
        pixels,
        missing_font.load(std::sync::atomic::Ordering::Relaxed),
    ))
}
