//! Windows TSF text store. All owner operations run on the HWND's UI thread.
//! ACP indices count UTF-16 code units. Geometry is physical client pixels.
use std::ops::Range;

pub const CAPTION_BUTTON_WIDTH: u32 = 40;
pub const CAPTION_HEIGHT: u32 = 38;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptionButton {
    Minimize,
    Maximize,
    Close,
}
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub struct CaptionState {
    pub hovered: Option<CaptionButton>,
    pub pressed: Option<CaptionButton>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub settings_serial: u32,
}
#[cfg(windows)]
pub use windows::{
    attach_caption, caption_state, computer_drives, set_caption_dark, set_caption_fullscreen,
};
#[cfg(windows)]
pub use windows::{clipboard_markdown, copy_markdown_html};
#[cfg(not(windows))]
pub fn computer_drives() -> Vec<std::path::PathBuf> {
    vec![std::path::PathBuf::from("/")]
}
#[cfg(not(windows))]
pub fn caption_state() -> CaptionState {
    CaptionState::default()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl PixelRect {
    fn union(self, b: Self) -> Self {
        Self {
            left: self.left.min(b.left),
            top: self.top.min(b.top),
            right: self.right.max(b.right),
            bottom: self.bottom.max(b.bottom),
        }
    }
    fn clipped(self, v: Self) -> Self {
        let out = Self {
            left: self.left.max(v.left),
            top: self.top.max(v.top),
            right: self.right.min(v.right),
            bottom: self.bottom.min(v.bottom),
        };
        if out.left >= out.right || out.top >= out.bottom {
            Self::default()
        } else {
            out
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub text: String,
    pub selection: Range<usize>,
    pub active_at_start: bool,
    pub carets: Vec<(usize, PixelRect)>,
    pub glyphs: Vec<(Range<usize>, PixelRect)>,
    pub viewport: PixelRect,
}
impl Snapshot {
    pub fn text_rect(&self, r: Range<usize>) -> Option<(PixelRect, bool)> {
        if r.start > r.end || r.end > self.text.encode_utf16().count() {
            return None;
        }
        let rect = if r.is_empty() {
            self.carets
                .iter()
                .find(|v| v.0 == r.start)
                .or_else(|| {
                    let cluster = self
                        .glyphs
                        .iter()
                        .find(|(g, _)| g.start < r.start && r.start < g.end)?;
                    self.carets.iter().find(|v| v.0 == cluster.0.start)
                })?
                .1
        } else {
            self.glyphs
                .iter()
                .filter(|(g, _)| g.start < r.end && r.start < g.end)
                .map(|(_, b)| *b)
                .reduce(PixelRect::union)?
        };
        let clipped = rect.clipped(self.viewport);
        Some((clipped, clipped != rect))
    }
    fn nearest(&self, x: i32, y: i32) -> Option<usize> {
        self.carets
            .iter()
            .min_by_key(|(_, r)| {
                let dx = (i64::from(x) - i64::from(r.left)).unsigned_abs();
                let dy = if y < r.top {
                    r.top.abs_diff(y)
                } else if y > r.bottom {
                    y.abs_diff(r.bottom)
                } else {
                    0
                };
                (dy, dx)
            })
            .map(|p| p.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImeEvent {
    Start {
        selection: Range<usize>,
    },
    Preedit {
        text: String,
        cursor: Option<(usize, usize)>,
    },
    Commit {
        text: String,
        selection: Range<usize>,
    },
    Cancel,
    Selection {
        range: Range<usize>,
        active_at_start: bool,
    },
    Trace(String),
}

#[cfg(target_os = "windows")]
mod windows;
#[cfg(windows)]
pub(crate) use windows::choose_path;
#[cfg(target_os = "windows")]
pub use windows::{
    attach, cancel, detach, drain, focus, known_folder, layout_changed, print_file,
    profile_description, sync, use_test_pinyin,
};

#[cfg(not(windows))]
pub fn print_file(_path: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "系统打印需要 Windows",
    ))
}

/// Find a single replacement in two UTF-16 buffers while preserving the
/// original selected range when TSF only edits inside that range.
fn replacement(
    before: &[u16],
    after: &[u16],
    selection: Range<usize>,
) -> (Range<usize>, Range<usize>) {
    if selection.end <= before.len()
        && selection.start <= selection.end
        && after.starts_with(&before[..selection.start])
        && after.ends_with(&before[selection.end..])
        && after.len() >= selection.start + before.len() - selection.end
    {
        let end = after.len() - (before.len() - selection.end);
        return (selection.clone(), selection.start..end);
    }
    let mut start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    if matches!(before.get(start), Some(0xdc00..=0xdfff))
        || matches!(after.get(start), Some(0xdc00..=0xdfff))
    {
        start = start.saturating_sub(1);
    }
    let mut suffix = before[start..]
        .iter()
        .rev()
        .zip(after[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    if suffix > 0 && matches!(before.get(before.len() - suffix), Some(0xdc00..=0xdfff)) {
        suffix -= 1;
    }
    (start..before.len() - suffix, start..after.len() - suffix)
}

#[cfg(windows)]
pub use windows::{client_animations, normal_placement, restore_placement};
#[cfg(not(windows))]
pub fn normal_placement(_: isize) -> Option<[i32; 4]> {
    None
}
#[cfg(not(windows))]
pub fn client_animations() -> bool {
    true
}
