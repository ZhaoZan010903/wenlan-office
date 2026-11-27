//! Capture only the controlled blank probe client's rectangle. Candidate pixels
//! are identified by comparing the same client before and during composition.
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::{Error, Result},
};
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub bgra: Vec<u8>,
}
impl Frame {
    #[allow(
        unsafe_code,
        reason = "Copy only the foreground probe's client ROI; restore every selected GDI object and release both DCs"
    )]
    pub fn capture(hwnd: HWND) -> Result<Self> {
        // SAFETY: Win32 writes into stack-owned POINT, RECT, and DIB pointer slots.
        // The 32-bit DIB is limited to 4096 by 4096 pixels; the capture copies
        // its bytes before deselecting the bitmap and releasing the DCs.
        unsafe {
            let fg = GetForegroundWindow();
            if fg != hwnd {
                return Err(Error::from_hresult(E_ABORT));
            }
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            let mut p = POINT { x: 0, y: 0 };
            ClientToScreen(hwnd, &mut p).ok()?;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
                return Err(Error::from_hresult(E_INVALIDARG));
            }
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err(Error::from_thread());
            }
            let dc = CreateCompatibleDC(Some(screen));
            if dc.is_invalid() {
                ReleaseDC(None, screen);
                return Err(Error::from_thread());
            }
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB.0;
            let mut ptr = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut ptr, None, 0);
            let result = bitmap.and_then(|bitmap| {
                if ptr.is_null() {
                    let _ = DeleteObject(bitmap.into());
                    return Err(Error::from_hresult(E_UNEXPECTED));
                }
                // SAFETY: A 32bpp row is already DWORD aligned. The returned DIB
                // has w*h*4 writable bytes, including the reserved fourth channel.
                std::ptr::write_bytes(ptr.cast::<u8>(), 0, (w as usize) * (h as usize) * 4);
                let old = SelectObject(dc, bitmap.into());
                if old.is_invalid() || old.0 as isize == -1 {
                    let _ = DeleteObject(bitmap.into());
                    return Err(Error::from_thread());
                }
                // SAFETY: The initialized bitmap is selected into dc. GdiFlush
                // completes its writes before the slice is copied while the DIB lives.
                let result = BitBlt(
                    dc,
                    0,
                    0,
                    w,
                    h,
                    Some(screen),
                    p.x,
                    p.y,
                    ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0),
                )
                .and_then(|()| GdiFlush().ok())
                .map(|()| Self {
                    x: p.x,
                    y: p.y,
                    w,
                    h,
                    bgra: std::slice::from_raw_parts(
                        ptr.cast::<u8>(),
                        (w as usize) * (h as usize) * 4,
                    )
                    .to_vec(),
                });
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
                result
            });
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            result
        }
    }
    pub fn changed(&self, other: &Self) -> Option<(i32, i32, i32, i32, usize)> {
        if (self.x, self.y, self.w, self.h) != (other.x, other.y, other.w, other.h) {
            return None;
        }
        let (mut l, mut t, mut r, mut b, mut n) = (self.w, self.h, 0, 0, 0);
        for (i, (a, c)) in self
            .bgra
            .chunks_exact(4)
            .zip(other.bgra.chunks_exact(4))
            .enumerate()
        {
            if (0..3).any(|v| a[v].abs_diff(c[v]) > 20) {
                let x = i as i32 % self.w;
                let y = i as i32 / self.w;
                l = l.min(x);
                r = r.max(x + 1);
                t = t.min(y);
                b = b.max(y + 1);
                n += 1;
            }
        }
        (n > 0).then_some((self.x + l, self.y + t, self.x + r, self.y + b, n))
    }
    /// Detect the first Chinese candidate's blue selection mark in the visible
    /// light-theme popup. Require a vertical run absent from the baseline frame.
    pub fn candidate_mark(
        &self,
        before: &Self,
        anchor_x: i32,
        line_bottom: i32,
    ) -> Option<(i32, i32)> {
        if (self.w, self.h) != (before.w, before.h) {
            return None;
        }
        let blue = |f: &Self, x: i32, y: i32| {
            let (x, y) = (x - f.x, y - f.y);
            if !(0..f.w).contains(&x) || !(0..f.h).contains(&y) {
                return false;
            }
            let i = (y as usize * f.w as usize + x as usize) * 4;
            let [b, g, r] = f.bgra[i..i + 3] else {
                return false;
            };
            r < 45 && (66..175).contains(&g) && b > 145
        };
        for y in line_bottom..line_bottom + 60 {
            for x in anchor_x - 4..anchor_x + 18 {
                if (0..5).all(|dy| {
                    blue(self, x, y + dy)
                        && !blue(before, x - self.x + before.x, y - self.y + before.y + dy)
                }) {
                    return Some((x, y));
                }
            }
        }
        None
    }
    pub fn save(&self, tag: &str) -> std::io::Result<()> {
        let Some(dir) = std::env::var_os("WENLAN_IME_EVIDENCE") else {
            return Ok(());
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir)?;
        let mut bmp = b"BM".to_vec();
        bmp.extend((54 + self.bgra.len() as u32).to_le_bytes());
        bmp.extend([0; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(self.w.to_le_bytes());
        bmp.extend((-self.h).to_le_bytes());
        bmp.extend(1u16.to_le_bytes());
        bmp.extend(32u16.to_le_bytes());
        bmp.extend([0; 24]);
        bmp.extend(&self.bgra);
        std::fs::write(dir.join(format!("{tag}.bmp")), bmp)
    }
}
