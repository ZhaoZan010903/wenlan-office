use anyhow::Result;
use std::sync::Arc;
use wenlan_app::render::{Assets, Frame, SurfaceAction, surface_action};
use wenlan_model::{drawing::*, id::AssetId};

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}
fn path(r: Rect) -> Path {
    let p = |x, y| Point { x, y };
    Path {
        elements: vec![
            PathElement::Move(p(r.x, r.y)),
            PathElement::Line(p(r.x + r.width, r.y)),
            PathElement::Line(p(r.x + r.width, r.y + r.height)),
            PathElement::Line(p(r.x, r.y + r.height)),
            PathElement::Close,
        ],
        rule: FillRule::NonZero,
    }
}
fn fill(r: Rect, paint: Paint) -> DrawCommand {
    DrawCommand::Path(PaintedPath {
        path: path(r),
        fill: Some(paint),
        stroke: None,
    })
}
fn sample(chinese: bool) -> Result<Frame> {
    let image_id = AssetId::from_u128(12)?;
    let mut assets = Assets::default();
    assets.insert_image(image_id, 2, 2, &[16, 124, 65, 255].repeat(4))?;
    let mut commands = vec![
        fill(rect(0., 0., 88., 56.), Paint::Theme(ColorToken::Paper)),
        DrawCommand::Save,
        DrawCommand::Transform(Transform {
            e: 4.,
            f: 2.,
            ..Transform::IDENTITY
        }),
        DrawCommand::Clip(path(rect(4., 4., 20., 12.))),
        fill(
            rect(0., 0., 40., 32.),
            Paint::Authored(Rgba {
                r: 240,
                g: 30,
                b: 80,
                a: 128,
            }),
        ),
        DrawCommand::Restore,
        DrawCommand::Image(PlacedImage {
            asset: image_id,
            destination: rect(38., 6., 15., 10.),
        }),
    ];
    if chinese {
        use skrifa::MetadataProvider;
        let font_path = std::env::var_os("WENLAN_TEST_CJK_FONT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default())
                    .join("Fonts/msyh.ttc")
            });
        let bytes = std::fs::read(font_path)?;
        let font = skrifa::FontRef::from_index(&bytes, 0)?;
        let font_id = AssetId::from_u128(17)?;
        let mut glyphs = Vec::new();
        for (index, c) in "文澜".char_indices() {
            glyphs.push(PositionedGlyph {
                glyph_id: font
                    .charmap()
                    .map(c)
                    .expect("test font must cover 文澜")
                    .to_u32(),
                position: Point {
                    x: 5. + (index / 3 * 23) as f64,
                    y: 46.,
                },
                advance: Point { x: 23., y: 0. },
                cluster_start: index as u32,
                cluster_end: (index + c.len_utf8()) as u32,
            });
        }
        commands.push(DrawCommand::Glyphs(GlyphRun {
            font: font_id,
            face_index: 0,
            size_pt: 23.,
            text: "文澜".into(),
            glyphs,
            paint: Paint::Theme(ColorToken::Text),
        }));
        assets.insert_font(font_id, Arc::new(bytes));
    }
    Frame::new(
        Arc::new(DisplayList {
            page: rect(0., 0., 96., 60.),
            items: commands
                .into_iter()
                .map(|command| DrawItem {
                    command,
                    anchor: None,
                })
                .collect(),
        }),
        Arc::new(assets),
        Theme::corporate_clean_light(),
    )
}
fn px(p: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
    p[(y * w + x) * 4..(y * w + x + 1) * 4].try_into().unwrap()
}
#[cfg(windows)]
fn save_evidence(name: &str, dpi: u32, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let Some(dir) = std::env::var_os("WENLAN_RENDER_EVIDENCE") else {
        return Ok(());
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir)?;
    let file = std::fs::File::create(dir.join(format!("{name}-{dpi}x.png")))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width * dpi, height * dpi);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(())
}
#[test]
fn cpu_replay_preserves_nested_clip_alpha_image_and_transparent_page_edge() -> Result<()> {
    let page = sample(false)?;
    let out = page.cpu(96, 60, 1.)?;
    assert_eq!(px(&out, 96, 2, 2), [255; 4]);
    assert_eq!(px(&out, 96, 29, 12), [255; 4]);
    assert_eq!(px(&out, 96, 10, 7), [247, 142, 167, 255]);
    assert_eq!(px(&out, 96, 42, 9), [16, 124, 65, 255]);
    assert_eq!(px(&out, 96, 93, 53), [0; 4]);
    let out = page.cpu(192, 120, 2.)?;
    assert_eq!(px(&out, 192, 84, 18), [16, 124, 65, 255]);
    assert_eq!(
        surface_action(&wgpu::SurfaceError::Lost),
        SurfaceAction::Reconfigure
    );
    assert_eq!(
        surface_action(&wgpu::SurfaceError::Outdated),
        SurfaceAction::Reconfigure
    );
    assert_eq!(
        surface_action(&wgpu::SurfaceError::Timeout),
        SurfaceAction::Retry
    );
    assert_eq!(
        surface_action(&wgpu::SurfaceError::OutOfMemory),
        SurfaceAction::UseSoftware
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn editor_viewport_shapes_parley_selection_preedit_and_caret_in_one_coordinate_system() -> Result<()>
{
    use wenlan_app::editor::{Editor, TextEngine};
    let mut input = Editor::new("中文办公");
    let mut engine = TextEngine::new();
    input.select_all();
    let selected = input.scene(&mut engine, 240., 22.);
    let page = Frame::viewport(
        &selected,
        Theme::corporate_clean_light(),
        [8., 10.],
        1.5,
        240.,
        90.,
    )?;
    let painted = page.cpu(240, 90, 96. / 72.)?;
    let colors = Theme::corporate_clean_light();
    let s = colors.color(ColorToken::Selected);
    let sample = [s.r, s.g, s.b, s.a];
    assert!(painted.chunks_exact(4).filter(|p| *p == sample).count() > 200);
    assert_eq!(px(&painted, 240, 0, 0), [0; 4]);
    assert!(input.ime_open());
    assert!(input.ime_preedit("文澜", Some((0, 0))));
    let composition = input.scene(&mut engine, 240., 22.);
    let page = Frame::viewport(&composition, colors.clone(), [8., 10.], 1.5, 240., 90.)?;
    let out = page.cpu(240, 90, 96. / 72.)?;
    for token in [ColorToken::Text, ColorToken::Interaction, ColorToken::Focus] {
        let c = colors.color(token);
        assert!(
            out.chunks_exact(4).any(|p| p[3] >= 96
                && p[..3]
                    .iter()
                    .zip([c.r, c.g, c.b])
                    .all(|(&a, b)| a.abs_diff(b) <= 2)),
            "missing paint for {token:?}"
        );
    }
    assert_eq!(input.committed(), "中文办公");
    Ok(())
}

#[cfg(windows)]
#[test]
fn real_gpu_iced_and_vello_share_frame_glyphs_clip_and_device_recovery() -> Result<()> {
    use iced_wgpu::{
        core::{
            Color, Font, Pixels, Rectangle, Size,
            renderer::{Quad, Renderer as _},
        },
        graphics::{Shell, Viewport},
        primitive::Renderer as _,
    };
    use wenlan_app::render::take_device_loss;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: false,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    anyhow::ensure!(
        info.device_type != wgpu::DeviceType::Cpu,
        "hardware GPU required; software adapter was {}",
        info.name
    );
    eprintln!(
        "hardware adapter: {} {:?}, driver {} {}",
        info.name, info.backend, info.driver, info.driver_info
    );
    let frame = sample(true)?;
    let new_renderer = || -> Result<_> {
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
        let format = if iced_wgpu::graphics::color::GAMMA_CORRECTION {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let engine = iced_wgpu::Engine::new(
            &adapter,
            device.clone(),
            queue,
            format,
            None,
            Shell::headless(),
        );
        Ok((
            device,
            iced_wgpu::Renderer::new(engine, Font::default(), Pixels(16.)),
        ))
    };
    let capture =
        |renderer: &mut iced_wgpu::Renderer, frame: &Frame, dpi: u32| -> Result<Vec<u8>> {
            let viewport = Viewport::with_physical_size(Size::new(120 * dpi, 74 * dpi), dpi as f32);
            renderer.reset(Rectangle {
                x: 0.,
                y: 0.,
                width: 120.,
                height: 74.,
            });
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle {
                        x: 0.,
                        y: 0.,
                        width: 120.,
                        height: 74.,
                    },
                    ..Default::default()
                },
                Color::from_rgb8(30, 64, 175),
            );
            renderer.draw_primitive(
                Rectangle {
                    x: 9.,
                    y: 7.,
                    width: 96.,
                    height: 60.,
                },
                frame.primitive(1.),
            );
            let rgba = renderer.screenshot(&viewport, Color::BLACK);
            anyhow::ensure!(
                frame.graphics_error().is_none(),
                "{:?}",
                frame.graphics_error()
            );
            Ok(rgba)
        };
    let (device, mut renderer) = new_renderer()?;
    for dpi in [1u32, 2] {
        let gpu = capture(&mut renderer, &frame, dpi)?;
        let w = (120 * dpi) as usize;
        let cpu = frame.cpu((96 * dpi) as u16, (60 * dpi) as u16, dpi.into())?;
        let rgb = [30, 64, 175, 255];
        assert_eq!(px(&gpu, w, 2, 2), rgb);
        let d = dpi as usize;
        assert_eq!(px(&gpu, w, 103 * d, 61 * d), rgb);
        let mut bad = 0;
        let mut ink = [0usize; 2];
        let mut worst = 0;
        for y in 0..56 * d {
            for x in 0..88 * d {
                let a = px(&gpu, w, 9 * d + x, 7 * d + y);
                let b = px(&cpu, 96 * d, x, y);
                let diff = (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap();
                worst = worst.max(diff);
                if diff > 6 {
                    bad += 1;
                }
                if y >= 23 * d && y < 51 * d && x >= 5 * d && x < 50 * d && a[0] < 100 {
                    ink[usize::from(x >= 28 * d)] += 1;
                }
            }
        }
        assert!(
            ink.iter().all(|&n| n > 25 * d * d),
            "missing CJK glyph ink: {ink:?}"
        );
        eprintln!(
            "dpi {dpi} interior {} pixels, >6 per-channel: {bad}, worst {worst}, glyph ink {ink:?}",
            88 * 56 * d * d
        );
        assert!(
            bad < 15 * d * d,
            "CPU/GPU differ in {bad} pixels, max {worst}"
        );
        save_evidence("gpu-iced", dpi, 120, 74, &gpu)?;
        save_evidence("cpu", dpi, 96, 60, &cpu)?;
    }
    let mut text = wenlan_app::editor::TextEngine::new();
    let emoji = wenlan_app::editor::Editor::new("中👩‍💻🌿文").scene(&mut text, 128., 20.);
    let (mut dl, assets) = wenlan_app::render::editor_list(&emoji)?;
    dl.items.insert(
        0,
        DrawItem {
            command: fill(rect(0., 0., 96., 60.), Paint::Theme(ColorToken::Paper)),
            anchor: None,
        },
    );
    let emoji = Frame::new(
        Arc::new(dl),
        Arc::new(assets),
        Theme::corporate_clean_light(),
    )?;
    for dpi in [1u32, 2] {
        let d = dpi as usize;
        let gpu = capture(&mut renderer, &emoji, dpi)?;
        let cpu = emoji.cpu((96 * d) as u16, (60 * d) as u16, dpi.into())?;
        let mut colored = 0;
        for y in 0..60 * d {
            for x in 0..96 * d {
                let c = px(&cpu, 96 * d, x, y);
                let g = px(&gpu, 120 * d, x + 9 * d, y + 7 * d);
                assert!(
                    g.iter().zip(c).all(|(&a, b)| a.abs_diff(b) <= 6),
                    "color glyph mismatch at {x},{y}: {g:?} / {c:?}"
                );
                if c[0].saturating_sub(c[2]) > 48 || c[1].saturating_sub(c[0]) > 40 {
                    colored += 1;
                }
            }
        }
        assert!(
            colored > 25 * d * d,
            "missing colored emoji on both renderers"
        );
        save_evidence("emoji-gpu-iced", dpi, 120, 74, &gpu)?;
        save_evidence("emoji-cpu", dpi, 96, 60, &cpu)?;
    }
    device.destroy();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    assert!(
        take_device_loss().is_some(),
        "the registered loss callback must reach the host"
    );
    drop(renderer);
    let (_restored, mut renderer) = new_renderer()?;
    let rgba = capture(&mut renderer, &frame, 1)?;
    assert_eq!(px(&rgba, 120, 51, 16), [16, 124, 65, 255]);
    Ok(())
}
