use super::*;
pub(crate) const LEGACY: [u32; 64] = [
    0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff, 0x000000,
    0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0x9999ff, 0x993366, 0xffffcc,
    0xccffff, 0x660066, 0xff8080, 0x0066cc, 0xccccff, 0x000080, 0xff00ff, 0xffff00, 0x00ffff,
    0x800080, 0x800000, 0x008080, 0x0000ff, 0x00ccff, 0xccffff, 0xccffcc, 0xffff99, 0x99ccff,
    0xff99cc, 0xcc99ff, 0xffcc99, 0x3366ff, 0x33cccc, 0x99cc00, 0xffcc00, 0xff9900, 0xff6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];
fn rgb(x: u32) -> [u8; 3] {
    let [_, r, g, b] = x.to_be_bytes();
    [r, g, b]
}
fn hex(v: &str) -> Option<[u8; 3]> {
    if matches!(v.len(), 6 | 8) && v.is_ascii() {
        Some(rgb(u32::from_str_radix(v, 16).ok()?))
    } else {
        None
    }
}
pub(in crate::xlsx) struct Palette {
    theme: [[u8; 3]; 12],
    indexed: [[u8; 3]; 64],
}
impl Default for Palette {
    fn default() -> Self {
        Self {
            theme: [
                0xffffff, 0, 0xeeece1, 0x1f497d, 0x4f81bd, 0xc0504d, 0x9bbb59, 0x8064a2, 0x4bacc6,
                0xf79646, 0x0000ff, 0x800080,
            ]
            .map(rgb),
            indexed: LEGACY.map(rgb),
        }
    }
}
impl Palette {
    pub(in crate::xlsx) fn load(&mut self, read: impl Read) -> io::Result<()> {
        let mut cur = xml::Cursor::with_namespaces(
            read,
            &[
                "http://schemas.openxmlformats.org/drawingml/2006/main",
                "http://purl.oclc.org/ooxml/drawingml/main",
            ],
        );
        loop {
            match cur.next()? {
                Token::Start(n) if n.tag == "clrScheme" => {
                    let scheme = cur.node(n)?;
                    for (i, k) in [
                        "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4",
                        "accent5", "accent6", "hlink", "folHlink",
                    ]
                    .iter()
                    .enumerate()
                    {
                        if let Some(c) = scheme
                            .child(k)
                            .and_then(|x| {
                                x.child("srgbClr")
                                    .and_then(|c| c.a("val"))
                                    .or_else(|| x.child("sysClr").and_then(|c| c.a("lastClr")))
                            })
                            .and_then(hex)
                        {
                            self.theme[i] = c
                        }
                    }
                    return Ok(());
                }
                Token::Eof => return Ok(()),
                _ => {}
            }
        }
    }
    pub(super) fn slots(&self) -> [[u8; 3]; 10] {
        std::array::from_fn(|i| self.theme[i])
    }
    pub(super) fn semantic(&self, n: &Node) -> Option<StyleColor> {
        let rgb = self.resolve(n)?;
        if let Some(slot) = n.a("theme").and_then(|v| v.parse().ok()) {
            let tint = n
                .a("tint")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or_default();
            Some(StyleColor::Theme {
                slot,
                tint_milli: (tint * 1000.).round() as i16,
                rgb,
            })
        } else if yes(n.a("auto")) {
            Some(StyleColor::Auto)
        } else {
            Some(StyleColor::Rgb(rgb))
        }
    }
    pub(in crate::xlsx) fn overrides(&mut self, style: &Node) {
        if let Some(colors) = style.child("colors").and_then(|x| x.child("indexedColors")) {
            for (slot, node) in self.indexed.iter_mut().zip(colors.all("rgbColor")) {
                if let Some(c) = node.a("rgb").and_then(hex) {
                    *slot = c
                }
            }
        }
    }
    pub(in crate::xlsx) fn resolve(&self, n: &Node) -> Option<[u8; 3]> {
        let c = if let Some(v) = n.a("rgb") {
            hex(v)?
        } else if let Some(v) = n.a("theme") {
            *self.theme.get(v.parse::<usize>().ok()?)?
        } else if let Some(v) = n.a("indexed") {
            match v.parse::<usize>().ok()? {
                64 => self.theme[1],
                65 => self.theme[0],
                i => *self.indexed.get(i)?,
            }
        } else if yes(n.a("auto")) {
            self.theme[1]
        } else {
            return None;
        };
        let t = n
            .a("tint")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.);
        if !(-1.0..=1.0).contains(&t) {
            return None;
        }
        Some(tint(c, t))
    }
}
// Preserve HSL hue and saturation. At a fixed hue each RGB component is
// affine in chroma and the offset L-C/2, including achromatic colors.
pub(super) fn tint(c: [u8; 3], t: f64) -> [u8; 3] {
    if t == 0. {
        return c;
    }
    let v = c.map(|n| f64::from(n) / 255.);
    let max = v.iter().copied().fold(0., f64::max);
    let min = v.iter().copied().fold(1., f64::min);
    let l = (max + min) / 2.;
    let y = if t < 0. {
        l * (1. + t)
    } else {
        l * (1. - t) + t
    };
    let chroma = max - min;
    let a = 1. - (2. * l - 1.).abs();
    let b = 1. - (2. * y - 1.).abs();
    v.map(|x| {
        ((if chroma == 0. { y } else { y + (x - l) * b / a }) * 255.)
            .round()
            .clamp(0., 255.) as u8
    })
}
