use windows::{
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    core::BOOL,
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateWindow {
    pub class: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[allow(
    unsafe_code,
    reason = "Enumerate visible IME window classes only, without reading window contents of other applications"
)]
// SAFETY: EnumWindows supplies hwnd and forwards the caller's live vector pointer.
unsafe extern "system" fn collect(hwnd: HWND, context: LPARAM) -> BOOL {
    // SAFETY: EnumWindows passes our live collection for the duration of this synchronous call.
    let output = unsafe { &mut *(context.0 as *mut Vec<CandidateWindow>) };
    let mut name = [0u16; 160];
    // SAFETY: The callback HWND comes from EnumWindows and the name buffer has the declared size.
    let size = unsafe { GetClassNameW(hwnd, &mut name) };
    let class = String::from_utf16_lossy(&name[..size.max(0) as usize]);
    let lower = class.to_ascii_lowercase();
    if lower.contains("candidate")
        || lower.contains("ime")
        || lower.contains("corewindow")
        || lower.contains("input")
        || lower.contains("xaml")
    {
        let mut r = RECT::default();
        // SAFETY: Query visibility of the enumerated opaque window handle.
        if unsafe{IsWindowVisible(hwnd)}.as_bool() &&
            // SAFETY: GetWindowRect writes to the initialized local RECT.
            unsafe{GetWindowRect(hwnd,&mut r)}.is_ok()
        {
            output.push(CandidateWindow {
                class,
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
    }
    BOOL(1)
}
#[allow(
    unsafe_code,
    reason = "Pass a synchronous bounded-lifetime accumulator to EnumWindows"
)]
pub fn visible() -> Vec<CandidateWindow> {
    let mut list = vec![];
    // SAFETY: The stack-owned Vec lives until EnumWindows has finished invoking collect.
    let _ = unsafe {
        EnumWindows(
            Some(collect),
            LPARAM((&mut list as *mut Vec<CandidateWindow>) as isize),
        )
    };
    list
}
