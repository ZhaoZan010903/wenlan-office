//! Replay a device-independent page on either Vello backend. Screen scaling is applied once.
mod color_glyph;
mod editor;
mod gpu;
mod replay;
pub use editor::editor_list;
pub use gpu::{
    PagePipeline, PagePrimitive, SurfaceAction, destroy_probe_device, request_device_loss_probe,
    surface_action, take_device_loss,
};

use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use vello_common::{color::PremulRgba8, peniko::Blob, pixmap::Pixmap};
use wenlan_model::{
    Validate,
    drawing::{DisplayList, DrawCommand, Theme},
    id::AssetId,
};

#[derive(Clone, Debug, Default)]
pub struct Assets {
    fonts: BTreeMap<AssetId, Blob<u8>>,
    images: BTreeMap<AssetId, Arc<Pixmap>>,
}
impl Assets {
    pub fn insert_font(&mut self, id: AssetId, bytes: Arc<dyn AsRef<[u8]> + Send + Sync>) {
        self.fonts.insert(id, Blob::new(bytes));
    }
    pub fn insert_image(
        &mut self,
        id: AssetId,
        width: u16,
        height: u16,
        rgba: &[u8],
    ) -> Result<()> {
        ensure!(
            width > 0 && height > 0 && rgba.len() == usize::from(width) * usize::from(height) * 4,
            "invalid RGBA8 image dimensions"
        );
        let pixels = rgba
            .chunks_exact(4)
            .map(|p| {
                let mul = |v: u8| ((u16::from(v) * u16::from(p[3]) + 127) / 255) as u8;
                PremulRgba8 {
                    r: mul(p[0]),
                    g: mul(p[1]),
                    b: mul(p[2]),
                    a: p[3],
                }
            })
            .collect();
        self.images
            .insert(id, Arc::new(Pixmap::from_parts(pixels, width, height)));
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Frame {
    id: u64,
    list: Arc<DisplayList>,
    assets: Arc<Assets>,
    theme: Theme,
    color_runs: Arc<std::collections::BTreeSet<usize>>,
    error: Arc<Mutex<Option<String>>>,
    target_format: Arc<Mutex<Option<wgpu::TextureFormat>>>,
}
impl Frame {
    pub fn new(list: Arc<DisplayList>, assets: Arc<Assets>, theme: Theme) -> Result<Self> {
        use skrifa::{MetadataProvider, raw::TableProvider};
        list.validate()?;
        let mut color_runs = std::collections::BTreeSet::new();
        for (index, item) in list.items.iter().enumerate() {
            match &item.command {
                DrawCommand::Glyphs(run) => {
                    let bytes = assets
                        .fonts
                        .get(&run.font)
                        .context("unresolved glyph font")?;
                    let font = skrifa::FontRef::from_index(bytes.as_ref(), run.face_index)
                        .context("invalid font face")?;
                    ensure!(font.head()?.units_per_em() > 0, "invalid font units");
                    let count = u32::from(font.maxp()?.num_glyphs());
                    ensure!(
                        run.glyphs.iter().all(|g| g.glyph_id < count),
                        "glyph ID exceeds the font glyph count"
                    );
                    let colors = font.color_glyphs();
                    let bitmaps = font.bitmap_strikes();
                    if run.glyphs.iter().any(|g| {
                        let gid = skrifa::GlyphId::new(g.glyph_id);
                        colors.get(gid).is_some()
                            || bitmaps
                                .glyph_for_size(
                                    skrifa::instance::Size::new(run.size_pt as f32),
                                    gid,
                                )
                                .is_some()
                    }) {
                        color_runs.insert(index);
                    }
                }
                DrawCommand::Image(img) => ensure!(
                    assets.images.contains_key(&img.asset),
                    "unresolved image asset"
                ),
                _ => {}
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            list,
            assets,
            theme,
            color_runs: Arc::new(color_runs),
            error: Default::default(),
            target_format: Default::default(),
        })
    }
    pub fn display_list(&self) -> &DisplayList {
        &self.list
    }
    pub fn editor(scene: &crate::editor::TextScene, theme: Theme) -> Result<Self> {
        let (list, assets) = editor_list(scene)?;
        Self::new(Arc::new(list), Arc::new(assets), theme)
    }
    /// Offset, viewport and editor geometry are in local DIPs. Zoom applies to content only.
    pub fn viewport(
        scene: &crate::editor::TextScene,
        theme: Theme,
        offset: [f32; 2],
        zoom: f32,
        width: f32,
        height: f32,
    ) -> Result<Self> {
        use wenlan_model::drawing::{DrawItem, Transform};
        ensure!(
            zoom.is_finite()
                && zoom > 0.0
                && width.is_finite()
                && width > 0.0
                && height.is_finite()
                && height > 0.0,
            "invalid editor viewport"
        );
        let (mut list, assets) = editor_list(scene)?;
        list.page.width = f64::from(width) * 0.75;
        list.page.height = f64::from(height) * 0.75;
        let t = Transform {
            a: zoom.into(),
            d: zoom.into(),
            e: f64::from(offset[0]) * 0.75,
            f: f64::from(offset[1]) * 0.75,
            ..Transform::IDENTITY
        };
        list.items.insert(
            0,
            DrawItem {
                command: DrawCommand::Transform(t),
                anchor: None,
            },
        );
        Self::new(Arc::new(list), Arc::new(assets), theme)
    }
    pub fn primitive(&self, points_to_logical: f64) -> PagePrimitive {
        PagePrimitive::new(self.clone(), points_to_logical)
    }
    /// A failure during iced's infallible Primitive::prepare. The shell can switch to the software compositor.
    pub fn graphics_error(&self) -> Option<String> {
        self.error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// Format of the most recent successful iced render target for this page.
    pub fn target_format(&self) -> Option<wgpu::TextureFormat> {
        *self.target_format.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Straight (unassociated) sRGB/RGBA for iced image handles or PNG encoders.
    pub fn cpu(&self, width: u16, height: u16, points_to_pixel: f64) -> Result<Vec<u8>> {
        let pixmap = self.cpu_pixmap(width, height, points_to_pixel)?;
        Ok(pixmap
            .take_unpremultiplied()
            .into_iter()
            .flat_map(|c| [c.r, c.g, c.b, c.a])
            .collect())
    }
    pub fn cpu_pixmap(&self, width: u16, height: u16, scale: f64) -> Result<Pixmap> {
        ensure!(
            width > 0 && height > 0 && scale.is_finite() && scale > 0.0,
            "invalid viewport size or scale"
        );
        let mut ctx = vello_cpu::RenderContext::new(width, height);
        replay::cpu(self, &mut ctx, scale);
        ctx.flush();
        let mut out = Pixmap::new(width, height);
        ctx.render_to_pixmap(&mut out);
        Ok(out)
    }
}
