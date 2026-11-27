//! Exercise real presentation and surface replacement on a Windows HWND.
#![cfg(windows)]
use anyhow::{Context, Result, ensure};
use std::sync::Arc;
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::windows::EventLoopBuilderExtWindows,
    window::{Window, WindowId},
};

#[derive(Default)]
struct NativeProbe {
    result: Option<Result<()>>,
}
impl ApplicationHandler for NativeProbe {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.result = Some((|| {
            let attrs = Window::default_attributes()
                .with_title("WenLan surface probe")
                .with_visible(false)
                .with_inner_size(winit::dpi::PhysicalSize::new(160, 96));
            let window = Arc::new(event_loop.create_window(attrs)?);
            present_and_rebuild(window)
        })());
        event_loop.exit();
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            event_loop.exit();
        }
    }
}
fn present_and_rebuild(window: Arc<Window>) -> Result<()> {
    use iced_wgpu::{
        core::{Color, Rectangle, Size, renderer::Renderer as _},
        graphics::{Compositor as _, Shell, Viewport},
        primitive::Renderer as _,
    };
    use wenlan_app::{
        editor::{Editor, TextEngine},
        render::Frame,
    };
    let mut compositor = pollster::block_on(iced_wgpu::window::Compositor::request(
        iced_wgpu::Settings {
            backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            ..Default::default()
        },
        Some(window.clone()),
        Shell::headless(),
    ))?;
    let mut renderer = compositor.create_renderer();
    let scene = Editor::new("文澜").scene(&mut TextEngine::new(), 150., 20.);
    let page = Frame::editor(&scene, wenlan_app::theme())?;
    let mut present = |compositor: &mut iced_wgpu::window::Compositor,
                       surface: &mut wgpu::Surface<'static>,
                       width,
                       height|
     -> Result<()> {
        let bounds = Rectangle {
            x: 0.,
            y: 0.,
            width: width as f32,
            height: height as f32,
        };
        renderer.reset(bounds);
        renderer.draw_primitive(bounds, page.primitive(96. / 72.));
        let vp = Viewport::with_physical_size(Size::new(width, height), 1.);
        compositor
            .present(&mut renderer, surface, &vp, Color::WHITE, || {})
            .map_err(|e| anyhow::anyhow!("native present failed: {e:?}"))?;
        ensure!(
            page.graphics_error().is_none(),
            "window compositor page failed: {:?}",
            page.graphics_error()
        );
        let rgba = compositor.screenshot(&mut renderer, &vp, Color::WHITE);
        ensure!(
            rgba.chunks_exact(4)
                .filter(|p| p[0] < 55 && p[1] < 55 && p[2] < 70)
                .count()
                > 55,
            "missing Vello text on the negotiated window device"
        );
        Ok(())
    };
    let first = window.inner_size();
    let mut surface = compositor.create_surface(window.clone(), first.width, first.height);
    present(&mut compositor, &mut surface, first.width, first.height)?;
    let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(224, 128));
    let next = window.inner_size();
    ensure!(next != first, "HWND resize was not applied");
    compositor.configure_surface(&mut surface, next.width, next.height);
    present(&mut compositor, &mut surface, next.width, next.height)?;
    drop(surface);
    let mut replacement = compositor.create_surface(window, next.width, next.height);
    present(&mut compositor, &mut replacement, next.width, next.height)?;
    let info = compositor.information();
    eprintln!(
        "{} {} {:?}: negotiated iced window device rendered Vello on HWND {}x{}, resized to {}x{}, recreated and presented",
        info.adapter,
        info.backend,
        page.target_format()
            .context("missing successfully prepared surface format")?,
        first.width,
        first.height,
        next.width,
        next.height
    );
    Ok(())
}

#[test]
fn real_hwnd_reconfigure_and_recreate_presentable_surface() -> Result<()> {
    let event_loop = EventLoop::builder().with_any_thread(true).build()?;
    let mut probe = NativeProbe::default();
    event_loop.run_app(&mut probe)?;
    probe.result.context("native event loop did not resume")?
}
