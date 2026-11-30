//! Device-independent drawing in typographic points. UI chrome resolves semantic
//! colors through a theme. An authored paint retains the color stored in a file.

use crate::codec::{Decoder, Wire, invalid};
use crate::id::{AssetId, BlockId, DocumentId, NodeId, SheetId, SlideId, SlideObjectId};
use crate::sheet::{ColId, RowId};
use crate::{ModelError, Validate};
use std::io::{self, Write};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    const fn from_rgba32(value: u32) -> Self {
        let [r, g, b, a] = value.to_be_bytes();
        Self { r, g, b, a }
    }

    /// WCAG contrast of two opaque sRGB colors. Translucent colors first
    /// require compositing against the actual background.
    pub fn contrast_ratio(self, other: Self) -> Option<f64> {
        fn luminance(color: Rgba) -> f64 {
            let linear = |channel: u8| {
                let value = f64::from(channel) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        }
        if self.a != 255 || other.a != 255 {
            return None;
        }
        let a = luminance(self);
        let b = luminance(other);
        Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
    }
}
wire_struct!(Rgba { r, g, b, a });

// The low byte is alpha. Persisted token tags are append-only.
macro_rules! palette {
    ($($role:ident = $tag:literal => $color:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        #[repr(u8)]
        pub enum ColorToken { $( $role = $tag, )+ }

        impl ColorToken {
            pub const ALL: &'static [Self] = &[$(Self::$role,)+];
            const fn corporate_clean(self) -> Rgba {
                match self { $( Self::$role => Rgba::from_rgba32($color), )+ }
            }
        }
        wire_enum!(ColorToken { $($role = $tag),+ });
    };
}

palette! {
    AppShell = 0 => 0xeef2f6ff, Sidebar = 1 => 0xf4f6f9ff, Toolbar = 2 => 0xf4f6f9ff,
    Paper = 3 => 0xffffffff, Card = 4 => 0xffffffff, Popover = 5 => 0xffffffff,
    Border = 6 => 0xcbd5e1ff, Shadow = 7 => 0x0f172a14, Hover = 8 => 0xf1f5f9ff,
    Selected = 9 => 0xeff6ffff, StrongBorder = 10 => 0xa8b6c8ff, InputBorder = 11 => 0xa8b6c8ff,
    Text = 12 => 0x0f172aff, SecondaryText = 13 => 0x475569ff, ImportantText = 14 => 0x0f172aff,
    Primary = 15 => 0x1e40afff, Action = 16 => 0x1e40afff, Link = 17 => 0x1e40afff,
    Focus = 18 => 0x1e40afff, Interaction = 19 => 0x3b82f6ff, Success = 20 => 0x10b981ff,
    Warning = 21 => 0xf59e0bff, Danger = 22 => 0xdc2626ff,
    FileWord = 23 => 0x234b7aff, FileExcel = 24 => 0x1e6146ff, FilePpt = 25 => 0xb54a2eff,
    FilePdf = 26 => 0x9e2a2bff, FileMarkdown = 27 => 0x593e8aff, FileTxt = 28 => 0x49535eff,
    WorkspaceDocument = 29 => 0x185abdff, WorkspaceSheet = 30 => 0x107c41ff,
    WorkspaceDeck = 31 => 0xb7472aff, WorkspaceBase = 32 => 0x7e3aa1ff, Whiteboard = 33 => 0x0f766eff,
    OnPrimary = 34 => 0xffffffff, OnInteraction = 35 => 0x0f172aff,
    OnSuccess = 36 => 0x0f172aff, OnWarning = 37 => 0x0f172aff, OnDanger = 38 => 0xffffffff,
    Active = 39 => 0x1e40afff,
    CodeSurface = 40 => 0xf3f6faff,
    CodeGutter = 41 => 0xe8edf3ff,
    SyntaxKeyword = 42 => 0xcf222eff,
    SyntaxFunction = 43 => 0x8250dfff,
    SyntaxType = 44 => 0x0a6c74ff,
    SyntaxString = 45 => 0x116329ff,
    SyntaxNumber = 46 => 0x0550aeff,
    SyntaxMacro = 47 => 0x953800ff,
    SyntaxComment = 48 => 0x6e7781ff,
    HighlightYellow = 49 => 0xffdf66ff,
    HighlightGreen = 50 => 0x8de5a1ff,
    HighlightBlue = 51 => 0x81c8fcff,
    HighlightPink = 52 => 0xf9a8c5ff,
    FileMarkdownHover = 53 => 0x422d6bff,
    FileTxtHover = 54 => 0x333b44ff,
    FilePdfHover = 55 => 0x7d1e1fff,
    BrandInk = 56 => 0x1e252bff,
    Canvas = 57 => 0xe4e9f0ff, SurfaceMuted = 58 => 0xe8edf3ff,
}

/// Paper and syntax appearance within a manuscript.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ManuscriptTheme {
    #[default]
    Clear,
    Paper,
    Academic,
    Night,
}
impl ManuscriptTheme {
    pub const ALL: [Self; 4] = [Self::Clear, Self::Paper, Self::Academic, Self::Night];
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "清朗白",
            Self::Paper => "宣纸墨韵",
            Self::Academic => "学术稿纸",
            Self::Night => "静夜墨蓝",
        }
    }
    pub fn apply(self, base: &Theme) -> Theme {
        use ColorToken::*;
        let mut result = match self {
            Self::Paper | Self::Academic => Theme::corporate_clean_light(),
            Self::Clear => base.clone(),
            Self::Night => Theme::corporate_dark(),
        };
        let colors: &[(ColorToken, u32)] = match self {
            Self::Clear => &[],
            Self::Paper => &[(Paper, 0xf9f5eaff), (Text, 0x37332dff)],
            Self::Academic => &[(Paper, 0xf3f6edff), (Text, 0x26382fff)],
            Self::Night => &[
                (Paper, 0x101722ff),
                (AppShell, 0x182231ff),
                (Canvas, 0x0d131cff),
                (SurfaceMuted, 0x212b38ff),
                (Card, 0x212b38ff),
                (Text, 0xe6edf3ff),
                (ImportantText, 0xb6c5d4ff),
                (SecondaryText, 0x9aa8b7ff),
                (Primary, 0x99c8ffff),
                (Selected, 0x29425eff),
                (Link, 0x99c8ffff),
                (Border, 0x384452ff),
                (CodeSurface, 0x161b22ff),
                (CodeGutter, 0x0d1117ff),
                (SyntaxKeyword, 0xff7b72ff),
                (SyntaxFunction, 0xd2a8ffff),
                (SyntaxType, 0x79c0ffff),
                (SyntaxString, 0xa5d6ffff),
                (SyntaxNumber, 0xffa657ff),
                (SyntaxMacro, 0xf2cc60ff),
                (SyntaxComment, 0x8b949eff),
            ],
        };
        for &(role, color) in colors {
            result.colors[role as usize] = Rgba::from_rgba32(color);
        }
        // Manuscript highlights sit behind the text. PDF annotations keep the original swatch.
        let ink = result.color(Text);
        let paper = result.color(Paper);
        for role in [
            HighlightYellow,
            HighlightGreen,
            HighlightBlue,
            HighlightPink,
        ] {
            let mut swatch = result.color(role);
            if ink.contrast_ratio(swatch).is_some_and(|v| v < 4.5)
                && ink.contrast_ratio(paper).is_some_and(|v| v >= 4.5)
            {
                let mix = |a: u8, b: u8| ((u16::from(a) + 2 * u16::from(b)) / 3) as u8;
                swatch = Rgba::rgb(
                    mix(swatch.r, paper.r),
                    mix(swatch.g, paper.g),
                    mix(swatch.b, paper.b),
                );
                result.colors[role as usize] =
                    if ink.contrast_ratio(swatch).is_some_and(|v| v >= 4.5) {
                        swatch
                    } else {
                        paper
                    };
            }
        }
        // The reference gray has only 4.27:1 on the reference code paper.
        // Adjust rendered comments just enough for AA, preserving the nominal token in custom themes.
        let background = result.color(CodeSurface);
        let mut comment = result.color(SyntaxComment);
        if comment.contrast_ratio(background).is_some_and(|v| v < 4.5) {
            let toward_white = background
                .contrast_ratio(Rgba::rgb(255, 255, 255))
                .unwrap_or(1.)
                > background.contrast_ratio(Rgba::rgb(0, 0, 0)).unwrap_or(1.);
            while comment.contrast_ratio(background).is_some_and(|v| v < 4.5) {
                let adjust = |c: u8| {
                    if toward_white {
                        c.saturating_add(1)
                    } else {
                        c.saturating_sub(1)
                    }
                };
                comment = Rgba::rgb(adjust(comment.r), adjust(comment.g), adjust(comment.b));
            }
            result.colors[SyntaxComment as usize] = comment;
        }
        result
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Theme {
    colors: [Rgba; ColorToken::ALL.len()],
}

impl Theme {
    /// The caller supplies every role, including roles sharing a default color.
    pub fn try_from_fn(mut resolve: impl FnMut(ColorToken) -> Rgba) -> Result<Self, ModelError> {
        let theme = Self {
            colors: std::array::from_fn(|index| resolve(ColorToken::ALL[index])),
        };
        theme.validate()?;
        Ok(theme)
    }

    pub fn corporate_clean_light() -> Self {
        Self {
            colors: std::array::from_fn(|index| ColorToken::ALL[index].corporate_clean()),
        }
    }

    pub fn corporate_dark() -> Self {
        use ColorToken::*;
        Self {
            colors: std::array::from_fn(|i| {
                Rgba::from_rgba32(match ColorToken::ALL[i] {
                    AppShell => 0x17212cff,
                    Sidebar => 0x1b2632ff,
                    Toolbar => 0x202d3aff,
                    Canvas => 0x101720ff,
                    SurfaceMuted | CodeGutter => 0x25323fff,
                    Paper => 0x1a2531ff,
                    Card => 0x202c38ff,
                    Popover => 0x23303dff,
                    Border => 0x405363ff,
                    StrongBorder | InputBorder => 0x657b8fff,
                    Shadow => 0x00000055,
                    Hover => 0x2c3948ff,
                    Selected => 0x30465dff,
                    Text | ImportantText => 0xf2f5f9ff,
                    SecondaryText => 0xc5d1dcff,
                    Primary | Action | Link | Active => 0xa6ceffff,
                    Focus => 0xa6ceffff,
                    Interaction => 0x81b8ffff,
                    Success => 0x79d9a8ff,
                    Warning => 0xffcc75ff,
                    Danger => 0xff9892ff,
                    OnPrimary | OnInteraction | OnSuccess | OnDanger => 0x14202bff,
                    OnWarning => 0x14202bff,
                    FileWord | WorkspaceDocument => 0xa8cdffff,
                    FileExcel | WorkspaceSheet => 0x96dcacff,
                    FilePpt | WorkspaceDeck => 0xffbb96ff,
                    FilePdf => 0xffaca8ff,
                    FileMarkdown | WorkspaceBase => 0xdfc1ffff,
                    FileTxt => 0xc4d1ddff,
                    Whiteboard => 0x8bded5ff,
                    BrandInk => 0xe4edf6ff,
                    FileMarkdownHover => 0xead6ffff,
                    FileTxtHover => 0xdce6eeff,
                    FilePdfHover => 0xffc9c3ff,
                    CodeSurface => 0x18222cff,
                    SyntaxKeyword => 0xffaaa4ff,
                    SyntaxFunction => 0xdab8ffff,
                    SyntaxType => 0x93d8faff,
                    SyntaxString => 0xa8dfabff,
                    SyntaxNumber => 0xffc295ff,
                    SyntaxMacro => 0xf4d586ff,
                    SyntaxComment => 0xafbecaff,
                    HighlightYellow => 0xffdf66ff,
                    HighlightGreen => 0x8de5a1ff,
                    HighlightBlue => 0x81c8fcff,
                    HighlightPink => 0xf9a8c5ff,
                })
            }),
        }
    }

    pub fn xuan_paper_warm() -> Self {
        use ColorToken::*;
        Self {
            colors: std::array::from_fn(|i| {
                Rgba::from_rgba32(match ColorToken::ALL[i] {
                    AppShell => 0xf3ede1ff,
                    Sidebar => 0xf5f0e6ff,
                    Toolbar => 0xf6f1e8ff,
                    Canvas => 0xe5ddcfff,
                    SurfaceMuted | CodeGutter => 0xebe3d6ff,
                    Paper => 0xfffaeeff,
                    Card => 0xfffcf5ff,
                    Popover => 0xfffdf8ff,
                    Border => 0xcfc3afff,
                    StrongBorder | InputBorder => 0xaa9981ff,
                    Shadow => 0x342b201c,
                    Hover => 0xefe7d8ff,
                    Selected => 0xe7ddc8ff,
                    Text | ImportantText => 0x322d26ff,
                    SecondaryText => 0x574f43ff,
                    Primary | Action | Link | Active => 0x65452aff,
                    Focus => 0x704923ff,
                    Interaction => 0x945b27ff,
                    Success => 0x38634aff,
                    Warning => 0xf1bd65ff,
                    Danger => 0x9c3436ff,
                    OnPrimary | OnInteraction | OnSuccess | OnDanger => 0xfffcf5ff,
                    OnWarning => 0x322d26ff,
                    FileWord | WorkspaceDocument => 0x304f70ff,
                    FileExcel | WorkspaceSheet => 0x305e43ff,
                    FilePpt | WorkspaceDeck => 0x884326ff,
                    FilePdf => 0x893735ff,
                    FileMarkdown | WorkspaceBase => 0x644479ff,
                    FileTxt => 0x4a504eff,
                    Whiteboard => 0x2d615cff,
                    BrandInk => 0x372f29ff,
                    FileMarkdownHover => 0x503260ff,
                    FileTxtHover => 0x353b3aff,
                    FilePdfHover => 0x702b2aff,
                    CodeSurface => 0xf4edddff,
                    SyntaxKeyword => 0x94352cff,
                    SyntaxFunction => 0x70468bff,
                    SyntaxType => 0x32615dff,
                    SyntaxString => 0x3e623bff,
                    SyntaxNumber => 0x365986ff,
                    SyntaxMacro => 0x814717ff,
                    SyntaxComment => 0x60594fff,
                    HighlightYellow => 0xf6d770ff,
                    HighlightGreen => 0xabe0a4ff,
                    HighlightBlue => 0xa9d6efff,
                    HighlightPink => 0xf0b1bfff,
                })
            }),
        }
    }

    pub fn color(&self, token: ColorToken) -> Rgba {
        self.colors[token as usize]
    }
}

impl Wire for Theme {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        (ColorToken::ALL.len() as u16).write_to(w)?;
        for &role in ColorToken::ALL {
            role.write_to(w)?;
            self.color(role).write_to(w)?;
        }
        Ok(())
    }

    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        let count = usize::from(u16::read_from(r)?);
        if count != 40 && count != 57 && count != ColorToken::ALL.len() {
            return Err(invalid("incomplete theme role table"));
        }
        let mut colors = Self::corporate_clean_light().colors;
        let mut seen = [false; ColorToken::ALL.len()];
        for _ in 0..count {
            let index = ColorToken::read_from(r)? as usize;
            if index >= count {
                return Err(invalid("invalid theme role table"));
            }
            if std::mem::replace(&mut seen[index], true) {
                return Err(invalid("duplicate theme role"));
            }
            colors[index] = Rgba::read_from(r)?;
        }
        Ok(Self { colors })
    }
}

impl Validate for Theme {
    fn validate(&self) -> Result<(), ModelError> {
        use ColorToken::*;
        let check = |foreground, background| {
            if self
                .color(foreground)
                .contrast_ratio(self.color(background))
                .is_some_and(|n| n >= 4.5)
            {
                Ok(())
            } else {
                Err(ModelError::new(format!(
                    "insufficient opaque text contrast: {foreground:?} on {background:?}"
                )))
            }
        };
        for background in [
            AppShell, Sidebar, Toolbar, Paper, Card, Popover, Hover, Selected,
        ] {
            for foreground in [Text, SecondaryText, ImportantText, Link] {
                check(foreground, background)?;
            }
        }
        for (foreground, background) in [
            (OnPrimary, Primary),
            (OnPrimary, Action),
            (OnInteraction, Interaction),
            (OnSuccess, Success),
            (OnWarning, Warning),
            (OnDanger, Danger),
        ] {
            check(foreground, background)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Paint {
    Theme(ColorToken),
    Authored(Rgba),
}
wire_variants!(Paint { Theme(ColorToken) = 0, Authored(Rgba) = 1 });

impl Paint {
    pub fn resolve(self, theme: &Theme) -> Rgba {
        match self {
            Self::Theme(token) => theme.color(token),
            Self::Authored(color) => color,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
wire_struct!(Point { x, y });

impl Validate for Point {
    fn validate(&self) -> Result<(), ModelError> {
        finite(&[self.x, self.y])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
wire_struct!(Rect {
    x,
    y,
    width,
    height
});

impl Validate for Rect {
    fn validate(&self) -> Result<(), ModelError> {
        finite(&[
            self.x,
            self.y,
            self.width,
            self.height,
            self.x + self.width,
            self.y + self.height,
        ])?;
        if self.width < 0.0 || self.height < 0.0 {
            return Err(ModelError::new("negative rectangle extent"));
        }
        Ok(())
    }
}

fn finite(values: &[f64]) -> Result<(), ModelError> {
    if values.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(ModelError::new("non-finite drawing coordinate"))
    }
}

/// Maps (x, y) to (a*x + c*y + e, b*x + d*y + f).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}
wire_struct!(Transform { a, b, c, d, e, f });

impl Transform {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// Apply the local transform in the current coordinate system (self * local).
    pub fn concat(self, local: Self) -> Result<Self, ModelError> {
        let next = Self {
            a: self.a * local.a + self.c * local.b,
            b: self.b * local.a + self.d * local.b,
            c: self.a * local.c + self.c * local.d,
            d: self.b * local.c + self.d * local.d,
            e: self.a * local.e + self.c * local.f + self.e,
            f: self.b * local.e + self.d * local.f + self.f,
        };
        finite(&[next.a, next.b, next.c, next.d, next.e, next.f])?;
        Ok(next)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PathElement {
    Move(Point),
    Line(Point),
    Quad {
        control: Point,
        to: Point,
    },
    Cubic {
        control1: Point,
        control2: Point,
        to: Point,
    },
    Close,
}

impl Wire for PathElement {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Move(p) => {
                0u8.write_to(w)?;
                p.write_to(w)
            }
            Self::Line(p) => {
                1u8.write_to(w)?;
                p.write_to(w)
            }
            Self::Quad { control, to } => {
                2u8.write_to(w)?;
                control.write_to(w)?;
                to.write_to(w)
            }
            Self::Cubic {
                control1,
                control2,
                to,
            } => {
                3u8.write_to(w)?;
                control1.write_to(w)?;
                control2.write_to(w)?;
                to.write_to(w)
            }
            Self::Close => 4u8.write_to(w),
        }
    }

    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        match u8::read_from(r)? {
            0 => Ok(Self::Move(Point::read_from(r)?)),
            1 => Ok(Self::Line(Point::read_from(r)?)),
            2 => Ok(Self::Quad {
                control: Point::read_from(r)?,
                to: Point::read_from(r)?,
            }),
            3 => Ok(Self::Cubic {
                control1: Point::read_from(r)?,
                control2: Point::read_from(r)?,
                to: Point::read_from(r)?,
            }),
            4 => Ok(Self::Close),
            _ => Err(invalid("unknown path element")),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}
wire_enum!(FillRule { NonZero = 0, EvenOdd = 1 });

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub elements: Vec<PathElement>,
    pub rule: FillRule,
}
wire_struct!(Path { elements, rule });

impl Validate for Path {
    fn validate(&self) -> Result<(), ModelError> {
        let mut has_current = false;
        let mut has_segment = false;
        let mut can_close = false;
        for element in &self.elements {
            match element {
                PathElement::Move(point) => {
                    point.validate()?;
                    has_current = true;
                    can_close = false;
                    continue;
                }
                PathElement::Close if can_close => {
                    can_close = false;
                    continue;
                }
                PathElement::Close => {
                    return Err(ModelError::new("close without a drawable subpath"));
                }
                _ if !has_current => return Err(ModelError::new("path must start with a move")),
                PathElement::Line(point) => point.validate()?,
                PathElement::Quad { control, to } => {
                    control.validate()?;
                    to.validate()?;
                }
                PathElement::Cubic {
                    control1,
                    control2,
                    to,
                } => {
                    control1.validate()?;
                    control2.validate()?;
                    to.validate()?;
                }
            }
            has_segment = true;
            can_close = true;
        }
        if !has_segment {
            return Err(ModelError::new("empty path geometry"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub paint: Paint,
}
wire_struct!(Stroke { width, paint });

#[derive(Clone, Debug, PartialEq)]
pub struct PaintedPath {
    pub path: Path,
    pub fill: Option<Paint>,
    pub stroke: Option<Stroke>,
}
wire_struct!(PaintedPath { path, fill, stroke });

#[derive(Clone, Debug, PartialEq)]
pub struct PositionedGlyph {
    pub glyph_id: u32,
    pub position: Point,
    pub advance: Point,
    /// UTF-8 byte range in the run's original source, shared by glyphs of a cluster.
    pub cluster_start: u32,
    pub cluster_end: u32,
}
wire_struct!(PositionedGlyph {
    glyph_id,
    position,
    advance,
    cluster_start,
    cluster_end
});

#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    /// An immutable font resource; a collection additionally needs its face index.
    pub font: AssetId,
    pub face_index: u32,
    pub size_pt: f64,
    pub text: String,
    pub glyphs: Vec<PositionedGlyph>,
    pub paint: Paint,
}
wire_struct!(GlyphRun {
    font,
    face_index,
    size_pt,
    text,
    glyphs,
    paint
});

impl Validate for GlyphRun {
    fn validate(&self) -> Result<(), ModelError> {
        if !self.size_pt.is_finite() || self.size_pt <= 0.0 || self.glyphs.is_empty() {
            return Err(ModelError::new(
                "glyph run needs a positive size and positioned glyphs",
            ));
        }
        for glyph in &self.glyphs {
            glyph.position.validate()?;
            glyph.advance.validate()?;
            let start = glyph.cluster_start as usize;
            let end = glyph.cluster_end as usize;
            if start >= end
                || !self.text.is_char_boundary(start)
                || !self.text.is_char_boundary(end)
            {
                return Err(ModelError::new(
                    "glyph cluster must span complete UTF-8 characters in the run",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedImage {
    pub asset: AssetId,
    pub destination: Rect,
}
wire_struct!(PlacedImage { asset, destination });

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TextAnchor {
    pub document: DocumentId,
    pub block: BlockId,
    pub start: u64,
    pub end: u64,
}
wire_struct!(TextAnchor {
    document,
    block,
    start,
    end
});

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CellAnchor {
    pub document: DocumentId,
    pub sheet: SheetId,
    pub row: RowId,
    pub col: ColId,
}
wire_struct!(CellAnchor {
    document,
    sheet,
    row,
    col
});

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlideAnchor {
    pub document: DocumentId,
    pub slide: SlideId,
    pub object: SlideObjectId,
}
wire_struct!(SlideAnchor {
    document,
    slide,
    object
});

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NodeAnchor {
    pub document: DocumentId,
    pub node: NodeId,
}
wire_struct!(NodeAnchor { document, node });

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceAnchor {
    Text(TextAnchor),
    Cell(CellAnchor),
    Slide(SlideAnchor),
    Node(NodeAnchor),
}
wire_variants!(SourceAnchor { Text(TextAnchor) = 0, Cell(CellAnchor) = 1, Slide(SlideAnchor) = 2, Node(NodeAnchor) = 3 });

#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
    Save,
    Restore,
    Transform(Transform),
    Clip(Path),
    Path(PaintedPath),
    Glyphs(GlyphRun),
    Image(PlacedImage),
}

impl Wire for DrawCommand {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Save => 0u8.write_to(w),
            Self::Restore => 1u8.write_to(w),
            Self::Transform(value) => {
                2u8.write_to(w)?;
                value.write_to(w)
            }
            Self::Clip(value) => {
                3u8.write_to(w)?;
                value.write_to(w)
            }
            Self::Path(value) => {
                4u8.write_to(w)?;
                value.write_to(w)
            }
            Self::Glyphs(value) => {
                5u8.write_to(w)?;
                value.write_to(w)
            }
            Self::Image(value) => {
                6u8.write_to(w)?;
                value.write_to(w)
            }
        }
    }

    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        match u8::read_from(r)? {
            0 => Ok(Self::Save),
            1 => Ok(Self::Restore),
            2 => Ok(Self::Transform(Transform::read_from(r)?)),
            3 => Ok(Self::Clip(Path::read_from(r)?)),
            4 => Ok(Self::Path(PaintedPath::read_from(r)?)),
            5 => Ok(Self::Glyphs(GlyphRun::read_from(r)?)),
            6 => Ok(Self::Image(PlacedImage::read_from(r)?)),
            _ => Err(invalid("unknown drawing command")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawItem {
    pub command: DrawCommand,
    pub anchor: Option<SourceAnchor>,
}
wire_struct!(DrawItem { command, anchor });

/// The same ordered operations and glyph geometry are consumed by screen and print.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    pub page: Rect,
    pub items: Vec<DrawItem>,
}
wire_struct!(DisplayList { page, items });

impl Validate for DisplayList {
    fn validate(&self) -> Result<(), ModelError> {
        self.page.validate()?;
        if self.page.width == 0.0 || self.page.height == 0.0 {
            return Err(ModelError::new("page needs nonempty bounds"));
        }
        let mut transforms = Vec::new();
        let mut current = Transform::IDENTITY;
        for item in &self.items {
            if let Some(SourceAnchor::Text(anchor)) = &item.anchor
                && anchor.start > anchor.end
            {
                return Err(ModelError::new("reversed source anchor"));
            }
            match &item.command {
                DrawCommand::Save => transforms.push(current),
                DrawCommand::Restore => {
                    current = transforms
                        .pop()
                        .ok_or_else(|| ModelError::new("graphics stack underflow"))?;
                }
                DrawCommand::Transform(t) => current = current.concat(*t)?,
                DrawCommand::Clip(path) => path.validate()?,
                DrawCommand::Path(painted) => {
                    painted.path.validate()?;
                    if painted.fill.is_none() && painted.stroke.is_none() {
                        return Err(ModelError::new("drawn path needs fill or stroke"));
                    }
                    if let Some(stroke) = &painted.stroke
                        && (!stroke.width.is_finite() || stroke.width <= 0.0)
                    {
                        return Err(ModelError::new("invalid stroke width"));
                    }
                }
                DrawCommand::Glyphs(run) => run.validate()?,
                DrawCommand::Image(image) => {
                    image.destination.validate()?;
                    if image.destination.width == 0.0 || image.destination.height == 0.0 {
                        return Err(ModelError::new("image destination needs nonempty bounds"));
                    }
                }
            }
        }
        if !transforms.is_empty() {
            return Err(ModelError::new("unclosed graphics state"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn built_in_palettes_cover_readable_chrome_and_preserve_authored_ink() {
        use super::*;
        use ColorToken::*;
        assert_eq!(ColorToken::ALL.len(), 59);
        let ink = Paint::Authored(Rgba::rgb(32, 65, 22));
        for theme in [
            Theme::corporate_clean_light(),
            Theme::corporate_dark(),
            Theme::xuan_paper_warm(),
        ] {
            assert!(theme.validate().is_ok());
            for surface in [
                AppShell,
                Sidebar,
                Toolbar,
                Canvas,
                SurfaceMuted,
                Card,
                Popover,
                Paper,
                Hover,
                Selected,
            ] {
                for text in [Text, ImportantText, SecondaryText, Link] {
                    assert!(
                        theme
                            .color(text)
                            .contrast_ratio(theme.color(surface))
                            .is_some_and(|r| r >= 4.5),
                        "{text:?} on {surface:?}"
                    );
                }
            }
            for accent in [
                FileWord,
                FileExcel,
                FilePpt,
                FilePdf,
                FileMarkdown,
                FileTxt,
                FileMarkdownHover,
                FileTxtHover,
                FilePdfHover,
            ] {
                assert!(
                    theme
                        .color(OnPrimary)
                        .contrast_ratio(theme.color(accent))
                        .is_some_and(|r| r >= 4.5),
                    "{accent:?}"
                );
            }
            for choice in [
                ManuscriptTheme::Clear,
                ManuscriptTheme::Paper,
                ManuscriptTheme::Academic,
                ManuscriptTheme::Night,
            ] {
                let manuscript = choice.apply(&theme);
                for role in [Text, ImportantText, SecondaryText, Link] {
                    assert!(
                        manuscript
                            .color(role)
                            .contrast_ratio(manuscript.color(Paper))
                            .is_some_and(|r| r >= 4.5),
                        "{choice:?} {role:?}"
                    );
                }
                for role in [
                    HighlightYellow,
                    HighlightGreen,
                    HighlightBlue,
                    HighlightPink,
                ] {
                    assert!(
                        manuscript
                            .color(Text)
                            .contrast_ratio(manuscript.color(role))
                            .is_some_and(|r| r >= 4.5),
                        "{choice:?} {role:?}"
                    );
                }
                for syntax in [
                    SyntaxKeyword,
                    SyntaxFunction,
                    SyntaxType,
                    SyntaxString,
                    SyntaxNumber,
                    SyntaxMacro,
                    SyntaxComment,
                ] {
                    assert!(
                        manuscript
                            .color(syntax)
                            .contrast_ratio(manuscript.color(CodeSurface))
                            .is_some_and(|r| r >= 4.5),
                        "{choice:?} {syntax:?}"
                    );
                }
            }
            assert_eq!(ink.resolve(&theme), Rgba::rgb(32, 65, 22));
        }
    }

    use super::*;
    use crate::codec::{decode, encode};

    fn rect() -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: 612.0,
            height: 792.0,
        }
    }

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn path() -> Path {
        Path {
            elements: vec![
                PathElement::Move(point(8.0, 12.0)),
                PathElement::Line(point(10.0, 12.0)),
                PathElement::Quad {
                    control: point(18.0, 8.0),
                    to: point(20.0, 0.0),
                },
                PathElement::Cubic {
                    control1: point(12.0, -1.0),
                    control2: point(9.0, 2.0),
                    to: point(8.0, 12.0),
                },
                PathElement::Close,
            ],
            rule: FillRule::EvenOdd,
        }
    }

    fn run() -> GlyphRun {
        let glyph = |id, x, cluster_start, cluster_end| PositionedGlyph {
            glyph_id: id,
            position: point(x, 74.5),
            advance: point(11.2, 0.0),
            cluster_start,
            cluster_end,
        };
        GlyphRun {
            font: AssetId::from_u128(42).unwrap(),
            face_index: 1,
            size_pt: 11.0,
            text: "汉𠀀fi".to_owned(),
            glyphs: vec![
                glyph(20, 0.0, 0, 3),
                glyph(90, 11.2, 3, 7),
                glyph(2, 22.4, 7, 9),
            ],
            paint: Paint::Theme(ColorToken::Text),
        }
    }

    fn list(commands: impl IntoIterator<Item = DrawCommand>) -> DisplayList {
        DisplayList {
            page: rect(),
            items: commands
                .into_iter()
                .map(|command| DrawItem {
                    command,
                    anchor: None,
                })
                .collect(),
        }
    }

    #[test]
    fn corporate_clean_roles_match_the_approved_palette_and_normal_text_contrast() {
        use ColorToken::*;
        let theme = Theme::corporate_clean_light();
        let groups: &[(u32, &[ColorToken])] = &[
            (0xeef2f6ff, &[AppShell]),
            (0xf4f6f9ff, &[Sidebar, Toolbar]),
            (0xe4e9f0ff, &[Canvas]),
            (0xe8edf3ff, &[SurfaceMuted, CodeGutter]),
            (0xffffffff, &[Paper, Card, Popover, OnPrimary, OnDanger]),
            (0x0f172a14, &[Shadow]),
            (0xcbd5e1ff, &[Border]),
            (0xf1f5f9ff, &[Hover]),
            (0xeff6ffff, &[Selected]),
            (0xa8b6c8ff, &[StrongBorder, InputBorder]),
            (
                0x0f172aff,
                &[Text, ImportantText, OnInteraction, OnSuccess, OnWarning],
            ),
            (0x475569ff, &[SecondaryText]),
            (0x49535eff, &[FileTxt]),
            (0x1e40afff, &[Primary, Action, Link, Focus, Active]),
            (0x3b82f6ff, &[Interaction]),
            (0x10b981ff, &[Success]),
            (0xf59e0bff, &[Warning]),
            (0xdc2626ff, &[Danger]),
            (0x234b7aff, &[FileWord]),
            (0x185abdff, &[WorkspaceDocument]),
            (0x1e6146ff, &[FileExcel]),
            (0x107c41ff, &[WorkspaceSheet]),
            (0xb54a2eff, &[FilePpt]),
            (0xb7472aff, &[WorkspaceDeck]),
            (0x9e2a2bff, &[FilePdf]),
            (0x593e8aff, &[FileMarkdown]),
            (0xf3f6faff, &[CodeSurface]),
            (0xcf222eff, &[SyntaxKeyword]),
            (0x8250dfff, &[SyntaxFunction]),
            (0x0a6c74ff, &[SyntaxType]),
            (0x116329ff, &[SyntaxString]),
            (0x0550aeff, &[SyntaxNumber]),
            (0x953800ff, &[SyntaxMacro]),
            (0x6e7781ff, &[SyntaxComment]),
            (0xffdf66ff, &[HighlightYellow]),
            (0x8de5a1ff, &[HighlightGreen]),
            (0x81c8fcff, &[HighlightBlue]),
            (0xf9a8c5ff, &[HighlightPink]),
            (0x422d6bff, &[FileMarkdownHover]),
            (0x333b44ff, &[FileTxtHover]),
            (0x7d1e1fff, &[FilePdfHover]),
            (0x1e252bff, &[BrandInk]),
            (0x0f766eff, &[Whiteboard]),
            (0x7e3aa1ff, &[WorkspaceBase]),
        ];
        let mut seen = std::collections::HashSet::new();
        for &(rgba, tokens) in groups {
            for &token in tokens {
                assert!(seen.insert(token));
                assert_eq!(theme.color(token), Rgba::from_rgba32(rgba), "{token:?}");
            }
        }
        assert_eq!(seen.len(), ColorToken::ALL.len());
        theme.validate().unwrap();
        let ratio = |fg, bg| theme.color(fg).contrast_ratio(theme.color(bg)).unwrap();
        for background in [
            Hover,
            Selected,
            AppShell,
            Toolbar,
            Sidebar,
            Paper,
            Canvas,
            SurfaceMuted,
        ] {
            assert!(ratio(SecondaryText, background) >= 4.5);
            assert!(ratio(ImportantText, background) >= 4.5);
        }
        assert!(
            theme
                .color(Shadow)
                .contrast_ratio(theme.color(Paper))
                .is_none()
        );
        let inaccessible = Theme::try_from_fn(|role| {
            if role == Link {
                theme.color(Paper)
            } else {
                theme.color(role)
            }
        });
        assert!(inaccessible.is_err());
    }

    #[test]
    fn old_role_tables_keep_their_saved_colors_and_gain_the_new_surfaces() -> io::Result<()> {
        struct HistoricalTable(u16);
        impl Wire for HistoricalTable {
            fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
                let theme = Theme::corporate_clean_light();
                self.0.write_to(w)?;
                for &role in &ColorToken::ALL[..usize::from(self.0)] {
                    role.write_to(w)?;
                    let value = if role == ColorToken::AppShell {
                        Rgba::rgb(248, 250, 252)
                    } else {
                        theme.color(role)
                    };
                    value.write_to(w)?;
                }
                Ok(())
            }
            fn read_from(_: &mut Decoder<'_>) -> io::Result<Self> {
                Err(invalid("write-only historical theme fixture"))
            }
        }
        for count in [40, 57] {
            let mut record = Vec::new();
            crate::codec::encode_wire(
                &HistoricalTable(count),
                <Theme as crate::ModelValue>::KIND,
                &mut record,
            )?;
            let decoded = decode::<Theme>(&record[..])?;
            assert_eq!(
                decoded.color(ColorToken::AppShell),
                Rgba::rgb(248, 250, 252)
            );
            for role in [ColorToken::Canvas, ColorToken::SurfaceMuted] {
                assert_eq!(
                    decoded.color(role),
                    Theme::corporate_clean_light().color(role)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn theme_injection_changes_only_semantic_paints_and_roundtrips() {
        let theme = Theme::corporate_clean_light();
        let alternate = Theme::try_from_fn(|role| {
            if role == ColorToken::Focus {
                theme.color(ColorToken::Whiteboard)
            } else {
                theme.color(role)
            }
        })
        .unwrap();
        let authored = Paint::Authored(theme.color(ColorToken::Focus));
        let themed = Paint::Theme(ColorToken::Focus);
        assert_eq!(themed.resolve(&theme), authored.resolve(&theme));
        assert_ne!(themed.resolve(&alternate), authored.resolve(&alternate));
        assert_eq!(
            Paint::Theme(ColorToken::Action).resolve(&alternate),
            authored.resolve(&alternate)
        );
        let mut bytes = Vec::new();
        encode(&alternate, &mut bytes).unwrap();
        assert_eq!(decode::<Theme>(bytes.as_slice()).unwrap(), alternate);
    }

    #[test]
    fn mixed_page_keeps_geometry_fonts_cluster_ranges_and_anchors_over_serialization() {
        let mut page = list([
            DrawCommand::Save,
            DrawCommand::Transform(Transform {
                a: 2.0,
                b: 0.0,
                c: 0.0,
                d: 2.0,
                e: -32.0,
                f: 16.0,
            }),
            DrawCommand::Clip(path()),
            DrawCommand::Path(PaintedPath {
                path: path(),
                fill: Some(Paint::Theme(ColorToken::Selected)),
                stroke: Some(Stroke {
                    width: 0.5,
                    paint: Paint::Authored(Rgba::rgb(123, 45, 67)),
                }),
            }),
            DrawCommand::Glyphs(run()),
            DrawCommand::Image(PlacedImage {
                asset: AssetId::from_u128(43).unwrap(),
                destination: rect(),
            }),
            DrawCommand::Restore,
        ]);
        page.items[4].anchor = Some(SourceAnchor::Text(TextAnchor {
            document: DocumentId::from_u128(90).unwrap(),
            block: BlockId::from_u128(91).unwrap(),
            start: 12,
            end: 21,
        }));
        let mut bytes = Vec::new();
        encode(&page, &mut bytes).unwrap();
        assert_eq!(decode::<DisplayList>(bytes.as_slice()).unwrap(), page);
        assert!(decode::<DisplayList>(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn rejects_mismatched_state_bad_geometry_and_invalid_unicode_clusters() {
        let scale = Transform {
            a: f64::MAX,
            ..Transform::IDENTITY
        };
        assert!(
            list([DrawCommand::Transform(scale), DrawCommand::Transform(scale)])
                .validate()
                .is_err()
        );
        list([
            DrawCommand::Save,
            DrawCommand::Transform(scale),
            DrawCommand::Restore,
            DrawCommand::Transform(scale),
        ])
        .validate()
        .unwrap();
        for commands in [
            vec![DrawCommand::Restore],
            vec![DrawCommand::Save],
            vec![
                DrawCommand::Save,
                DrawCommand::Restore,
                DrawCommand::Restore,
            ],
        ] {
            assert!(list(commands).validate().is_err());
        }
        let mut p = path();
        p.elements.remove(0);
        assert!(list([DrawCommand::Clip(p)]).validate().is_err());
        assert!(
            list([DrawCommand::Path(PaintedPath {
                path: path(),
                fill: None,
                stroke: None
            })])
            .validate()
            .is_err()
        );
        assert!(
            list([DrawCommand::Path(PaintedPath {
                path: path(),
                fill: None,
                stroke: Some(Stroke {
                    width: f64::NAN,
                    paint: Paint::Theme(ColorToken::Border)
                })
            })])
            .validate()
            .is_err()
        );
        assert!(
            Rect {
                x: f64::MAX,
                width: f64::MAX,
                ..rect()
            }
            .validate()
            .is_err()
        );
        let mut right_to_left = run();
        right_to_left.glyphs.reverse();
        right_to_left.validate().unwrap();
        for (start, end) in [(1, 3), (3, 5), (7, 10), (7, 3), (7, 7)] {
            let mut invalid = run();
            invalid.glyphs[0].cluster_start = start;
            invalid.glyphs[0].cluster_end = end;
            assert!(list([DrawCommand::Glyphs(invalid)]).validate().is_err());
        }
        let mut bad = run();
        bad.glyphs[0].position.x = f64::INFINITY;
        assert!(bad.validate().is_err());
        let mut page = list([DrawCommand::Glyphs(run())]);
        page.items[0].anchor = Some(SourceAnchor::Text(TextAnchor {
            document: DocumentId::from_u128(1).unwrap(),
            block: BlockId::from_u128(2).unwrap(),
            start: 8,
            end: 3,
        }));
        assert!(page.validate().is_err());
    }
}
