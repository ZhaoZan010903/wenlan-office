//! PresentationML vector graphics painters: 30+ preset geometries, custom Bézier paths,
//! clipped linear gradients, dashed strokes, connector arrowheads, aligned/anchored text boxes,
//! and embedded vector charts (Column/Bar/Line/Area/Pie).
use super::{item, line_items, path_item, poly, rect_path, run_style};
use crate::shaping::{ShapedLine, Shaper, TextStyle};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::io;
use wenlan_model::{document::TextRun, drawing::*};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CustomPathOp {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    QuadTo(f64, f64, f64, f64),
    CubicTo(f64, f64, f64, f64, f64, f64),
    Close,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DashKind {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VAnchor {
    #[default]
    Top,
    Middle,
    Bottom,
}

pub struct AlignedParagraph<'a> {
    pub runs: &'a [TextRun],
    pub align: HAlign,
    pub default_size_pt: f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChartKind {
    Column,
    Bar,
    Line,
    Pie,
    Area,
}

pub struct ChartSeriesData<'a> {
    pub name: &'a str,
    pub color: Rgba,
    pub categories: &'a [String],
    pub values: &'a [f64],
}

/// Build a rotation + optional flip transform about the center of `r`.
pub fn center_transform(
    r: Rect,
    rotation_deg: f64,
    flip_h: bool,
    flip_v: bool,
) -> Option<Transform> {
    if rotation_deg.abs() < 1e-6 && !flip_h && !flip_v {
        return None;
    }
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    let sx = if flip_h { -1.0 } else { 1.0 };
    let sy = if flip_v { -1.0 } else { 1.0 };
    let (s, c) = rotation_deg.to_radians().sin_cos();
    // Apply flip in local centered coordinates, then rotate by rotation_deg around (cx, cy):
    // M = T(cx, cy) * R(rot) * S(sx, sy) * T(-cx, -cy)
    let a = c * sx;
    let b = s * sx;
    let cc = -s * sy;
    let d = c * sy;
    let e = cx - a * cx - cc * cy;
    let f = cy - b * cx - d * cy;
    Some(Transform {
        a,
        b,
        c: cc,
        d,
        e,
        f,
    })
}

/// Build a valid vector `Path` for 30+ PowerPoint `a:prstGeom` preset geometries.
pub fn preset_shape_path(preset: &str, r: Rect, adj: Option<f64>) -> Path {
    let (x, y, w, h) = (r.x, r.y, r.width.max(0.01), r.height.max(0.01));
    let at = |u: f64, v: f64| Point {
        x: x + u * w,
        y: y + v * h,
    };
    let a = adj.unwrap_or(0.16667).clamp(0.0, 0.5);
    match preset {
        "ellipse" | "oval" => ellipse_path(r),
        "roundRect" => rounded_rect_path(r, a, [true, true, true, true]),
        "round1Rect" => rounded_rect_path(r, a, [false, true, false, false]),
        "round2SameRect" => rounded_rect_path(r, a, [true, true, false, false]),
        "round2DiagRect" => rounded_rect_path(r, a, [true, false, true, false]),
        "flowChartTerminator" => rounded_rect_path(r, 0.5, [true, true, true, true]),
        "snip1Rect" => {
            let d = a * w.min(h);
            poly(&[
                (x, y),
                (x + w - d, y),
                (x + w, y + d),
                (x + w, y + h),
                (x, y + h),
            ])
        }
        "snip2SameRect" => {
            let d = a * w.min(h);
            poly(&[
                (x + d, y),
                (x + w - d, y),
                (x + w, y + d),
                (x + w, y + h),
                (x, y + h),
                (x, y + d),
            ])
        }
        "snip2DiagRect" => {
            let d = a * w.min(h);
            poly(&[
                (x + d, y),
                (x + w, y),
                (x + w, y + h - d),
                (x + w - d, y + h),
                (x, y + h),
                (x, y + d),
            ])
        }
        "triangle" | "isoscelesTriangle" => {
            let apex = adj.unwrap_or(0.5).clamp(0.0, 1.0);
            poly(&[(x + w * apex, y), (x + w, y + h), (x, y + h)])
        }
        "rtTriangle" => poly(&[(x, y), (x + w, y + h), (x, y + h)]),
        "diamond" | "flowChartDecision" => poly(&[
            (x + w * 0.5, y),
            (x + w, y + h * 0.5),
            (x + w * 0.5, y + h),
            (x, y + h * 0.5),
        ]),
        "parallelogram" | "flowChartInputOutput" => {
            let s = adj.unwrap_or(0.22).clamp(0.0, 0.45);
            poly(&[
                (x + w * s, y),
                (x + w, y),
                (x + w * (1.0 - s), y + h),
                (x, y + h),
            ])
        }
        "trapezoid" => {
            let s = adj.unwrap_or(0.2).clamp(0.0, 0.45);
            poly(&[
                (x + w * s, y),
                (x + w * (1.0 - s), y),
                (x + w, y + h),
                (x, y + h),
            ])
        }
        "pentagon" => regular_polygon(r, 5, -FRAC_PI_2),
        "hexagon" | "flowChartPreparation" => {
            let s = adj.unwrap_or(0.25).clamp(0.05, 0.45);
            poly(&[
                (x + w * s, y),
                (x + w * (1.0 - s), y),
                (x + w, y + h * 0.5),
                (x + w * (1.0 - s), y + h),
                (x + w * s, y + h),
                (x, y + h * 0.5),
            ])
        }
        "heptagon" => regular_polygon(r, 7, -FRAC_PI_2),
        "octagon" => {
            let d = adj.unwrap_or(0.2929).clamp(0.05, 0.45) * w.min(h);
            poly(&[
                (x + d, y),
                (x + w - d, y),
                (x + w, y + d),
                (x + w, y + h - d),
                (x + w - d, y + h),
                (x + d, y + h),
                (x, y + h - d),
                (x, y + d),
            ])
        }
        "decagon" => regular_polygon(r, 10, -FRAC_PI_2),
        "dodecagon" => regular_polygon(r, 12, -FRAC_PI_2),
        "homePlate" => {
            let tip = (adj.unwrap_or(0.25).clamp(0.05, 0.5) * w).min(h * 0.75);
            poly(&[
                (x, y),
                (x + w - tip, y),
                (x + w, y + h * 0.5),
                (x + w - tip, y + h),
                (x, y + h),
            ])
        }
        "chevron" => {
            let tip = (adj.unwrap_or(0.25).clamp(0.05, 0.45) * w).min(h * 0.75);
            poly(&[
                (x, y),
                (x + w - tip, y),
                (x + w, y + h * 0.5),
                (x + w - tip, y + h),
                (x, y + h),
                (x + tip, y + h * 0.5),
            ])
        }
        "rightArrow" | "stripedRightArrow" => poly(&[
            (x, y + h * 0.25),
            (x + w * 0.65, y + h * 0.25),
            (x + w * 0.65, y),
            (x + w, y + h * 0.5),
            (x + w * 0.65, y + h),
            (x + w * 0.65, y + h * 0.75),
            (x, y + h * 0.75),
        ]),
        "notchedRightArrow" => poly(&[
            (x, y + h * 0.25),
            (x + w * 0.65, y + h * 0.25),
            (x + w * 0.65, y),
            (x + w, y + h * 0.5),
            (x + w * 0.65, y + h),
            (x + w * 0.65, y + h * 0.75),
            (x, y + h * 0.75),
            (x + w * 0.16, y + h * 0.5),
        ]),
        "leftArrow" => poly(&[
            (x + w, y + h * 0.25),
            (x + w * 0.35, y + h * 0.25),
            (x + w * 0.35, y),
            (x, y + h * 0.5),
            (x + w * 0.35, y + h),
            (x + w * 0.35, y + h * 0.75),
            (x + w, y + h * 0.75),
        ]),
        "upArrow" => poly(&[
            (x + w * 0.5, y),
            (x + w, y + h * 0.35),
            (x + w * 0.75, y + h * 0.35),
            (x + w * 0.75, y + h),
            (x + w * 0.25, y + h),
            (x + w * 0.25, y + h * 0.35),
            (x, y + h * 0.35),
        ]),
        "downArrow" => poly(&[
            (x + w * 0.25, y),
            (x + w * 0.75, y),
            (x + w * 0.75, y + h * 0.65),
            (x + w, y + h * 0.65),
            (x + w * 0.5, y + h),
            (x, y + h * 0.65),
            (x + w * 0.25, y + h * 0.65),
        ]),
        "leftRightArrow" => poly(&[
            (x, y + h * 0.5),
            (x + w * 0.25, y),
            (x + w * 0.25, y + h * 0.25),
            (x + w * 0.75, y + h * 0.25),
            (x + w * 0.75, y),
            (x + w, y + h * 0.5),
            (x + w * 0.75, y + h),
            (x + w * 0.75, y + h * 0.75),
            (x + w * 0.25, y + h * 0.75),
            (x + w * 0.25, y + h),
        ]),
        "upDownArrow" => poly(&[
            (x + w * 0.5, y),
            (x + w, y + h * 0.25),
            (x + w * 0.75, y + h * 0.25),
            (x + w * 0.75, y + h * 0.75),
            (x + w, y + h * 0.75),
            (x + w * 0.5, y + h),
            (x, y + h * 0.75),
            (x + w * 0.25, y + h * 0.75),
            (x + w * 0.25, y + h * 0.25),
            (x, y + h * 0.25),
        ]),
        "plus" | "mathPlus" => {
            let t = adj.unwrap_or(0.25).clamp(0.1, 0.45);
            poly(&[
                (x + w * t, y),
                (x + w * (1.0 - t), y),
                (x + w * (1.0 - t), y + h * t),
                (x + w, y + h * t),
                (x + w, y + h * (1.0 - t)),
                (x + w * (1.0 - t), y + h * (1.0 - t)),
                (x + w * (1.0 - t), y + h),
                (x + w * t, y + h),
                (x + w * t, y + h * (1.0 - t)),
                (x, y + h * (1.0 - t)),
                (x, y + h * t),
                (x + w * t, y + h * t),
            ])
        }
        "star4" => star_polygon(r, 4, 0.35),
        "star5" => star_polygon(r, 5, 0.382),
        "star6" => star_polygon(r, 6, 0.5),
        "star8" => star_polygon(r, 8, 0.42),
        "donut" => donut_path(r, adj.unwrap_or(0.25).clamp(0.05, 0.45)),
        "wedgeRectCallout" | "wedgeRoundRectCallout" | "wedgeEllipseCallout" => poly(&[
            (x, y),
            (x + w, y),
            (x + w, y + h * 0.78),
            (x + w * 0.42, y + h * 0.78),
            (x + w * 0.22, y + h),
            (x + w * 0.26, y + h * 0.78),
            (x, y + h * 0.78),
        ]),
        "flowChartDocument" => Path {
            elements: vec![
                PathElement::Move(at(0.0, 0.0)),
                PathElement::Line(at(1.0, 0.0)),
                PathElement::Line(at(1.0, 0.82)),
                PathElement::Cubic {
                    control1: at(0.65, 0.65),
                    control2: at(0.35, 1.08),
                    to: at(0.0, 0.88),
                },
                PathElement::Close,
            ],
            rule: FillRule::NonZero,
        },
        "cloud" | "cloudCallout" => Path {
            elements: vec![
                PathElement::Move(at(0.25, 0.78)),
                PathElement::Cubic {
                    control1: at(0.04, 0.78),
                    control2: at(0.02, 0.45),
                    to: at(0.18, 0.38),
                },
                PathElement::Cubic {
                    control1: at(0.16, 0.14),
                    control2: at(0.46, 0.04),
                    to: at(0.60, 0.20),
                },
                PathElement::Cubic {
                    control1: at(0.76, 0.08),
                    control2: at(0.98, 0.26),
                    to: at(0.88, 0.48),
                },
                PathElement::Cubic {
                    control1: at(0.98, 0.62),
                    control2: at(0.90, 0.84),
                    to: at(0.72, 0.82),
                },
                PathElement::Cubic {
                    control1: at(0.58, 0.94),
                    control2: at(0.36, 0.92),
                    to: at(0.25, 0.78),
                },
                PathElement::Close,
            ],
            rule: FillRule::NonZero,
        },
        "heart" => Path {
            elements: vec![
                PathElement::Move(at(0.5, 0.95)),
                PathElement::Cubic {
                    control1: at(0.08, 0.65),
                    control2: at(0.0, 0.25),
                    to: at(0.26, 0.12),
                },
                PathElement::Cubic {
                    control1: at(0.40, 0.05),
                    control2: at(0.5, 0.20),
                    to: at(0.5, 0.32),
                },
                PathElement::Cubic {
                    control1: at(0.5, 0.20),
                    control2: at(0.60, 0.05),
                    to: at(0.74, 0.12),
                },
                PathElement::Cubic {
                    control1: at(1.0, 0.25),
                    control2: at(0.92, 0.65),
                    to: at(0.5, 0.95),
                },
                PathElement::Close,
            ],
            rule: FillRule::NonZero,
        },
        "line" | "straightConnector1" => Path {
            elements: vec![
                PathElement::Move(at(0.0, 0.0)),
                PathElement::Line(at(1.0, 1.0)),
            ],
            rule: FillRule::NonZero,
        },
        "bentConnector2" => Path {
            elements: vec![
                PathElement::Move(at(0.0, 0.0)),
                PathElement::Line(at(1.0, 0.0)),
                PathElement::Line(at(1.0, 1.0)),
            ],
            rule: FillRule::NonZero,
        },
        "bentConnector3" => Path {
            elements: vec![
                PathElement::Move(at(0.0, 0.0)),
                PathElement::Line(at(0.5, 0.0)),
                PathElement::Line(at(0.5, 1.0)),
                PathElement::Line(at(1.0, 1.0)),
            ],
            rule: FillRule::NonZero,
        },
        "curvedConnector3" => Path {
            elements: vec![
                PathElement::Move(at(0.0, 0.0)),
                PathElement::Cubic {
                    control1: at(0.5, 0.0),
                    control2: at(0.5, 1.0),
                    to: at(1.0, 1.0),
                },
            ],
            rule: FillRule::NonZero,
        },
        "leftBracket" => Path {
            elements: vec![
                PathElement::Move(at(1.0, 0.0)),
                PathElement::Line(at(0.0, 0.0)),
                PathElement::Line(at(0.0, 1.0)),
                PathElement::Line(at(1.0, 1.0)),
            ],
            rule: FillRule::NonZero,
        },
        "rightBracket" => Path {
            elements: vec![
                PathElement::Move(at(0.0, 0.0)),
                PathElement::Line(at(1.0, 0.0)),
                PathElement::Line(at(1.0, 1.0)),
                PathElement::Line(at(0.0, 1.0)),
            ],
            rule: FillRule::NonZero,
        },
        _ => rect_path(r),
    }
}

fn ellipse_path(r: Rect) -> Path {
    rounded_rect_path(r, 0.5, [true, true, true, true])
}

fn rounded_rect_path(r: Rect, adj: f64, corners: [bool; 4]) -> Path {
    let (x, y, w, h) = (r.x, r.y, r.width.max(0.01), r.height.max(0.01));
    let rad = (adj.clamp(0.0, 0.5) * w.min(h)).min(w * 0.5).min(h * 0.5);
    if rad < 1e-4 {
        return rect_path(r);
    }
    let rx = if (adj - 0.5).abs() < 1e-4 && corners == [true, true, true, true] {
        w * 0.5
    } else {
        rad
    };
    let ry = if (adj - 0.5).abs() < 1e-4 && corners == [true, true, true, true] {
        h * 0.5
    } else {
        rad
    };
    let k = 0.5522847498307936;
    let [tl, tr, br, bl] = corners;
    let r_tl = if tl { (rx, ry) } else { (0.0, 0.0) };
    let r_tr = if tr { (rx, ry) } else { (0.0, 0.0) };
    let r_br = if br { (rx, ry) } else { (0.0, 0.0) };
    let r_bl = if bl { (rx, ry) } else { (0.0, 0.0) };

    let mut e = Vec::with_capacity(14);
    e.push(PathElement::Move(Point { x: x + r_tl.0, y }));
    e.push(PathElement::Line(Point {
        x: x + w - r_tr.0,
        y,
    }));
    if tr {
        e.push(PathElement::Cubic {
            control1: Point {
                x: x + w - r_tr.0 + k * r_tr.0,
                y,
            },
            control2: Point {
                x: x + w,
                y: y + r_tr.1 - k * r_tr.1,
            },
            to: Point {
                x: x + w,
                y: y + r_tr.1,
            },
        });
    }
    e.push(PathElement::Line(Point {
        x: x + w,
        y: y + h - r_br.1,
    }));
    if br {
        e.push(PathElement::Cubic {
            control1: Point {
                x: x + w,
                y: y + h - r_br.1 + k * r_br.1,
            },
            control2: Point {
                x: x + w - r_br.0 + k * r_br.0,
                y: y + h,
            },
            to: Point {
                x: x + w - r_br.0,
                y: y + h,
            },
        });
    }
    e.push(PathElement::Line(Point {
        x: x + r_bl.0,
        y: y + h,
    }));
    if bl {
        e.push(PathElement::Cubic {
            control1: Point {
                x: x + r_bl.0 - k * r_bl.0,
                y: y + h,
            },
            control2: Point {
                x,
                y: y + h - r_bl.1 + k * r_bl.1,
            },
            to: Point {
                x,
                y: y + h - r_bl.1,
            },
        });
    }
    e.push(PathElement::Line(Point { x, y: y + r_tl.1 }));
    if tl {
        e.push(PathElement::Cubic {
            control1: Point {
                x,
                y: y + r_tl.1 - k * r_tl.1,
            },
            control2: Point {
                x: x + r_tl.0 - k * r_tl.0,
                y,
            },
            to: Point { x: x + r_tl.0, y },
        });
    }
    e.push(PathElement::Close);
    Path {
        elements: e,
        rule: FillRule::NonZero,
    }
}

fn donut_path(r: Rect, thickness: f64) -> Path {
    let outer = ellipse_path(r);
    let dx = r.width * thickness;
    let dy = r.height * thickness;
    let inner_r = Rect {
        x: r.x + dx,
        y: r.y + dy,
        width: (r.width - 2.0 * dx).max(0.5),
        height: (r.height - 2.0 * dy).max(0.5),
    };
    let mut elements = outer.elements;
    elements.extend(ellipse_path(inner_r).elements);
    Path {
        elements,
        rule: FillRule::EvenOdd,
    }
}

fn regular_polygon(r: Rect, sides: usize, start_angle: f64) -> Path {
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    let rx = r.width * 0.5;
    let ry = r.height * 0.5;
    let pts: Vec<(f64, f64)> = (0..sides)
        .map(|i| {
            let ang = start_angle + TAU * (i as f64 / sides as f64);
            (cx + rx * ang.cos(), cy + ry * ang.sin())
        })
        .collect();
    poly(&pts)
}

fn star_polygon(r: Rect, points: usize, inner_ratio: f64) -> Path {
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    let rx = r.width * 0.5;
    let ry = r.height * 0.5;
    let n = points * 2;
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let ang = -FRAC_PI_2 + TAU * (i as f64 / n as f64);
            let scale = if i % 2 == 0 { 1.0 } else { inner_ratio };
            (cx + rx * scale * ang.cos(), cy + ry * scale * ang.sin())
        })
        .collect();
    poly(&pts)
}

/// Convert parsed DrawingML `<a:custGeom>` operations into a validated `DisplayList` `Path`.
pub fn custom_geometry_path(r: Rect, src_w: f64, src_h: f64, ops: &[CustomPathOp]) -> Option<Path> {
    if src_w <= 0.0 || src_h <= 0.0 || !src_w.is_finite() || !src_h.is_finite() {
        return None;
    }
    let map = |px: f64, py: f64| -> Option<Point> {
        let pt = Point {
            x: r.x + (px / src_w) * r.width,
            y: r.y + (py / src_h) * r.height,
        };
        (pt.x.is_finite() && pt.y.is_finite()).then_some(pt)
    };
    let mut elements = Vec::with_capacity(ops.len());
    let mut has_current = false;
    let mut has_segment = false;
    let mut can_close = false;
    for &op in ops {
        match op {
            CustomPathOp::MoveTo(px, py) => {
                if let Some(p) = map(px, py) {
                    elements.push(PathElement::Move(p));
                    has_current = true;
                    can_close = false;
                }
            }
            CustomPathOp::LineTo(px, py) if has_current => {
                if let Some(p) = map(px, py) {
                    elements.push(PathElement::Line(p));
                    has_segment = true;
                    can_close = true;
                }
            }
            CustomPathOp::QuadTo(cx, cy, px, py) if has_current => {
                if let (Some(c), Some(p)) = (map(cx, cy), map(px, py)) {
                    elements.push(PathElement::Quad { control: c, to: p });
                    has_segment = true;
                    can_close = true;
                }
            }
            CustomPathOp::CubicTo(c1x, c1y, c2x, c2y, px, py) if has_current => {
                if let (Some(c1), Some(c2), Some(p)) = (map(c1x, c1y), map(c2x, c2y), map(px, py)) {
                    elements.push(PathElement::Cubic {
                        control1: c1,
                        control2: c2,
                        to: p,
                    });
                    has_segment = true;
                    can_close = true;
                }
            }
            CustomPathOp::Close if can_close => {
                elements.push(PathElement::Close);
                can_close = false;
            }
            _ => {}
        }
    }
    has_segment.then_some(Path {
        elements,
        rule: FillRule::NonZero,
    })
}

/// Fill any vector `clip` path with a smooth multi-stop DrawingML linear gradient (`angle_deg`
/// clockwise from +X: 0 = left->right, 90 = top->bottom). Works across GPU, software, and PDF.
pub fn fill_linear_gradient(
    list: &mut DisplayList,
    clip: Path,
    bounds: Rect,
    angle_deg: f64,
    stops: &[(f64, Rgba)],
    anchor: Option<SourceAnchor>,
) {
    if stops.is_empty() || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return;
    }
    if stops.len() == 1 {
        list.items.push(path_item(
            clip,
            Some(Paint::Authored(stops[0].1)),
            None,
            anchor,
        ));
        return;
    }
    let cx = bounds.x + bounds.width * 0.5;
    let cy = bounds.y + bounds.height * 0.5;
    let rad = angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let half_len = 0.5 * (bounds.width * c.abs() + bounds.height * s.abs()).max(1.0);
    let half_perp = 0.5 * (bounds.width * s.abs() + bounds.height * c.abs()) + 2.0;

    list.items.push(item(DrawCommand::Save));
    list.items.push(item(DrawCommand::Clip(clip)));
    if angle_deg.rem_euclid(360.0).abs() > 1e-4 {
        list.items.push(item(DrawCommand::Transform(Transform {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: cx - c * cx + s * cy,
            f: cy - s * cx - c * cy,
        })));
    }

    const BANDS: usize = 32;
    let total_len = half_len * 2.0;
    let step = total_len / BANDS as f64;
    let overlap = (step * 0.15).clamp(0.35, 1.2);
    for i in 0..BANDS {
        let t0 = i as f64 / BANDS as f64;
        let t1 = (i + 1) as f64 / BANDS as f64;
        let col = sample_gradient(stops, (t0 + t1) * 0.5);
        let strip = Rect {
            x: cx - half_len + t0 * total_len,
            y: cy - half_perp,
            width: step + if i + 1 < BANDS { overlap } else { 0.0 },
            height: half_perp * 2.0,
        };
        list.items.push(path_item(
            rect_path(strip),
            Some(Paint::Authored(col)),
            None,
            anchor.clone(),
        ));
    }

    list.items.push(item(DrawCommand::Restore));
}

fn sample_gradient(stops: &[(f64, Rgba)], t: f64) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for pair in stops.windows(2) {
        let (p0, c0) = pair[0];
        let (p1, c1) = pair[1];
        if t <= p1 {
            let span = (p1 - p0).max(1e-6);
            let f = ((t - p0) / span).clamp(0.0, 1.0);
            let lerp = |a: u8, b: u8| {
                (f64::from(a) + (f64::from(b) - f64::from(a)) * f)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            return Rgba {
                r: lerp(c0.r, c1.r),
                g: lerp(c0.g, c1.g),
                b: lerp(c0.b, c1.b),
                a: lerp(c0.a, c1.a),
            };
        }
    }
    stops[stops.len() - 1].1
}

/// Stroke a path with solid or dashed styling.
pub fn stroke_path_styled(
    list: &mut DisplayList,
    path: Path,
    color: Rgba,
    width_pt: f64,
    dash: DashKind,
    anchor: Option<SourceAnchor>,
) {
    let width = width_pt.clamp(0.25, 24.0);
    let stroke = Stroke {
        width,
        paint: Paint::Authored(color),
    };
    if dash == DashKind::Solid {
        list.items.push(path_item(path, None, Some(stroke), anchor));
        return;
    }
    let polylines = flatten_path(&path);
    let pattern: &[f64] = match dash {
        DashKind::Solid => &[1000.0],
        DashKind::Dash => &[width * 4.2, width * 2.4],
        DashKind::Dot => &[width * 1.1, width * 2.0],
        DashKind::DashDot => &[width * 4.2, width * 2.0, width * 1.1, width * 2.0],
    };
    let mut elements = Vec::new();
    let mut dashes = 0usize;
    for pts in polylines {
        emit_dashed_polyline(&pts, pattern, &mut elements, &mut dashes);
        if dashes >= 400 {
            break;
        }
    }
    if !elements.is_empty() {
        list.items.push(path_item(
            Path {
                elements,
                rule: FillRule::NonZero,
            },
            None,
            Some(stroke),
            anchor,
        ));
    }
}

/// Paint a connector (`p:cxnSp`) with optional dash pattern and triangular head/tail arrowheads.
#[allow(clippy::too_many_arguments)]
pub fn draw_connector(
    list: &mut DisplayList,
    preset: &str,
    bounds: Rect,
    color: Rgba,
    width_pt: f64,
    dash: DashKind,
    head_arrow: bool,
    tail_arrow: bool,
    anchor: Option<SourceAnchor>,
) {
    let (x, y, w, h) = (bounds.x, bounds.y, bounds.width, bounds.height);
    if w.abs() < 1e-3 && h.abs() < 1e-3 {
        return;
    }
    let mut pts: Vec<Point> = match preset {
        "bentConnector2" => vec![
            Point { x, y },
            Point { x: x + w, y },
            Point { x: x + w, y: y + h },
        ],
        "bentConnector3" => vec![
            Point { x, y },
            Point { x: x + w * 0.5, y },
            Point {
                x: x + w * 0.5,
                y: y + h,
            },
            Point { x: x + w, y: y + h },
        ],
        "curvedConnector3" => sample_cubic(
            Point { x, y },
            Point { x: x + w * 0.5, y },
            Point {
                x: x + w * 0.5,
                y: y + h,
            },
            Point { x: x + w, y: y + h },
            16,
        ),
        _ => vec![Point { x, y }, Point { x: x + w, y: y + h }],
    };
    if pts.len() < 2 {
        return;
    }

    let arrow_len = (width_pt * 3.4).clamp(6.0, 18.0);
    let arrow_half_w = arrow_len * 0.45;
    let start_pt = pts[0];
    let start_dir = first_unit_dir(&pts);
    let end_pt = *pts.last().unwrap();
    let end_dir = last_unit_dir(&pts);

    // Pull line endpoints slightly back from arrowhead tips so blunt caps stay hidden.
    if head_arrow && let Some((ux, uy)) = start_dir {
        pts[0] = Point {
            x: start_pt.x + ux * arrow_len * 0.65,
            y: start_pt.y + uy * arrow_len * 0.65,
        };
    }
    if tail_arrow && let Some((ux, uy)) = end_dir {
        let last = pts.len() - 1;
        pts[last] = Point {
            x: end_pt.x - ux * arrow_len * 0.65,
            y: end_pt.y - uy * arrow_len * 0.65,
        };
    }

    let mut elements = Vec::with_capacity(pts.len());
    elements.push(PathElement::Move(pts[0]));
    for &p in &pts[1..] {
        elements.push(PathElement::Line(p));
    }
    stroke_path_styled(
        list,
        Path {
            elements,
            rule: FillRule::NonZero,
        },
        color,
        width_pt,
        dash,
        anchor.clone(),
    );

    if head_arrow && let Some((ux, uy)) = start_dir {
        let tip = start_pt;
        let base = Point {
            x: tip.x + ux * arrow_len,
            y: tip.y + uy * arrow_len,
        };
        let (nx, ny) = (-uy, ux);
        let arrow = poly(&[
            (tip.x, tip.y),
            (base.x + nx * arrow_half_w, base.y + ny * arrow_half_w),
            (base.x - nx * arrow_half_w, base.y - ny * arrow_half_w),
        ]);
        list.items.push(path_item(
            arrow,
            Some(Paint::Authored(color)),
            None,
            anchor.clone(),
        ));
    }
    if tail_arrow && let Some((ux, uy)) = end_dir {
        let tip = end_pt;
        let base = Point {
            x: tip.x - ux * arrow_len,
            y: tip.y - uy * arrow_len,
        };
        let (nx, ny) = (-uy, ux);
        let arrow = poly(&[
            (tip.x, tip.y),
            (base.x + nx * arrow_half_w, base.y + ny * arrow_half_w),
            (base.x - nx * arrow_half_w, base.y - ny * arrow_half_w),
        ]);
        list.items
            .push(path_item(arrow, Some(Paint::Authored(color)), None, anchor));
    }
}

fn first_unit_dir(pts: &[Point]) -> Option<(f64, f64)> {
    for p in &pts[1..] {
        let dx = p.x - pts[0].x;
        let dy = p.y - pts[0].y;
        let len = dx.hypot(dy);
        if len > 1e-4 {
            return Some((dx / len, dy / len));
        }
    }
    None
}

fn last_unit_dir(pts: &[Point]) -> Option<(f64, f64)> {
    let end = *pts.last()?;
    for p in pts[..pts.len() - 1].iter().rev() {
        let dx = end.x - p.x;
        let dy = end.y - p.y;
        let len = dx.hypot(dy);
        if len > 1e-4 {
            return Some((dx / len, dy / len));
        }
    }
    None
}

fn flatten_path(path: &Path) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut start = None;
    let mut last = Point { x: 0.0, y: 0.0 };
    for el in &path.elements {
        match el.clone() {
            PathElement::Move(p) => {
                if cur.len() >= 2 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
                cur.push(p);
                start = Some(p);
                last = p;
            }
            PathElement::Line(p) => {
                cur.push(p);
                last = p;
            }
            PathElement::Quad { control, to } => {
                for i in 1..=8 {
                    let t = i as f64 / 8.0;
                    let mt = 1.0 - t;
                    let pt = Point {
                        x: mt * mt * last.x + 2.0 * mt * t * control.x + t * t * to.x,
                        y: mt * mt * last.y + 2.0 * mt * t * control.y + t * t * to.y,
                    };
                    cur.push(pt);
                }
                last = to;
            }
            PathElement::Cubic {
                control1,
                control2,
                to,
            } => {
                let sampled = sample_cubic(last, control1, control2, to, 10);
                cur.extend_from_slice(&sampled[1..]);
                last = to;
            }
            PathElement::Close => {
                if let Some(s) = start {
                    cur.push(s);
                }
                if cur.len() >= 2 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            }
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

fn sample_cubic(p0: Point, p1: Point, p2: Point, p3: Point, steps: usize) -> Vec<Point> {
    (0..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            let mt = 1.0 - t;
            Point {
                x: mt.powi(3) * p0.x
                    + 3.0 * mt * mt * t * p1.x
                    + 3.0 * mt * t * t * p2.x
                    + t.powi(3) * p3.x,
                y: mt.powi(3) * p0.y
                    + 3.0 * mt * mt * t * p1.y
                    + 3.0 * mt * t * t * p2.y
                    + t.powi(3) * p3.y,
            }
        })
        .collect()
}

fn emit_dashed_polyline(
    pts: &[Point],
    pattern: &[f64],
    out: &mut Vec<PathElement>,
    dashes: &mut usize,
) {
    let mut pat_idx = 0usize;
    let mut pat_rem = pattern[0].max(0.5);
    let mut drawing = true;
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let seg_len = dx.hypot(dy);
        if seg_len < 1e-4 {
            continue;
        }
        let mut dist = 0.0;
        while dist < seg_len && *dashes < 400 {
            let take = pat_rem.min(seg_len - dist);
            let t0 = dist / seg_len;
            let t1 = (dist + take) / seg_len;
            if drawing && take > 1e-3 {
                out.push(PathElement::Move(Point {
                    x: a.x + dx * t0,
                    y: a.y + dy * t0,
                }));
                out.push(PathElement::Line(Point {
                    x: a.x + dx * t1,
                    y: a.y + dy * t1,
                }));
                *dashes += 1;
            }
            dist += take;
            pat_rem -= take;
            if pat_rem <= 1e-4 {
                pat_idx = (pat_idx + 1) % pattern.len();
                pat_rem = pattern[pat_idx].max(0.5);
                drawing = !drawing;
            }
        }
    }
}

/// Lay out paragraphs inside a shape text box with true horizontal alignment (`Left`/`Center`/`Right`)
/// and vertical anchoring (`Top`/`Middle`/`Bottom`).
pub fn draw_text_box(
    list: &mut DisplayList,
    sh: &mut Shaper,
    paragraphs: &[AlignedParagraph<'_>],
    box_rect: Rect,
    anchor_v: VAnchor,
    source_anchor: Option<SourceAnchor>,
) -> io::Result<()> {
    if paragraphs.is_empty() || box_rect.width <= 1.0 || box_rect.height <= 1.0 {
        return Ok(());
    }
    struct MeasuredLine {
        line: ShapedLine,
        align: HAlign,
        height_pt: f64,
        width_pt: f64,
    }
    let mut lines: Vec<MeasuredLine> = Vec::new();
    let mut total_h = 0.0f64;

    for para in paragraphs {
        let mut source = String::new();
        let mut spans = Vec::new();
        for run in para.runs {
            let start = source.len();
            source.push_str(&run.text);
            if !run.text.is_empty() {
                spans.push((start..source.len(), run_style(run, para.default_size_pt)));
            }
        }
        if source.is_empty() {
            total_h += para.default_size_pt * 1.2;
            continue;
        }
        let shaped = sh.shape_rich(
            &source,
            &TextStyle {
                size_pt: para.default_size_pt,
                ..Default::default()
            },
            &spans,
            Some(box_rect.width / 0.75),
        )?;
        for line in shaped.lines {
            let height_pt = line.height * 0.75;
            let width_pt = line.width * 0.75;
            total_h += height_pt;
            lines.push(MeasuredLine {
                line,
                align: para.align,
                height_pt,
                width_pt,
            });
        }
    }

    let mut y = match anchor_v {
        VAnchor::Top => box_rect.y,
        VAnchor::Middle => box_rect.y + ((box_rect.height - total_h) * 0.5).max(0.0),
        VAnchor::Bottom => box_rect.y + (box_rect.height - total_h).max(0.0),
    };
    for ml in lines {
        let x = match ml.align {
            HAlign::Left => box_rect.x,
            HAlign::Center => box_rect.x + ((box_rect.width - ml.width_pt) * 0.5).max(0.0),
            HAlign::Right => box_rect.x + (box_rect.width - ml.width_pt).max(0.0),
        };
        list.items
            .extend(line_items(&ml.line, x, y, source_anchor.clone()));
        y += ml.height_pt;
    }
    Ok(())
}

/// Render an embedded PowerPoint vector chart (`Column`, `Bar`, `Line`, `Area`, or `Pie`) into `DisplayList`.
#[allow(clippy::too_many_arguments)]
pub fn draw_chart(
    list: &mut DisplayList,
    sh: &mut Shaper,
    bounds: Rect,
    title: &str,
    kind: ChartKind,
    series: &[ChartSeriesData<'_>],
    text_color: Rgba,
    anchor: Option<SourceAnchor>,
) -> io::Result<()> {
    if series.is_empty() || bounds.width < 32.0 || bounds.height < 32.0 {
        return Ok(());
    }
    let text_paint = Paint::Authored(text_color);
    let muted_color = Rgba {
        r: text_color.r,
        g: text_color.g,
        b: text_color.b,
        a: 150,
    };
    let grid_color = Rgba {
        r: text_color.r,
        g: text_color.g,
        b: text_color.b,
        a: 48,
    };
    let axis_color = Rgba {
        r: text_color.r,
        g: text_color.g,
        b: text_color.b,
        a: 120,
    };

    let pad = 8.0;
    let mut top = bounds.y + pad;

    // 1. Optional centered title
    if !title.trim().is_empty() {
        let title_run = TextRun {
            text: title.trim().to_owned(),
            bold: true,
            italic: false,
            underline: false,
            font: None,
            size_millipoints: Some(13_000),
            foreground: Some(text_paint),
            link: None,
        };
        let title_rect = Rect {
            x: bounds.x + pad,
            y: top,
            width: (bounds.width - pad * 2.0).max(12.0),
            height: 20.0,
        };
        draw_text_box(
            list,
            sh,
            &[AlignedParagraph {
                runs: &[title_run],
                align: HAlign::Center,
                default_size_pt: 13.0,
            }],
            title_rect,
            VAnchor::Top,
            anchor.clone(),
        )?;
        top += 22.0;
    }

    // 2. Compact horizontal legend bar
    let legend_h = 16.0;
    let legend_y = bounds.y + bounds.height - pad - legend_h;
    if kind != ChartKind::Pie {
        let mut lx = bounds.x + pad + 24.0;
        let max_lx = bounds.x + bounds.width - pad;
        for ser in series.iter().take(6) {
            if lx + 48.0 > max_lx {
                break;
            }
            list.items.push(path_item(
                rect_path(Rect {
                    x: lx,
                    y: legend_y + 4.0,
                    width: 8.0,
                    height: 8.0,
                }),
                Some(Paint::Authored(ser.color)),
                None,
                anchor.clone(),
            ));
            let lbl_style = TextStyle {
                size_pt: 8.5,
                paint: Paint::Authored(muted_color),
                ..Default::default()
            };
            let para = sh.shape(ser.name, &lbl_style, Some(96.0 / 0.75))?;
            let mut lw = 28.0f64;
            if let Some(first) = para.lines.first() {
                list.items
                    .extend(line_items(first, lx + 11.0, legend_y + 2.0, anchor.clone()));
                lw = (first.width * 0.75).clamp(16.0, 96.0);
            }
            lx += 18.0 + lw;
        }
    }

    let plot = Rect {
        x: bounds.x + pad + if kind == ChartKind::Pie { 4.0 } else { 36.0 },
        y: top + 4.0,
        width: (bounds.width - pad * 2.0 - if kind == ChartKind::Pie { 8.0 } else { 44.0 })
            .max(16.0),
        height: (legend_y - top - if kind == ChartKind::Pie { 8.0 } else { 22.0 }).max(16.0),
    };

    if kind == ChartKind::Pie {
        return draw_pie_chart(list, sh, plot, legend_y, series, muted_color, anchor);
    }

    let n_cats = series
        .iter()
        .map(|s| s.values.len().max(s.categories.len()))
        .max()
        .unwrap_or(0);
    if n_cats == 0 {
        return Ok(());
    }
    let categories: Vec<String> = (0..n_cats)
        .map(|i| {
            series
                .first()
                .and_then(|s| s.categories.get(i))
                .filter(|c| !c.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("{}", i + 1))
        })
        .collect();

    let (min_v, max_v) = series
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .filter(|v| v.is_finite())
        .fold((0.0f64, 0.0f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let span = (max_v - min_v).max(1e-6);
    let y_max = max_v + span * 0.1;
    let y_min = if min_v < 0.0 { min_v - span * 0.1 } else { 0.0 };
    let y_span = (y_max - y_min).max(1e-6);

    if kind == ChartKind::Bar {
        // Horizontal bar chart
        for i in 0..=4 {
            let f = i as f64 / 4.0;
            let gx = plot.x + plot.width * f;
            list.items.push(path_item(
                Path {
                    elements: vec![
                        PathElement::Move(Point { x: gx, y: plot.y }),
                        PathElement::Line(Point {
                            x: gx,
                            y: plot.y + plot.height,
                        }),
                    ],
                    rule: FillRule::NonZero,
                },
                None,
                Some(Stroke {
                    width: if i == 0 { 1.0 } else { 0.5 },
                    paint: Paint::Authored(if i == 0 { axis_color } else { grid_color }),
                }),
                anchor.clone(),
            ));
        }
        let slot_h = plot.height / n_cats as f64;
        let bar_group_h = slot_h * 0.72;
        let bar_h = (bar_group_h / series.len() as f64).clamp(2.0, 22.0);
        let zero_x = plot.x + ((0.0 - y_min) / y_span).clamp(0.0, 1.0) * plot.width;
        for (ci, cat) in categories.iter().enumerate() {
            let cy = plot.y + ci as f64 * slot_h + (slot_h - bar_h * series.len() as f64) * 0.5;
            let lbl_style = TextStyle {
                size_pt: 8.0,
                paint: Paint::Authored(muted_color),
                ..Default::default()
            };
            let para = sh.shape(cat, &lbl_style, Some(34.0 / 0.75))?;
            if let Some(first) = para.lines.first() {
                list.items.extend(line_items(
                    first,
                    bounds.x + pad,
                    plot.y + ci as f64 * slot_h + slot_h * 0.3,
                    anchor.clone(),
                ));
            }
            for (si, ser) in series.iter().enumerate() {
                let v = ser.values.get(ci).copied().unwrap_or(0.0);
                if !v.is_finite() {
                    continue;
                }
                let vx = plot.x + ((v - y_min) / y_span).clamp(0.0, 1.0) * plot.width;
                let rx = zero_x.min(vx);
                let rw = (vx - zero_x).abs().max(1.0);
                list.items.push(path_item(
                    rect_path(Rect {
                        x: rx,
                        y: cy + si as f64 * bar_h,
                        width: rw,
                        height: (bar_h - 1.0).max(1.5),
                    }),
                    Some(Paint::Authored(ser.color)),
                    None,
                    anchor.clone(),
                ));
            }
        }
        return Ok(());
    }

    // Horizontal gridlines + Y-axis labels for Column / Line / Area
    for i in 0..=4 {
        let f = i as f64 / 4.0;
        let gy = plot.y + plot.height * (1.0 - f);
        let val = y_min + y_span * f;
        list.items.push(path_item(
            Path {
                elements: vec![
                    PathElement::Move(Point { x: plot.x, y: gy }),
                    PathElement::Line(Point {
                        x: plot.x + plot.width,
                        y: gy,
                    }),
                ],
                rule: FillRule::NonZero,
            },
            None,
            Some(Stroke {
                width: if i == 0 { 1.0 } else { 0.5 },
                paint: Paint::Authored(if i == 0 { axis_color } else { grid_color }),
            }),
            anchor.clone(),
        ));
        let tick = format_compact_number(val);
        let lbl_style = TextStyle {
            size_pt: 7.5,
            paint: Paint::Authored(muted_color),
            ..Default::default()
        };
        let para = sh.shape(&tick, &lbl_style, Some(34.0 / 0.75))?;
        if let Some(first) = para.lines.first() {
            let lw = first.width * 0.75;
            list.items.extend(line_items(
                first,
                (plot.x - 4.0 - lw).max(bounds.x + 2.0),
                gy - 4.5,
                anchor.clone(),
            ));
        }
    }

    let slot_w = plot.width / n_cats as f64;
    let zero_y = plot.y + plot.height * (1.0 - ((0.0 - y_min) / y_span).clamp(0.0, 1.0));

    // Category labels along X-axis
    for (ci, cat) in categories.iter().enumerate() {
        let cx = plot.x + (ci as f64 + 0.5) * slot_w;
        let lbl_style = TextStyle {
            size_pt: 8.0,
            paint: Paint::Authored(muted_color),
            ..Default::default()
        };
        let para = sh.shape(cat, &lbl_style, Some(slot_w.max(18.0) / 0.75))?;
        if let Some(first) = para.lines.first() {
            let lw = first.width * 0.75;
            list.items.extend(line_items(
                first,
                cx - lw * 0.5,
                plot.y + plot.height + 3.0,
                anchor.clone(),
            ));
        }
    }

    match kind {
        ChartKind::Column => {
            let group_w = slot_w * 0.7;
            let bar_w = (group_w / series.len() as f64).clamp(2.0, 32.0);
            let actual_group = bar_w * series.len() as f64;
            for ci in 0..n_cats {
                let gx = plot.x + ci as f64 * slot_w + (slot_w - actual_group) * 0.5;
                for (si, ser) in series.iter().enumerate() {
                    let v = ser.values.get(ci).copied().unwrap_or(0.0);
                    if !v.is_finite() {
                        continue;
                    }
                    let vy = plot.y + plot.height * (1.0 - ((v - y_min) / y_span).clamp(0.0, 1.0));
                    let ry = vy.min(zero_y);
                    let rh = (vy - zero_y).abs().max(1.0);
                    list.items.push(path_item(
                        rect_path(Rect {
                            x: gx + si as f64 * bar_w,
                            y: ry,
                            width: (bar_w - 1.0).max(1.5),
                            height: rh,
                        }),
                        Some(Paint::Authored(ser.color)),
                        None,
                        anchor.clone(),
                    ));
                }
            }
        }
        ChartKind::Line | ChartKind::Area => {
            for ser in series {
                let pts: Vec<Point> = (0..ser.values.len())
                    .filter_map(|ci| {
                        let v = ser.values[ci];
                        v.is_finite().then(|| Point {
                            x: plot.x + (ci as f64 + 0.5) * slot_w,
                            y: plot.y
                                + plot.height * (1.0 - ((v - y_min) / y_span).clamp(0.0, 1.0)),
                        })
                    })
                    .collect();
                if pts.len() >= 2 {
                    if kind == ChartKind::Area {
                        let mut area = Vec::with_capacity(pts.len() + 3);
                        area.push(PathElement::Move(Point {
                            x: pts[0].x,
                            y: zero_y,
                        }));
                        for &p in &pts {
                            area.push(PathElement::Line(p));
                        }
                        area.push(PathElement::Line(Point {
                            x: pts[pts.len() - 1].x,
                            y: zero_y,
                        }));
                        area.push(PathElement::Close);
                        let fill_c = Rgba {
                            r: ser.color.r,
                            g: ser.color.g,
                            b: ser.color.b,
                            a: 72,
                        };
                        list.items.push(path_item(
                            Path {
                                elements: area,
                                rule: FillRule::NonZero,
                            },
                            Some(Paint::Authored(fill_c)),
                            None,
                            anchor.clone(),
                        ));
                    }
                    let mut els = Vec::with_capacity(pts.len());
                    els.push(PathElement::Move(pts[0]));
                    for &p in &pts[1..] {
                        els.push(PathElement::Line(p));
                    }
                    list.items.push(path_item(
                        Path {
                            elements: els,
                            rule: FillRule::NonZero,
                        },
                        None,
                        Some(Stroke {
                            width: 2.0,
                            paint: Paint::Authored(ser.color),
                        }),
                        anchor.clone(),
                    ));
                }
                for p in pts {
                    list.items.push(path_item(
                        ellipse_path(Rect {
                            x: p.x - 2.6,
                            y: p.y - 2.6,
                            width: 5.2,
                            height: 5.2,
                        }),
                        Some(Paint::Authored(ser.color)),
                        None,
                        anchor.clone(),
                    ));
                }
            }
        }
        ChartKind::Bar | ChartKind::Pie => {}
    }

    Ok(())
}

fn draw_pie_chart(
    list: &mut DisplayList,
    sh: &mut Shaper,
    plot: Rect,
    legend_y: f64,
    series: &[ChartSeriesData<'_>],
    muted_color: Rgba,
    anchor: Option<SourceAnchor>,
) -> io::Result<()> {
    let first = &series[0];
    let total: f64 = first
        .values
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .sum();
    if total <= 1e-9 {
        return Ok(());
    }
    let palette = [
        Rgba::rgb(30, 64, 175),
        Rgba::rgb(30, 97, 70),
        Rgba::rgb(181, 74, 46),
        Rgba::rgb(89, 62, 138),
        Rgba::rgb(217, 119, 6),
        Rgba::rgb(13, 148, 136),
        Rgba::rgb(59, 130, 246),
    ];
    let radius = (plot.width.min(plot.height) * 0.46).max(10.0);
    let cx = plot.x + plot.width * 0.5;
    let cy = plot.y + plot.height * 0.5;
    let mut start = -FRAC_PI_2;
    let mut lx = plot.x;
    for (idx, &v) in first.values.iter().enumerate() {
        if !v.is_finite() || v <= 0.0 {
            continue;
        }
        let frac = v / total;
        let sweep = frac * TAU;
        let col = palette[idx % palette.len()];
        let wedge = pie_wedge_path(cx, cy, radius, start, start + sweep);
        list.items.push(path_item(
            wedge,
            Some(Paint::Authored(col)),
            Some(Stroke {
                width: 0.75,
                paint: Paint::Authored(Rgba::rgb(255, 255, 255)),
            }),
            anchor.clone(),
        ));
        start += sweep;

        if idx < 6 && lx + 56.0 < plot.x + plot.width {
            let name = first
                .categories
                .get(idx)
                .filter(|c| !c.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("项 {}", idx + 1));
            let label = format!("{name} {:.0}%", frac * 100.0);
            list.items.push(path_item(
                rect_path(Rect {
                    x: lx,
                    y: legend_y + 4.0,
                    width: 8.0,
                    height: 8.0,
                }),
                Some(Paint::Authored(col)),
                None,
                anchor.clone(),
            ));
            let lbl_style = TextStyle {
                size_pt: 8.0,
                paint: Paint::Authored(muted_color),
                ..Default::default()
            };
            let para = sh.shape(&label, &lbl_style, Some(88.0 / 0.75))?;
            if let Some(line) = para.lines.first() {
                list.items
                    .extend(line_items(line, lx + 11.0, legend_y + 2.0, anchor.clone()));
                lx += 18.0 + (line.width * 0.75).clamp(24.0, 88.0);
            }
        }
    }
    Ok(())
}

fn pie_wedge_path(cx: f64, cy: f64, r: f64, a0: f64, a1: f64) -> Path {
    let sweep = (a1 - a0).clamp(1e-4, TAU - 1e-4);
    let steps = ((sweep / (PI / 16.0)).ceil() as usize).max(2);
    let mut elements = Vec::with_capacity(steps + 3);
    elements.push(PathElement::Move(Point { x: cx, y: cy }));
    for i in 0..=steps {
        let a = a0 + sweep * (i as f64 / steps as f64);
        elements.push(PathElement::Line(Point {
            x: cx + r * a.cos(),
            y: cy + r * a.sin(),
        }));
    }
    elements.push(PathElement::Close);
    Path {
        elements,
        rule: FillRule::NonZero,
    }
}

fn format_compact_number(v: f64) -> String {
    let av = v.abs();
    if av >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if av >= 1_000.0 {
        format!("{:.1}K", v / 1_000.0)
    } else if (v - v.round()).abs() < 1e-3 {
        format!("{:.0}", v)
    } else {
        format!("{:.1}", v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wenlan_model::Validate;

    #[test]
    fn all_preset_geometries_produce_valid_paths() {
        let r = Rect {
            x: 10.0,
            y: 20.0,
            width: 120.0,
            height: 80.0,
        };
        let presets = [
            "rect",
            "roundRect",
            "round1Rect",
            "round2SameRect",
            "snip1Rect",
            "snip2SameRect",
            "ellipse",
            "donut",
            "triangle",
            "rtTriangle",
            "diamond",
            "parallelogram",
            "trapezoid",
            "pentagon",
            "hexagon",
            "octagon",
            "homePlate",
            "chevron",
            "rightArrow",
            "leftArrow",
            "upArrow",
            "downArrow",
            "leftRightArrow",
            "plus",
            "star5",
            "cloud",
            "heart",
            "wedgeRoundRectCallout",
            "flowChartDocument",
            "flowChartTerminator",
            "straightConnector1",
            "bentConnector3",
            "curvedConnector3",
        ];
        for prst in presets {
            let p = preset_shape_path(prst, r, Some(0.2));
            p.validate()
                .unwrap_or_else(|e| panic!("preset {prst} invalid: {e}"));
        }
    }

    #[test]
    fn gradient_and_connector_and_charts_validate() {
        let page = Rect {
            x: 0.0,
            y: 0.0,
            width: 720.0,
            height: 405.0,
        };
        let mut list = DisplayList {
            page,
            items: Vec::new(),
        };
        fill_linear_gradient(
            &mut list,
            preset_shape_path(
                "roundRect",
                Rect {
                    x: 20.0,
                    y: 20.0,
                    width: 200.0,
                    height: 100.0,
                },
                Some(0.15),
            ),
            Rect {
                x: 20.0,
                y: 20.0,
                width: 200.0,
                height: 100.0,
            },
            90.0,
            &[
                (0.0, Rgba::rgb(30, 64, 175)),
                (1.0, Rgba::rgb(59, 130, 246)),
            ],
            None,
        );
        draw_connector(
            &mut list,
            "bentConnector3",
            Rect {
                x: 240.0,
                y: 40.0,
                width: 120.0,
                height: 60.0,
            },
            Rgba::rgb(15, 23, 42),
            1.5,
            DashKind::Dash,
            true,
            true,
            None,
        );
        let mut sh = Shaper::new();
        let cats = vec!["Q1".into(), "Q2".into(), "Q3".into()];
        let ser = [ChartSeriesData {
            name: "收入",
            color: Rgba::rgb(30, 64, 175),
            categories: &cats,
            values: &[120.0, 185.0, 240.0],
        }];
        for kind in [
            ChartKind::Column,
            ChartKind::Bar,
            ChartKind::Line,
            ChartKind::Area,
            ChartKind::Pie,
        ] {
            draw_chart(
                &mut list,
                &mut sh,
                Rect {
                    x: 40.0,
                    y: 140.0,
                    width: 280.0,
                    height: 180.0,
                },
                "季度趋势",
                kind,
                &ser,
                Rgba::rgb(15, 23, 42),
                None,
            )
            .expect("chart render");
        }
        list.validate().expect("display list valid");
    }
}
