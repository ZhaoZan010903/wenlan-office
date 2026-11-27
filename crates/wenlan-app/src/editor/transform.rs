use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
impl Box2 {
    pub fn union(self, b: Self) -> Self {
        let (x, y) = (self.x.min(b.x), self.y.min(b.y));
        Self {
            x,
            y,
            width: (self.x + self.width).max(b.x + b.width) - x,
            height: (self.y + self.height).max(b.y + b.height) - y,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaneTransform {
    /// Window logical DIP before document scaling.
    pub origin: [f32; 2],
    /// Offsets in unscaled document DIP.
    pub scroll: [f32; 2],
    pub frozen_inset: [f32; 2],
    pub fixed_axis: [bool; 2],
    pub zoom: f32,
    pub dpi: f32,
    /// Physical screen coordinates of the client origin; monitors can be negative.
    pub screen_origin: [i32; 2],
}
impl Default for PaneTransform {
    fn default() -> Self {
        Self {
            origin: [0.; 2],
            scroll: [0.; 2],
            frozen_inset: [0.; 2],
            fixed_axis: [false; 2],
            zoom: 1.,
            dpi: 1.,
            screen_origin: [0; 2],
        }
    }
}
impl PaneTransform {
    fn offset(self, i: usize) -> f32 {
        if self.fixed_axis[i] {
            0.
        } else {
            self.frozen_inset[i] - self.scroll[i]
        }
    }
    pub fn to_window(self, p: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| self.origin[i] + self.zoom * (p[i] + self.offset(i)))
    }
    pub fn from_window(self, p: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (p[i] - self.origin[i]) / self.zoom - self.offset(i))
    }
    pub fn to_client_px(self, r: Box2) -> Box2 {
        let [x, y] = self.to_window([r.x, r.y]);
        let scale = self.zoom * self.dpi;
        Box2 {
            x: x * self.dpi,
            y: y * self.dpi,
            width: r.width * scale,
            height: r.height * scale,
        }
    }
    pub fn to_screen_px(self, r: Box2) -> Box2 {
        let mut r = self.to_client_px(r);
        r.x += self.screen_origin[0] as f32;
        r.y += self.screen_origin[1] as f32;
        r
    }
    pub fn from_screen_px(self, p: [f32; 2]) -> [f32; 2] {
        self.from_window(std::array::from_fn(|i| {
            (p[i] - self.screen_origin[i] as f32) / self.dpi
        }))
    }
}
