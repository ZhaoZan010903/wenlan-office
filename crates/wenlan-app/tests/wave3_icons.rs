use iced::{Color, Font, Pixels, Rectangle, Renderer, Size};
use iced_wgpu::core::{
    renderer::{Headless, Renderer as _},
    svg::{Renderer as _, Svg},
};
use wenlan_app::ui::UiIcon;

#[test]
fn every_registered_svg_loads_and_paints_visible_artwork() {
    let mut renderer = pollster::block_on(Renderer::new(
        Font::default(),
        Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(32, 32);
    let rect = Rectangle::with_size(Size::new(32., 32.));
    assert_eq!(UiIcon::ALL.len(), 143);
    let mut artwork = std::collections::HashSet::new();
    for &icon in UiIcon::ALL {
        assert!(
            artwork.insert(icon.svg_bytes()),
            "duplicate artwork {icon:?}"
        );
        let handle = icon.handle();
        let dimensions = renderer.measure_svg(&handle);
        assert!(
            dimensions.width > 1 && dimensions.height > 1,
            "invalid natural size {icon:?}"
        );
        renderer.reset(rect);
        renderer.draw_svg(Svg::new(handle).color(Color::BLACK), rect, rect);
        let pixels = renderer.screenshot(size, 1., Color::WHITE);
        assert!(
            pixels.chunks_exact(4).filter(|px| px[0] < 195).count() > 8,
            "empty icon {icon:?}"
        );
    }
}
