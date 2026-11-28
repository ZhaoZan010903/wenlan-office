use super::document::Sheet;
use std::io;
use wenlan_pdf::{Point, geometry::Viewport, tiles::PixelRect};
const GUTTER: f64 = 12.;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    FitWidth,
    FitPage,
    Percent(u16),
}
impl std::fmt::Display for Zoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FitWidth => f.write_str("适合页宽"),
            Self::FitPage => f.write_str("整页"),
            Self::Percent(value) => write!(f, "{value}%"),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Placement {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}
#[derive(Default)]
pub(super) struct Layout {
    pub pages: Vec<Placement>,
    pub viewport: [f64; 2],
    pub offset: [f64; 2],
    total: [f64; 2],
}
impl Layout {
    pub fn arrange(&mut self, sheets: &[Sheet], size: [f64; 2], zoom: Zoom) -> io::Result<()> {
        let width = size[0].max(32.);
        let height = size[1].max(32.);
        self.pages.clear();
        let mut y = GUTTER;
        let mut wide = width;
        for sheet in sheets {
            let geo = sheet.source.pdf.page(sheet.index)?.geometry;
            let scale = match zoom {
                Zoom::Percent(p) => f64::from(p.clamp(50, 400)) / 75.,
                Zoom::FitWidth => geo.fit_width((width - 2. * GUTTER).max(1.), sheet.turn)?,
                Zoom::FitPage => geo.fit_page(
                    (width - 2. * GUTTER).max(1.),
                    (height - 2. * GUTTER).max(1.),
                    sheet.turn,
                )?,
            };
            let vp = geo.viewport(scale, sheet.turn, Point { x: 0., y: 0. })?;
            wide = wide.max(vp.width + 2. * GUTTER);
            self.pages.push(Placement {
                x: 0.,
                y,
                width: vp.width,
                height: vp.height,
                scale,
            });
            y += vp.height + GUTTER;
        }
        for p in &mut self.pages {
            p.x = (wide - p.width) / 2.;
        }
        self.total = [wide, y];
        self.viewport = [width, height];
        self.clamp();
        Ok(())
    }
    pub fn clamp(&mut self) {
        for i in 0..2 {
            self.offset[i] = self.offset[i].clamp(0., (self.total[i] - self.viewport[i]).max(0.));
        }
    }
    pub fn scroll(&mut self, dx: f64, dy: f64) {
        self.offset[0] += dx;
        self.offset[1] += dy;
        self.clamp();
    }
    pub fn goto(&mut self, i: usize) {
        if let Some(p) = self.pages.get(i) {
            self.offset[1] = (p.y - GUTTER).max(0.);
            self.clamp();
        }
    }
    pub fn center_page(&self) -> usize {
        self.pages
            .partition_point(|p| p.y + p.height < self.offset[1] + self.viewport[1] * 0.35)
            .min(self.pages.len().saturating_sub(1))
    }
    pub fn visible(&self) -> std::ops::Range<usize> {
        let lo = self
            .pages
            .partition_point(|p| p.y + p.height < self.offset[1]);
        let hi = self
            .pages
            .partition_point(|p| p.y < self.offset[1] + self.viewport[1]);
        lo..hi
    }
    pub fn at(&self, x: f64, y: f64) -> Option<usize> {
        let ay = y + self.offset[1];
        let ax = x + self.offset[0];
        let i = self.pages.partition_point(|p| p.y + p.height < ay);
        self.pages
            .get(i)
            .filter(|p| p.y <= ay && p.x <= ax && ax <= p.x + p.width)
            .map(|_| i)
    }
    pub fn transform(&self, s: &[Sheet], i: usize) -> io::Result<Viewport> {
        let p = self
            .pages
            .get(i)
            .ok_or_else(|| super::document::invalid("页面位置不可用"))?;
        let sheet = s
            .get(i)
            .ok_or_else(|| super::document::invalid("页面不可用"))?;
        sheet.source.pdf.page(sheet.index)?.geometry.viewport(
            p.scale,
            sheet.turn,
            Point {
                x: p.x - self.offset[0],
                y: p.y - self.offset[1],
            },
        )
    }
    pub fn area(&self, p: &Placement, dpi: f64) -> PixelRect {
        let x = ((self.offset[0] - p.x).max(0.) * dpi).floor() as u32;
        let y = ((self.offset[1] - p.y).max(0.) * dpi).floor() as u32;
        let right =
            ((self.offset[0] + self.viewport[0] - p.x).clamp(0., p.width) * dpi).ceil() as u32;
        let bottom =
            ((self.offset[1] + self.viewport[1] - p.y).clamp(0., p.height) * dpi).ceil() as u32;
        PixelRect {
            x,
            y,
            width: right.saturating_sub(x),
            height: bottom.saturating_sub(y),
        }
    }
}
