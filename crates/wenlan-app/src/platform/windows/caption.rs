//! Windows handles Snap hover and system commands; the desktop tracks clicks
//! against its painted caption buttons throughout the mouse capture.
use super::super::{CAPTION_BUTTON_WIDTH, CAPTION_HEIGHT, CaptionButton, CaptionState};
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ScreenToClient,
        System::Threading::GetCurrentThreadId,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
                TrackMouseEvent,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, Result},
};

thread_local! {static STATE: Cell<CaptionState> = Cell::new(CaptionState::default());}
pub fn set_caption_fullscreen(fullscreen: bool) {
    update(|s| {
        s.fullscreen = fullscreen;
        s.hovered = None;
        s.pressed = None;
    });
}
pub fn caption_state() -> CaptionState {
    STATE.with(Cell::get)
}
fn update(edit: impl FnOnce(&mut CaptionState)) {
    let old = caption_state();
    let mut new = old;
    edit(&mut new);
    if old != new {
        STATE.with(|state| state.set(new));
        crate::wake_ui();
    }
}
// The SDK exposes these two desktop-composition calls in dwmapi.dll.
#[allow(unsafe_code, reason = "Narrow bindings to the two DWM frame APIs")]
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: HWND, attribute: u32, value: *const i32, bytes: u32) -> i32;
    fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const [i32; 4]) -> i32;
}

#[allow(unsafe_code, reason = "The owning thread configures its live HWND")]
fn apply_frame(hwnd: HWND) {
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: i32 = 2;
    // SAFETY: DWM copies the preference and the four MARGINS integers during the calls.
    // Older compositors can reject the preference and still draw a normal window.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &DWMWCP_ROUND,
            size_of::<i32>() as u32,
        );
        DwmExtendFrameIntoClientArea(hwnd, &[1; 4]);
    }
}

#[allow(
    unsafe_code,
    reason = "Set a compositor preference on the owning window thread"
)]
pub fn set_caption_dark(raw: isize, dark: bool) {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let hwnd = HWND(raw as *mut _);
    let value = i32::from(dark);
    // SAFETY: The shell supplies its live HWND and DWM copies the BOOL synchronously.
    unsafe {
        let size = size_of::<i32>() as u32;
        if DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &value, size) < 0 {
            DwmSetWindowAttribute(hwnd, 19, &value, size);
        }
    }
}

fn hit(width: i32, height: i32, x: i32, y: i32, dpi: u32, maximized: bool) -> Option<u32> {
    if !(0..width).contains(&x) || !(0..height).contains(&y) {
        return None;
    }
    let scale = |dip: u32| (f64::from(dip) * f64::from(dpi) / 96.).round() as i32;
    let right = width - x;
    if !maximized {
        let edge = scale(6);
        let horizontal = (x < edge, right <= edge);
        let vertical = (y < edge, height - y <= edge);
        match (horizontal, vertical) {
            ((true, _), (true, _)) => return Some(HTTOPLEFT),
            ((_, true), (true, _)) => return Some(HTTOPRIGHT),
            ((true, _), (_, true)) => return Some(HTBOTTOMLEFT),
            ((_, true), (_, true)) => return Some(HTBOTTOMRIGHT),
            ((true, _), _) => return Some(HTLEFT),
            ((_, true), _) => return Some(HTRIGHT),
            (_, (true, _)) => return Some(HTTOP),
            (_, (_, true)) => return Some(HTBOTTOM),
            _ => {}
        }
    }
    if y >= scale(CAPTION_HEIGHT) {
        None
    } else if right <= scale(CAPTION_BUTTON_WIDTH) {
        Some(HTCLOSE)
    } else if right <= scale(CAPTION_BUTTON_WIDTH * 2) {
        Some(HTMAXBUTTON)
    } else if right <= scale(CAPTION_BUTTON_WIDTH * 3) {
        Some(HTMINBUTTON)
    } else {
        None
    }
}
fn button(code: usize) -> Option<CaptionButton> {
    match u32::try_from(code).ok()? {
        HTMINBUTTON => Some(CaptionButton::Minimize),
        HTMAXBUTTON => Some(CaptionButton::Maximize),
        HTCLOSE => Some(CaptionButton::Close),
        _ => None,
    }
}

fn command(role: CaptionButton, maximized: bool) -> u32 {
    match role {
        CaptionButton::Minimize => SC_MINIMIZE,
        CaptionButton::Maximize if maximized => SC_RESTORE,
        CaptionButton::Maximize => SC_MAXIMIZE,
        CaptionButton::Close => SC_CLOSE,
    }
}

#[allow(
    unsafe_code,
    reason = "Translate Win32 mouse message coordinates on the live subclassed HWND"
)]
fn hit_at(hwnd: HWND, lp: LPARAM, screen_coordinates: bool) -> Option<u32> {
    let mut point = POINT {
        x: i32::from(lp.0 as i16),
        y: i32::from((lp.0 >> 16) as i16),
    };
    let mut client = RECT::default();
    // SAFETY: The callback holds a live HWND on its owning thread; both
    // output buffers stay valid across the respective synchronous calls.
    unsafe {
        if screen_coordinates && !ScreenToClient(hwnd, &mut point).as_bool() {
            return None;
        }
        GetClientRect(hwnd, &mut client).ok()?;
        hit(
            client.right,
            client.bottom,
            point.x,
            point.y,
            GetDpiForWindow(hwnd),
            IsZoomed(hwnd).as_bool(),
        )
    }
}
#[allow(
    unsafe_code,
    reason = "Install a static subclass only on the formal desktop window owned by this UI thread"
)]
pub fn attach_caption(raw: isize) -> Result<()> {
    let hwnd = HWND(raw as *mut _);
    // SAFETY: No pointer data is retained. The callback has static lifetime
    // and is removed when this same window receives WM_NCDESTROY.
    unsafe {
        if hwnd.is_invalid() || GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        SetWindowSubclass(hwnd, Some(caption_proc), 1, 0).ok()?;
        apply_frame(hwnd);
        update(|s| s.maximized = IsZoomed(hwnd).as_bool());
    }
    Ok(())
}
#[allow(
    unsafe_code,
    reason = "Handle caption hit tests on the subclassed HWND and forward every ordinary message to winit"
)]
// SAFETY: comctl32 calls this static callback on the owning window thread. It
// carries no Rust allocation or pointer as application data.
unsafe extern "system" fn caption_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: HWND and message parameters come from Windows. All geometry and
    // tracking outputs use live stack values. No borrow spans DefSubclassProc.
    unsafe {
        match msg {
            WM_NCHITTEST if caption_state().fullscreen => return LRESULT(HTCLIENT as isize),
            WM_NCHITTEST => {
                if let Some(code) = hit_at(hwnd, lp, true) {
                    return LRESULT(code as isize);
                }
            }
            WM_DWMCOMPOSITIONCHANGED => apply_frame(hwnd),
            WM_NCMOUSEMOVE => {
                let hovered = button(wp.0);
                if hovered.is_some() && caption_state().hovered.is_none() {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_NONCLIENT | TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                update(|s| s.hovered = hovered);
            }
            WM_MOUSEMOVE if caption_state().pressed.is_some() => {
                update(|s| {
                    s.hovered = hit_at(hwnd, lp, false).and_then(|code| button(code as usize))
                });
                return LRESULT(0);
            }
            WM_NCMOUSELEAVE | WM_MOUSEMOVE => {
                update(|s| s.hovered = None);
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button(wp.0).is_some() => {
                let role = button(wp.0);
                SetCapture(hwnd);
                if GetCapture() == hwnd {
                    update(|s| {
                        s.hovered = role;
                        s.pressed = role;
                    });
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP if caption_state().pressed.is_some() => {
                let pressed = caption_state().pressed;
                let target =
                    hit_at(hwnd, lp, msg == WM_NCLBUTTONUP).and_then(|code| button(code as usize));
                let owned = GetCapture() == hwnd;
                // ReleaseCapture synchronously sends WM_CAPTURECHANGED. Clear
                // the original target before re-entering this window procedure.
                update(|s| {
                    s.pressed = None;
                    s.hovered = target;
                });
                if owned {
                    let _ = ReleaseCapture();
                    if let Some(role) = pressed
                        && target == Some(role)
                    {
                        let cmd = command(role, IsZoomed(hwnd).as_bool());
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_SYSCOMMAND,
                            WPARAM(cmd as usize),
                            LPARAM(0),
                        );
                    }
                }
                return LRESULT(0);
            }
            WM_NCLBUTTONUP if button(wp.0).is_some() => return LRESULT(0),
            WM_CANCELMODE | WM_CAPTURECHANGED if caption_state().pressed.is_some() => {
                update(|s| {
                    s.pressed = None;
                    s.hovered = None;
                });
                if msg == WM_CANCELMODE && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            WM_SETTINGCHANGE => update(|s| s.settings_serial = s.settings_serial.wrapping_add(1)),
            WM_SIZE => update(|s| s.maximized = IsZoomed(hwnd).as_bool()),
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(caption_proc), id);
                STATE.with(|s| s.set(CaptionState::default()));
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{Win32::Graphics::Gdi::ClientToScreen, core::w};

    thread_local! {static COMMANDS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };}
    #[allow(
        unsafe_code,
        reason = "Observe synchronous system commands without activating or showing the test HWND"
    )]
    // SAFETY: Only installed on a hidden test window and called on the single test thread.
    unsafe extern "system" fn record_command(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_SYSCOMMAND {
            COMMANDS.with_borrow_mut(|commands| commands.push(wp.0 as u32));
            return LRESULT(0);
        }
        // SAFETY: These arguments are forwarded unchanged to the live window's subclass chain.
        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }

    struct HiddenWindow(HWND);
    impl Drop for HiddenWindow {
        #[allow(unsafe_code, reason = "Destroy the test HWND on its creating thread")]
        fn drop(&mut self) {
            // SAFETY: This guard owns its window and stays on the test thread.
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    #[test]
    #[allow(
        unsafe_code,
        reason = "Verify the real subclass message path on a hidden test HWND"
    )]
    fn hidden_hwnd_routes_native_caption_hits_clicks_and_cancellation() -> Result<()> {
        // SAFETY: The system STATIC class is always available, and only this
        // hidden HWND receives the synchronous messages. The command recorder
        // intercepts actions before they could change desktop visibility or focus.
        unsafe {
            let window = HiddenWindow(CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                900,
                450,
                None,
                None,
                None,
                None,
            )?);
            let hwnd = window.0;
            attach_caption(hwnd.0 as isize)?;
            SetWindowSubclass(hwnd, Some(record_command), 2, 0).ok()?;
            COMMANDS.with_borrow_mut(Vec::clear);
            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client)?;
            let dpi = GetDpiForWindow(hwnd);
            assert_ne!(dpi, 0);
            let scale = |dip: u32| (f64::from(dip) * f64::from(dpi) / 96.).round() as i32;
            let position = |right: u32, top: u32, screen: bool| -> Result<LPARAM> {
                let mut point = POINT {
                    x: client.right - scale(right),
                    y: scale(top),
                };
                if screen {
                    ClientToScreen(hwnd, &mut point).ok()?;
                }
                let packed = u32::from(point.x as u16) | (u32::from(point.y as u16) << 16);
                Ok(LPARAM(packed as isize))
            };
            let route = |right, top| -> Result<isize> {
                Ok(SendMessageW(hwnd, WM_NCHITTEST, None, Some(position(right, top, true)?)).0)
            };
            for (x, y, code) in [
                (1, 1, HTTOPLEFT),
                (client.right - 2, 1, HTTOPRIGHT),
                (1, client.bottom - 2, HTBOTTOMLEFT),
                (client.right - 2, client.bottom - 2, HTBOTTOMRIGHT),
                (1, client.bottom / 2, HTLEFT),
                (client.right - 2, client.bottom / 2, HTRIGHT),
                (client.right / 2, 1, HTTOP),
                (client.right / 2, client.bottom - 2, HTBOTTOM),
            ] {
                let mut point = POINT { x, y };
                ClientToScreen(hwnd, &mut point).ok()?;
                let packed = u32::from(point.x as u16) | (u32::from(point.y as u16) << 16);
                assert_eq!(
                    SendMessageW(hwnd, WM_NCHITTEST, None, Some(LPARAM(packed as isize))).0,
                    code as isize
                );
            }
            set_caption_fullscreen(true);
            assert_eq!(route(20, 18)?, HTCLIENT as isize);
            set_caption_fullscreen(false);
            assert_eq!(route(100, 18)?, HTMINBUTTON as isize);
            assert_eq!(route(60, 18)?, HTMAXBUTTON as isize);
            assert_eq!(route(20, 18)?, HTCLOSE as isize);
            assert!(button(route(140, 18)? as usize).is_none());
            assert!(button(route(60, 42)? as usize).is_none());
            let down = |right| -> Result<()> {
                let hit = route(right, 18)?;
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    Some(WPARAM(hit as usize)),
                    Some(position(right, 18, true)?),
                );
                assert_eq!(GetCapture(), hwnd);
                Ok(())
            };
            let up = |right| -> Result<()> {
                SendMessageW(hwnd, WM_LBUTTONUP, None, Some(position(right, 18, false)?));
                assert_ne!(GetCapture(), hwnd);
                Ok(())
            };
            for right in [100, 60, 20] {
                down(right)?;
                up(right)?;
            }
            // Use WS_MAXIMIZE's state bit on the hidden HWND; the command
            // recorder prevents either maximize or restore from showing it.
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            SetWindowLongW(hwnd, GWL_STYLE, style | WS_MAXIMIZE.0 as i32);
            assert!(IsZoomed(hwnd).as_bool());
            down(60)?;
            SendMessageW(
                hwnd,
                WM_NCLBUTTONUP,
                Some(WPARAM(HTMAXBUTTON as usize)),
                Some(position(60, 18, true)?),
            );
            SetWindowLongW(hwnd, GWL_STYLE, style);
            down(60)?;
            up(100)?; // Release over a different button.
            down(60)?;
            ReleaseCapture()?; // Another window or operation took capture.
            up(60)?;
            down(20)?;
            SendMessageW(hwnd, WM_CANCELMODE, None, None);
            up(20)?;
            // An input callback must return before a system command can close or re-enter its HWND.
            COMMANDS.with_borrow(|commands| assert!(commands.is_empty()));
            let mut message = MSG::default();
            while PeekMessageW(
                &mut message,
                Some(hwnd),
                WM_SYSCOMMAND,
                WM_SYSCOMMAND,
                PM_REMOVE,
            )
            .as_bool()
            {
                DispatchMessageW(&message);
            }
            COMMANDS.with_borrow(|commands| {
                assert_eq!(commands, &[SC_MINIMIZE, SC_MAXIMIZE, SC_CLOSE, SC_RESTORE])
            });
            assert!(!IsWindowVisible(hwnd).as_bool());
        }
        Ok(())
    }
    #[test]
    fn caption_targets_match_dpi_and_preserve_restored_resize_edges() {
        for dpi in [96, 120, 144, 192] {
            let px = |dip: i32| (f64::from(dip) * f64::from(dpi) / 96.).round() as i32;
            let target = |x, y, max| hit(px(900), px(500), px(x), px(y), dpi, max);
            assert_eq!(target(779, 15, false), None);
            assert_eq!(target(782, 15, false), Some(HTMINBUTTON));
            assert_eq!(target(821, 15, false), Some(HTMAXBUTTON));
            assert_eq!(target(861, 15, false), Some(HTCLOSE));
            assert_eq!(
                target(850, CAPTION_HEIGHT as i32 - 1, false),
                Some(HTMAXBUTTON)
            );
            assert_eq!(target(850, CAPTION_HEIGHT as i32, false), None);
            for (x, y, code) in [
                (1, 1, HTTOPLEFT),
                (899, 1, HTTOPRIGHT),
                (899, 499, HTBOTTOMRIGHT),
                (1, 499, HTBOTTOMLEFT),
                (1, 250, HTLEFT),
                (899, 250, HTRIGHT),
                (450, 1, HTTOP),
                (450, 499, HTBOTTOM),
            ] {
                assert_eq!(target(x, y, false), Some(code));
                assert_ne!(target(x, y, true), Some(code));
            }
            assert_eq!(target(899, 1, true), Some(HTCLOSE));
        }
    }
}
