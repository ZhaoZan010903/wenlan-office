//! Coordinate conversion between unrotated PDF default user space and display pixels.
use crate::invalid;
use std::io;
use wenlan_model::drawing::{Point, Rect};

/// Top-left, top-right, bottom-left, bottom-right in reading direction.
/// Baseline direction need not be parallel to either page axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub points: [Point; 4],
}
impl Quad {
    pub fn bounds(self) -> Rect {
        let [first, rest @ ..] = self.points;
        let (mut left, mut right, mut bottom, mut top) = (first.x, first.x, first.y, first.y);
        for point in rest {
            left = left.min(point.x);
            right = right.max(point.x);
            bottom = bottom.min(point.y);
            top = top.max(point.y);
        }
        Rect {
            x: left,
            y: bottom,
            width: right - left,
            height: top - bottom,
        }
    }

    pub fn contains(self, point: Point) -> bool {
        let [a, b, c, d] = self.points;
        let polygon = [a, b, d, c];
        let mut positive = false;
        let mut negative = false;
        for i in 0..4 {
            let p = polygon[i];
            let q = polygon[(i + 1) % 4];
            let side = (q.x - p.x) * (point.y - p.y) - (q.y - p.y) * (point.x - p.x);
            if !side.is_finite() {
                return false;
            }
            positive |= side > 0.0;
            negative |= side < 0.0;
        }
        positive != negative && (b.x - a.x) * (c.y - a.y) != (b.y - a.y) * (c.x - a.x)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageGeometry {
    /// The page's inherited MediaBox, in raw PDF coordinates.
    pub media: Rect,
    /// CropBox, or MediaBox if no CropBox was specified.
    pub crop: Rect,
    /// Intrinsic clockwise page rotation, normalized to 0/90/180/270.
    pub rotation: u16,
    /// Physical size of one raw unit in 1/72 inch.
    pub user_unit: f64,
}
impl PageGeometry {
    pub fn effective_crop(self) -> io::Result<Rect> {
        for r in [self.media, self.crop] {
            if r.width <= 0.0
                || r.height <= 0.0
                || ![r.x, r.y, r.width, r.height, r.x + r.width, r.y + r.height]
                    .into_iter()
                    .all(f64::is_finite)
            {
                return Err(invalid("invalid PDF page box"));
            }
        }
        let x = self.media.x.max(self.crop.x);
        let y = self.media.y.max(self.crop.y);
        let right = (self.media.x + self.media.width).min(self.crop.x + self.crop.width);
        let top = (self.media.y + self.media.height).min(self.crop.y + self.crop.height);
        if x >= right || y >= top {
            return Err(invalid("PDF CropBox does not intersect MediaBox"));
        }
        Ok(Rect {
            x,
            y,
            width: right - x,
            height: top - y,
        })
    }

    /// Scale is pixels per typographic point. Origin is the top-left in display
    /// pixels, after scrolling or placing this page in a document view.
    pub fn viewport(self, scale: f64, extra_clockwise: u16, origin: Point) -> io::Result<Viewport> {
        if !matches!(self.rotation, 0 | 90 | 180 | 270)
            || !matches!(extra_clockwise, 0 | 90 | 180 | 270)
        {
            return Err(invalid("PDF rotation must be a clockwise quarter turn"));
        }
        if !(scale.is_finite()
            && scale > 0.0
            && origin.x.is_finite()
            && origin.y.is_finite()
            && self.user_unit > 0.0
            && self.user_unit <= 75_000.0)
        {
            return Err(invalid("invalid PDF scale, viewport or UserUnit"));
        }
        let crop = self.effective_crop()?;
        let unit = scale * self.user_unit;
        let rotation = (self.rotation + extra_clockwise) % 360;
        let (w, h) = if rotation == 90 || rotation == 270 {
            (crop.height, crop.width)
        } else {
            (crop.width, crop.height)
        };
        let viewport = Viewport {
            crop,
            unit,
            rotation,
            origin,
            width: w * unit,
            height: h * unit,
        };
        if ![viewport.width, viewport.height, 1.0 / unit]
            .into_iter()
            .all(|n| n.is_finite() && n > 0.0)
            || !viewport.coefficients().into_iter().all(f64::is_finite)
        {
            return Err(invalid("PDF viewport transform is out of range"));
        }
        Ok(viewport)
    }

    pub fn fit_width(self, pixels: f64, extra_clockwise: u16) -> io::Result<f64> {
        let size = self.viewport(1.0, extra_clockwise, Point { x: 0.0, y: 0.0 })?;
        positive(pixels / size.width)
    }
    pub fn fit_page(self, width: f64, height: f64, extra_clockwise: u16) -> io::Result<f64> {
        let size = self.viewport(1.0, extra_clockwise, Point { x: 0.0, y: 0.0 })?;
        Ok(positive(width / size.width)?.min(positive(height / size.height)?))
    }
}
fn positive(scale: f64) -> io::Result<f64> {
    if scale.is_finite() && scale > 0.0 {
        Ok(scale)
    } else {
        Err(invalid("invalid target viewport size"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    crop: Rect,
    unit: f64,
    rotation: u16,
    origin: Point,
    /// Rotated, cropped extents in display pixels before rounding for raster use.
    pub width: f64,
    pub height: f64,
}
impl Viewport {
    pub fn to_view(self, p: Point) -> Point {
        let x = p.x - self.crop.x;
        let y = p.y - self.crop.y;
        let (u, v) = match self.rotation {
            0 => (x, self.crop.height - y),
            90 => (y, x),
            180 => (self.crop.width - x, y),
            _ => (self.crop.height - y, self.crop.width - x),
        };
        Point {
            x: self.origin.x + u * self.unit,
            y: self.origin.y + v * self.unit,
        }
    }
    pub fn to_pdf(self, p: Point) -> Point {
        let u = (p.x - self.origin.x) / self.unit;
        let v = (p.y - self.origin.y) / self.unit;
        let (x, y) = match self.rotation {
            0 => (u, self.crop.height - v),
            90 => (v, u),
            180 => (self.crop.width - u, v),
            _ => (self.crop.width - v, self.crop.height - u),
        };
        Point {
            x: self.crop.x + x,
            y: self.crop.y + y,
        }
    }
    pub fn to_view_quad(self, q: Quad) -> Quad {
        Quad {
            points: q.points.map(|p| self.to_view(p)),
        }
    }
    pub fn to_pdf_quad(self, q: Quad) -> Quad {
        Quad {
            points: q.points.map(|p| self.to_pdf(p)),
        }
    }

    /// Affine coefficients [a,b,c,d,e,f] for x'=ax+cy+e, y'=bx+dy+f.
    pub fn coefficients(self) -> [f64; 6] {
        let s = self.unit;
        let (a, b, c, d) = match self.rotation {
            0 => (s, 0., 0., -s),
            90 => (0., s, s, 0.),
            180 => (-s, 0., 0., s),
            _ => (0., -s, -s, 0.),
        };
        let t = self.to_view(Point { x: 0., y: 0. });
        [a, b, c, d, t.x, t.y]
    }
}
