//! Store the normal Win32 placement even when the current window is maximized.
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
            MonitorFromRect, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{
            GetWindowPlacement, SW_SHOWMAXIMIZED, SW_SHOWNORMAL, SetWindowPlacement,
            WINDOWPLACEMENT,
        },
    },
    core::Result,
};

fn read(raw: isize) -> Result<(HWND, WINDOWPLACEMENT)> {
    let handle = HWND(raw as *mut _);
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    #[allow(
        unsafe_code,
        reason = "Read the owned window's normal restore rectangle on its UI thread"
    )]
    // SAFETY: raw is the HWND provided by iced for this window, and placement is a sized live output buffer.
    unsafe { GetWindowPlacement(handle, &mut placement) }?;
    Ok((handle, placement))
}
pub fn normal_placement(raw: isize) -> Option<[i32; 4]> {
    let rect = read(raw).ok()?.1.rcNormalPosition;
    Some([rect.left, rect.top, rect.right, rect.bottom])
}
pub fn restore_placement(raw: isize, stored: Option<[i32; 4]>, maximize: bool) -> Result<()> {
    if stored.is_none() && !maximize {
        return Ok(());
    }
    let (handle, mut placement) = read(raw)?;
    if let Some([left, top, right, bottom]) = stored
        && (320..=32768).contains(&right.saturating_sub(left))
        && (200..=32768).contains(&bottom.saturating_sub(top))
    {
        let caption = RECT {
            left,
            top,
            right,
            bottom: top.saturating_add(24),
        };
        #[allow(
            unsafe_code,
            reason = "Check whether the saved title bar still intersects a connected monitor"
        )]
        // SAFETY: MonitorFromRect reads the stack RECT during this call and returns a system-owned handle.
        let monitor = unsafe { MonitorFromRect(&caption, MONITOR_DEFAULTTONULL) };
        if monitor.is_invalid() {
            let mut screen = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            #[allow(
                unsafe_code,
                reason = "Center a disconnected monitor's saved frame on the current monitor"
            )]
            // SAFETY: handle is the live desktop HWND. GetMonitorInfoW fills the sized stack buffer.
            let found = unsafe {
                GetMonitorInfoW(
                    MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST),
                    &mut screen,
                )
            }
            .as_bool();
            if found {
                let work = screen.rcWork;
                let width = (right - left).min(work.right - work.left);
                let height = (bottom - top).min(work.bottom - work.top);
                // WINDOWPLACEMENT normal coordinates exclude the taskbar workspace offset.
                let left = screen.rcMonitor.left + (work.right - work.left - width) / 2;
                let top = screen.rcMonitor.top + (work.bottom - work.top - height) / 2;
                placement.rcNormalPosition = RECT {
                    left,
                    top,
                    right: left + width,
                    bottom: top + height,
                };
            }
        } else {
            placement.rcNormalPosition = RECT {
                left,
                top,
                right,
                bottom,
            };
        }
    }
    placement.showCmd = if maximize {
        SW_SHOWMAXIMIZED
    } else {
        SW_SHOWNORMAL
    }
    .0 as u32;
    #[allow(
        unsafe_code,
        reason = "Apply the validated normal rectangle to the owned desktop window"
    )]
    // SAFETY: handle and initialized placement came from GetWindowPlacement for this live window.
    unsafe {
        SetWindowPlacement(handle, &placement)
    }
}
