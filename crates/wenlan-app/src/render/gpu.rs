use super::{Frame, replay};
use anyhow::{Result, ensure};
use iced::{Rectangle, mouse, widget::shader};
use iced_wgpu::{
    graphics::Viewport,
    primitive::{Pipeline, Primitive},
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, OnceLock},
};
use wenlan_model::drawing::DrawCommand;

pub const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceAction {
    Retry,
    Reconfigure,
    RebuildCompositor,
    UseSoftware,
}
pub fn surface_action(err: &wgpu::SurfaceError) -> SurfaceAction {
    match err {
        wgpu::SurfaceError::Timeout => SurfaceAction::Retry,
        wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost => SurfaceAction::Reconfigure,
        wgpu::SurfaceError::OutOfMemory => SurfaceAction::UseSoftware,
        wgpu::SurfaceError::Other => SurfaceAction::RebuildCompositor,
    }
}
static DEVICE_LOSS: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static DIAGNOSTIC_DEVICE: Mutex<Option<wgpu::Device>> = Mutex::new(None);
static ARM_DIAGNOSTIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Enable one capture of the device that actually prepared a visible page for the live diagnostic.
pub fn request_device_loss_probe() {
    *DIAGNOSTIC_DEVICE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ARM_DIAGNOSTIC.store(true, std::sync::atomic::Ordering::Release);
}
/// Call after presentation on the UI thread, outside any render pass. Only an armed diagnostic
/// captures a device. Ordinary sessions hold no additional GPU handle.
pub fn destroy_probe_device() -> bool {
    let Some(device) = DIAGNOSTIC_DEVICE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    else {
        return false;
    };
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    device.destroy();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    true
}
/// Loss notifications run on the backend thread; consume them on the UI thread.
pub fn take_device_loss() -> Option<String> {
    DEVICE_LOSS
        .get()?
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

#[derive(Clone, Debug)]
pub struct PagePrimitive {
    frame: Frame,
    scale: f64,
    prepared: Arc<Mutex<Option<wgpu::BindGroup>>>,
}
impl PagePrimitive {
    pub(super) fn new(frame: Frame, scale: f64) -> Self {
        Self {
            frame,
            scale,
            prepared: Default::default(),
        }
    }
}
impl<M> shader::Program<M> for PagePrimitive {
    type State = ();
    type Primitive = Self;
    fn draw(&self, _state: &(), _cursor: mouse::Cursor, _bounds: Rectangle) -> Self {
        Self::new(self.frame.clone(), self.scale)
    }
}
type CacheKey = (u64, u16, u16, u64);
pub struct PagePipeline {
    format: wgpu::TextureFormat,
    _alive: Arc<()>,
    blit: wgpu::RenderPipeline,
    hybrid: Option<vello_hybrid::Renderer>,
    sampler: wgpu::Sampler,
    cache: HashMap<CacheKey, (wgpu::BindGroup, bool)>,
}
impl Pipeline for PagePipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let alive = Arc::new(());
        let owner = Arc::downgrade(&alive);
        device.set_device_lost_callback(move |reason, detail| {
            if owner.upgrade().is_some() {
                *DEVICE_LOSS
                    .get_or_init(Default::default)
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(format!("{reason:?}: {detail}"));
                crate::wake_ui();
            }
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("WenLan page compositing"),
            source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
        });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("WenLan premultiplied page"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if format.is_srgb() {
                    "srgb_target"
                } else {
                    "unorm_target"
                }),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("WenLan page sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            format,
            _alive: alive,
            blit,
            sampler,
            hybrid: None,
            cache: Default::default(),
        }
    }
    fn trim(&mut self) {
        self.cache
            .retain(|_, (_, seen)| std::mem::replace(seen, false));
    }
}
impl PagePipeline {
    fn bind_page(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Frame,
        width: u16,
        height: u16,
        scale: f64,
    ) -> Result<wgpu::BindGroup> {
        let key = (frame.id, width, height, scale.to_bits());
        if let Some((bg, seen)) = self.cache.get_mut(&key) {
            *seen = true;
            return Ok(bg.clone());
        }
        let groups = device.limits().max_bind_groups;
        ensure!(
            groups >= 4,
            "Vello Hybrid requires 4 bind groups; the negotiated GPU device has {groups}. Use the software compositor."
        );
        let frame = frame.hybrid_frame(width, height, scale)?;
        let size = wgpu::Extent3d {
            width: width.into(),
            height: height.into(),
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("WenLan page tile"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("WenLan Vello tile"),
        });
        let mut image_ids = BTreeMap::new();
        let unique: std::collections::BTreeSet<_> = frame
            .list
            .items
            .iter()
            .filter_map(|item| match &item.command {
                DrawCommand::Image(i) => Some(i.asset),
                _ => None,
            })
            .collect();
        // Vello 0.0.5's atlas upload is infallible. Bound the resources before invoking it.
        // The software compositor accepts larger pages/images without an atlas.
        let atlas = u32::min(4096, device.limits().max_texture_dimension_2d);
        let layers = device.limits().max_texture_array_layers as usize;
        ensure!(
            unique.len() <= layers,
            "visible images exceed the hybrid atlas; use software rendering"
        );
        let mut uploads = Vec::with_capacity(unique.len());
        for id in unique {
            let source =
                frame.assets.images.get(&id).ok_or_else(|| {
                    anyhow::anyhow!("missing image asset for visible page: {id:?}")
                })?;
            ensure!(
                source.width() > 0
                    && source.height() > 0
                    && u32::from(source.width()) < atlas
                    && u32::from(source.height()) < atlas,
                "visible image dimensions exceed the hybrid atlas; use software rendering"
            );
            uploads.push((id, source));
        }
        let renderer = self.hybrid.get_or_insert_with(|| {
            let mut settings = vello_hybrid::RenderSettings::default();
            settings.atlas_config.atlas_size = (atlas, atlas);
            settings.atlas_config.max_atlases = layers;
            vello_hybrid::Renderer::new_with(
                device,
                &vello_hybrid::RenderTargetConfig {
                    format: OFFSCREEN_FORMAT,
                    width: size.width,
                    height: size.height,
                },
                settings,
            )
        });
        for (id, source) in uploads {
            // Hybrid 0.0.5 subtracts an epsilon and then a full pixel when clamping Pad.
            // A replicated right/bottom border keeps the last real texel addressable.
            // Geometry and inverse sampling transforms still use the original dimensions.

            let (w, h) = (source.width() + 1, source.height() + 1);
            let mut padded = vello_common::pixmap::Pixmap::new(w, h);
            let stride = usize::from(w);
            for (y, row) in source.data().chunks_exact(stride - 1).enumerate() {
                let dest = &mut padded.data_mut()[y * stride..(y + 1) * stride];
                dest[..stride - 1].copy_from_slice(row);
                dest[stride - 1] = row[stride - 2];
            }
            let last = usize::from(h - 1) * stride;
            padded.data_mut().copy_within(last - stride..last, last);
            let gpu = renderer.upload_image(device, queue, &mut encoder, &padded);
            image_ids.insert(id, gpu);
        }
        let mut scene = vello_hybrid::Scene::new(width, height);
        replay::hybrid(&frame, &mut scene, scale, &image_ids);
        let status = renderer.render(
            &scene,
            device,
            queue,
            &mut encoder,
            &vello_hybrid::RenderSize {
                width: size.width,
                height: size.height,
            },
            &view,
        );
        for id in image_ids.into_values() {
            renderer.destroy_image(device, queue, &mut encoder, id);
        }
        queue.submit([encoder.finish()]);
        status.map_err(|e| anyhow::anyhow!("hybrid page rendering failed: {e:?}"))?;
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("WenLan composed tile"),
            layout: &self.blit.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.cache.insert(key, (bg.clone(), true));
        Ok(bg)
    }
}
impl Primitive for PagePrimitive {
    type Pipeline = PagePipeline;
    fn prepare(
        &self,
        pipeline: &mut PagePipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let dpi = f64::from(viewport.scale_factor());
        let scale = self.scale * dpi;
        let max = device
            .limits()
            .max_texture_dimension_2d
            .min(u32::from(u16::MAX));
        let width = (f64::from(bounds.width) * dpi).ceil();
        let height = (f64::from(bounds.height) * dpi).ceil();
        let mut render = || -> Result<wgpu::BindGroup> {
            ensure!(
                width >= 1.0
                    && height >= 1.0
                    && width <= f64::from(max)
                    && height <= f64::from(max)
                    && scale.is_finite()
                    && scale > 0.0,
                "invalid GPU page viewport"
            );
            pipeline.bind_page(
                device,
                queue,
                &self.frame,
                width as u16,
                height as u16,
                scale,
            )
        };
        let result = render();
        if result.is_ok() {
            *self
                .frame
                .target_format
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(pipeline.format);
        }
        if result.is_ok() && ARM_DIAGNOSTIC.swap(false, std::sync::atomic::Ordering::AcqRel) {
            *DIAGNOSTIC_DEVICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(device.clone());
            crate::wake_ui();
        }
        let mut previous = self.frame.error.lock().unwrap_or_else(|e| e.into_inner());
        let new = result.as_ref().err().map(ToString::to_string);
        let notify = new.is_some() && *previous != new;
        *previous = new;
        drop(previous);
        *self.prepared.lock().unwrap_or_else(|e| e.into_inner()) = result.ok();
        if notify {
            crate::wake_ui();
        }
    }
    fn draw(&self, pipeline: &PagePipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let Some(bg) = self
            .prepared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            pass.set_pipeline(&pipeline.blit);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        }
        true
    }
}
