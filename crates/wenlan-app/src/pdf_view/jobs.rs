use super::{
    document::{Original, Sheet},
    layout::Layout,
};
use iced::widget::image::Handle;
use std::{
    collections::BTreeMap,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use wenlan_pdf::{
    PageId,
    annotations::Annotation,
    text_layer::{TextHit, TextLayer},
    tiles::{PixelRect, Tile, TileRenderer},
};
#[derive(Clone, Debug)]
pub(super) struct Painted {
    pub page: usize,
    pub rect: PixelRect,
    pub scale: f64,
    pub dpi: f64,
    pub handle: Handle,
    pub id: PageId,
    pub turn: u16,
}
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub(super) tiles: Vec<Painted>,
    pub(super) layers: BTreeMap<usize, Arc<TextLayer>>,
    pub(super) notes: BTreeMap<usize, Vec<Annotation>>,
    pub(super) thumbs: Vec<(usize, Handle)>,
}
pub(super) struct Request {
    index: usize,
    source: Arc<Original>,
    page: usize,
    turn: u16,
    scale: f64,
    dpi: f64,
    area: PixelRect,
}
pub(super) struct RenderJob {
    requests: Vec<Request>,
    thumbs: Vec<(usize, Arc<Original>, usize, u16)>,
    pub cache: Arc<Mutex<TileRenderer>>,
    previous: BTreeMap<PageId, Arc<TextLayer>>,
    previous_tiles: Vec<Painted>,
}
fn image(tile: &Tile) -> Handle {
    Handle::from_rgba(tile.rect.width, tile.rect.height, tile.rgba.to_vec())
}
impl RenderJob {
    pub fn new(
        sheets: &[Sheet],
        layout: &Layout,
        current: usize,
        dpi: f64,
        scene: &Scene,
        cache: Arc<Mutex<TileRenderer>>,
    ) -> Self {
        let requests = layout
            .visible()
            .map(|index| {
                let s = &sheets[index];
                Request {
                    index,
                    source: s.source.clone(),
                    page: s.index,
                    turn: s.turn,
                    scale: layout.pages[index].scale,
                    dpi,
                    area: layout.area(index, dpi),
                }
            })
            .collect();
        let thumbs = (current.saturating_sub(1)..=(current + 1).min(sheets.len() - 1))
            .map(|i| (i, sheets[i].source.clone(), sheets[i].index, sheets[i].turn))
            .collect();
        Self {
            requests,
            thumbs,
            cache,
            previous: scene
                .layers
                .values()
                .map(|layer| (layer.page, layer.clone()))
                .collect(),
            previous_tiles: scene.tiles.clone(),
        }
    }
    pub fn run(self, cancel: &AtomicBool) -> io::Result<Scene> {
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| io::Error::other("PDF 瓦片缓存不可用"))?;
        let mut scene = Scene::default();
        for req in self.requests {
            check(cancel)?;
            let pdf = &req.source.pdf;
            let id = pdf.page(req.page)?.id;
            let layer = if let Some(l) = self.previous.get(&id) {
                l.clone()
            } else {
                Arc::new(pdf.text_layer(req.page, cancel)?)
            };
            scene.layers.insert(req.index, layer);
            scene.notes.insert(req.index, pdf.annotations(req.page)?);
            cache.visible(
                pdf,
                req.page,
                req.scale * req.dpi,
                req.turn,
                req.area,
                384,
                cancel,
                |tile| {
                    let handle = self
                        .previous_tiles
                        .iter()
                        .find(|old| {
                            old.id == id
                                && old.dpi == req.dpi
                                && old.scale == req.scale
                                && old.turn == req.turn
                                && old.rect == tile.rect
                        })
                        .map_or_else(|| image(&tile), |old| old.handle.clone());
                    scene.tiles.push(Painted {
                        page: req.index,
                        id,
                        rect: tile.rect,
                        dpi: req.dpi,
                        scale: req.scale,
                        turn: req.turn,
                        handle,
                    });
                    Ok(())
                },
            )?;
        }
        for (i, src, page, turn) in self.thumbs {
            check(cancel)?;
            let tile = cache.thumbnail(&src.pdf, page, 100, 112, turn, cancel)?;
            scene.thumbs.push((i, image(&tile)));
        }
        Ok(scene)
    }
}
fn check(token: &AtomicBool) -> io::Result<()> {
    if token.load(Ordering::Acquire) {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct SearchResult {
    pub(super) hits: Vec<(usize, TextHit)>,
    pub(super) more: bool,
}
pub(super) fn search(
    sheets: Vec<Sheet>,
    needle: String,
    only: Option<usize>,
    cancel: &AtomicBool,
) -> io::Result<SearchResult> {
    let mut result = SearchResult {
        hits: vec![],
        more: false,
    };
    let mut quads = 0;
    for (i, s) in sheets
        .iter()
        .enumerate()
        .filter(|(i, _)| only.is_none_or(|n| n == *i))
    {
        check(cancel)?;
        let layer = s.source.pdf.text_layer(s.index, cancel)?;
        if layer.kind != wenlan_pdf::text_layer::PageTextKind::Text {
            continue;
        }
        let found = layer.visit_hits(&needle, cancel, |hit| {
            if result.hits.len() >= 4000 || quads + hit.quads.len() > 100_000 {
                result.more = true;
                return Err(io::ErrorKind::WouldBlock.into());
            }
            quads += hit.quads.len();
            result.hits.push((i, hit));
            Ok(())
        });
        if result.more {
            break;
        }
        found?;
    }
    Ok(result)
}
