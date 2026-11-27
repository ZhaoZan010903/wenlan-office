//! Explicit operating-system probe. Activate only a fresh window owned by this
//! test process. Each keyboard injection checks foreground and focus. If Windows
//! enforces its foreground lock, one hit-tested click activates this probe window.
#![cfg(windows)]
#[path = "ime_support/application.rs"]
mod application;
#[path = "ime_support/candidate.rs"]
mod candidate;
#[path = "ime_support/frame.rs"]
mod frame;
use std::{
    thread,
    time::{Duration, Instant},
};
use wenlan_app::platform::{self, ImeEvent, PixelRect, Snapshot};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Result as WResult, w},
};

#[test]
fn utf16_rectangles_include_selection_clipping_and_empty_caret() {
    let mut s = Snapshot::default();
    s.text = "甲😀文".into();
    s.viewport = PixelRect {
        left: 0,
        top: 0,
        right: 100,
        bottom: 80,
    };
    let a = PixelRect {
        left: 5,
        top: 12,
        right: 24,
        bottom: 32,
    };
    let b = PixelRect {
        left: 24,
        top: 12,
        right: 49,
        bottom: 32,
    };
    let c = PixelRect {
        left: 49,
        top: 12,
        right: 107,
        bottom: 32,
    };
    s.glyphs = vec![(0..1, a), (1..3, b), (3..4, c)];
    s.carets = vec![(
        3,
        PixelRect {
            left: 49,
            right: 50,
            ..b
        },
    )];
    assert_eq!(
        s.text_rect(0..3),
        Some((PixelRect { right: 49, ..a }, false))
    );
    assert_eq!(
        s.text_rect(2..4),
        Some((
            PixelRect {
                left: 24,
                right: 100,
                ..a
            },
            true
        ))
    );
    assert_eq!(s.text_rect(3..3).unwrap().0.left, 49);
}
struct ProbeWindow(HWND, HWND);
#[allow(
    unsafe_code,
    reason = "Forward OS-provided messages of the private probe's window to the standard system procedure"
)]
// SAFETY: This callback is registered only for the test window's own class.
unsafe extern "system" fn probe_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: The HWND and message arguments are forwarded unchanged while valid.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
#[test]
fn combined_acp_uses_shaped_caret_and_wrapped_selection_is_clipped_to_view() {
    let upper = PixelRect {
        left: 70,
        top: -4,
        right: 92,
        bottom: 20,
    };
    let lower = PixelRect {
        left: 10,
        top: 20,
        right: 36,
        bottom: 46,
    };
    let upper_caret = PixelRect { right: 71, ..upper };
    let lower_caret = PixelRect { right: 11, ..lower };
    let snap = Snapshot {
        text: "e\u{301}文".into(),
        selection: 0..3,
        active_at_start: true,
        viewport: PixelRect {
            left: 4,
            top: 0,
            right: 96,
            bottom: 40,
        },
        carets: vec![
            (0, upper_caret),
            (2, lower_caret),
            (
                3,
                PixelRect {
                    left: 36,
                    right: 37,
                    ..lower
                },
            ),
        ],
        glyphs: vec![(0..2, upper), (2..3, lower)],
    };
    assert_eq!(
        snap.text_rect(1..1),
        Some((
            PixelRect {
                top: 0,
                ..upper_caret
            },
            true
        ))
    );
    assert_eq!(
        snap.text_rect(2..2),
        Some((
            PixelRect {
                bottom: 40,
                ..lower_caret
            },
            true
        ))
    );
    assert_eq!(
        snap.text_rect(1..3),
        Some((
            PixelRect {
                left: 10,
                top: 0,
                right: 92,
                bottom: 40
            },
            true
        ))
    );
    assert!(snap.text_rect(2..4).is_none());
}
fn activate_owned(hwnd: HWND) -> WResult<()> {
    activate_hit_checked(hwnd, false)
}
#[allow(
    unsafe_code,
    reason = "One hardware click activates only the verified owned window at its caption or its private document viewport; cursor and topmost state are restored"
)]
fn activate_hit_checked(hwnd: HWND, document: bool) -> WResult<()> {
    // SAFETY: Position queries write to live stack values. Each INPUT selects
    // its matching mouse union arm, and its slice lives through SendInput.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        if document || GetForegroundWindow() != hwnd {
            let mut old = POINT::default();
            GetCursorPos(&mut old)?;
            let mut rect = RECT::default();
            GetWindowRect(hwnd, &mut rect)?;
            let target = if document {
                POINT {
                    x: rect.left + (rect.right - rect.left) / 2,
                    y: rect.top + (rect.bottom - rect.top) / 2,
                }
            } else {
                POINT {
                    x: rect.left + 60,
                    y: rect.top + 16,
                }
            };
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )?;
            let result = (|| -> WResult<()> {
                if WindowFromPoint(target) != hwnd {
                    return Err(windows::core::Error::from_hresult(E_ABORT));
                }
                let xy = LPARAM(
                    (((target.y as u32 & 0xffff) << 16) | (target.x as u32 & 0xffff)) as isize,
                );
                let hit = SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(xy));
                if hit.0
                    == if document {
                        HTCLIENT as isize
                    } else {
                        HTCAPTION as isize
                    }
                {
                    println!(
                        "activate spawned window by verified hit-test at screen {}, {}",
                        target.x, target.y
                    );
                } else {
                    return Err(windows::core::Error::from_hresult(E_ABORT));
                }
                SetCursorPos(target.x, target.y)?;
                let mut actual = POINT::default();
                GetCursorPos(&mut actual)?;
                if actual != target || WindowFromPoint(actual) != hwnd {
                    return Err(windows::core::Error::from_hresult(E_ABORT));
                }
                let click = |state| INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dwFlags: state,
                            ..Default::default()
                        },
                    },
                };
                let n = SendInput(
                    &[click(MOUSEEVENTF_LEFTDOWN), click(MOUSEEVENTF_LEFTUP)],
                    std::mem::size_of::<INPUT>() as i32,
                );
                if n != 2 {
                    return Err(windows::core::Error::from_thread());
                }
                let _ = pump(Duration::from_millis(160));
                Ok(())
            })();
            let mut now = POINT::default();
            if GetCursorPos(&mut now).is_ok() && now == target {
                let _ = SetCursorPos(old.x, old.y);
            }
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
            result?;
        }
        let _ = SetFocus(Some(hwnd));
        Ok(())
    }
}
impl Drop for ProbeWindow {
    #[allow(
        unsafe_code,
        reason = "Destroy this probe's own HWND and restore original foreground only if focus has not gone elsewhere"
    )]
    fn drop(&mut self) {
        // SAFETY: The foreground query takes no pointer; compare its opaque result.
        let held = unsafe { GetForegroundWindow() } == self.0;
        platform::detach();
        // SAFETY: This guard destroys the test window on its creating thread.
        // The previously observed HWND is passed by value for best-effort restoration.
        unsafe {
            let _ = DestroyWindow(self.0);
            let _ = UnregisterClassW(w!("WenLan.Test.Pinyin.TextStore"), None);
            if held && !self.1.is_invalid() {
                let _ = SetForegroundWindow(self.1);
            }
        }
    }
}
fn geometry(text: &str, sel: usize, x: i32, y: i32) -> Snapshot {
    let mut snapshot = Snapshot {
        text: text.into(),
        selection: sel..sel,
        viewport: PixelRect {
            left: 0,
            top: 0,
            right: 650,
            bottom: 260,
        },
        ..Default::default()
    };
    let mut at = 0;
    let mut pos = x;
    for c in text.chars() {
        let end = at + c.len_utf16();
        snapshot.carets.push((
            at,
            PixelRect {
                left: pos,
                top: y,
                right: pos + 1,
                bottom: y + 24,
            },
        ));
        snapshot.glyphs.push((
            at..end,
            PixelRect {
                left: pos,
                top: y,
                right: pos + 20,
                bottom: y + 24,
            },
        ));
        at = end;
        pos += 20;
    }
    snapshot.carets.push((
        at,
        PixelRect {
            left: pos,
            top: y,
            right: pos + 1,
            bottom: y + 24,
        },
    ));
    snapshot
}
fn key(hwnd: HWND, vk: u16) -> WResult<()> {
    chord(hwnd, &[vk])
}
#[allow(
    unsafe_code,
    reason = "Inject one complete chord after checking the exact probe worker's foreground and focused window"
)]
fn chord(hwnd: HWND, keys: &[u16]) -> WResult<()> {
    // SAFETY: GUITHREADINFO records its struct size before the OS writes it.
    // Every INPUT has the keyboard tag and arm, and the array lives through SendInput.
    unsafe {
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut gui)?;
        if GetForegroundWindow() != hwnd || gui.hwndFocus != hwnd {
            return Err(windows::core::Error::from_hresult(E_ABORT));
        }
        let stroke = |vk: u16, flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) as u16,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        let sequence: Vec<_> = keys
            .iter()
            .map(|&v| stroke(v, KEYBD_EVENT_FLAGS(0)))
            .chain(keys.iter().rev().map(|&v| stroke(v, KEYEVENTF_KEYUP)))
            .collect();
        if SendInput(&sequence, std::mem::size_of::<INPUT>() as i32) != sequence.len() as u32 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(())
    }
}
#[allow(unsafe_code, reason = "Pump the UI thread owned by this test window")]
fn pump(duration: Duration) -> Vec<ImeEvent> {
    let until = Instant::now() + duration;
    let mut events = vec![];
    while Instant::now() < until {
        let mut msg = MSG::default();
        // SAFETY: PeekMessageW fills a live MSG. Only messages it returned for
        // this thread are translated and synchronously dispatched.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        events.extend(platform::drain());
        thread::sleep(Duration::from_millis(5));
    }
    events
}
#[test]
#[ignore = "interactive Windows desktop with Microsoft Pinyin; creates only its own test window"]
#[allow(
    unsafe_code,
    reason = "Create and focus an isolated test HWND to exercise the desktop's real Microsoft TIP"
)]
fn installed_microsoft_pinyin_reports_composition_and_one_chinese_commit()
-> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: Only the opaque foreground handle is saved; the call takes no pointer.
    let old = unsafe { GetForegroundWindow() };
    let class = w!("WenLan.Test.Pinyin.TextStore");
    // SAFETY: The class name and callback have static lifetime. The standard
    // window procedure receives no borrowed user data. Only the test uses the class.
    let hwnd = unsafe {
        let wc = WNDCLASSW {
            lpszClassName: class,
            lpfnWndProc: Some(probe_proc),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                (windows::Win32::Graphics::Gdi::COLOR_WINDOW.0 + 1) as usize as *mut _,
            ),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("文澜 - 微软拼音实机探针"),
            WS_OVERLAPPEDWINDOW,
            120,
            100,
            680,
            320,
            None,
            None,
            None,
            None,
        )?
    };
    let _window = ProbeWindow(hwnd, old);
    platform::attach(hwnd.0 as isize)?;
    activate_owned(hwnd)?;
    platform::focus(true)?;
    platform::use_test_pinyin()?;
    platform::sync(geometry("", 0, 45, 42))?;
    let _ = pump(Duration::from_millis(400));
    println!("active {:?}", platform::profile_description());
    println!("before {:?}", candidate::visible());
    let base_frame = frame::Frame::capture(hwnd)?;
    base_frame.save("00-before")?;
    let mut trace = vec![];
    let mut projected = String::new();
    for (i, vk) in [b'N', b'I', b'H', b'A', b'O'].into_iter().enumerate() {
        key(hwnd, u16::from(vk))?;
        for ev in pump(Duration::from_millis(190)) {
            if let ImeEvent::Preedit { text, .. } = &ev {
                projected = text.clone();
            }
            println!("{ev:?}");
            trace.push(ev);
        }
        println!(
            "candidates after {}: {:?}",
            char::from(vk),
            candidate::visible()
        );
        let current = frame::Frame::capture(hwnd)?;
        current.save(&format!("{:02}-{}", i + 1, char::from(vk)))?;
        println!(
            "visible-only change in owned client at {},{}: {:?}",
            base_frame.x,
            base_frame.y,
            base_frame.changed(&current)
        );
        platform::sync(geometry(
            &projected,
            projected.encode_utf16().count(),
            45 + i as i32 * 23,
            42 + i as i32 * 12,
        ))?;
    }
    if std::env::var_os("WENLAN_IME_NATIVE_MOVE").is_some() {
        // SAFETY: Move only this test's owned window. Preserve focus and z-order.
        unsafe {
            if GetForegroundWindow() != hwnd {
                return Err("foreground moved away".into());
            }
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds)?;
            SetWindowPos(
                hwnd,
                None,
                bounds.left + 45,
                bounds.top + 55,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )?;
        }
        platform::layout_changed()?;
        trace.extend(pump(Duration::from_millis(800)));
        let current = frame::Frame::capture(hwnd)?;
        current.save("06-window-moved")?;
        let (target_x, target_y) = (current.x + 137, current.y + 90 + 24);
        println!(
            "moved window ({},{}) -> ({},{}), expected candidate near ({target_x},{target_y}); visible first mark {:?}",
            base_frame.x,
            base_frame.y,
            current.x,
            current.y,
            current.candidate_mark(&base_frame, target_x, target_y)
        );
        assert!(
            current
                .candidate_mark(&base_frame, target_x, target_y)
                .is_some(),
            "candidate did not follow its real HWND"
        );
    }
    if std::env::var_os("WENLAN_IME_FOLLOW_WINDOW").is_some() {
        // Keep the same composition and UTF-16 selection while changing just
        // its layout. The reference frame contains the blank owned window.
        let target = (45, 36);
        platform::sync(geometry(
            &projected,
            projected.encode_utf16().count(),
            target.0,
            target.1,
        ))?;
        let anchor = base_frame.x + target.0;
        let bottom = base_frame.y + target.1 + 24;
        let start = Instant::now();
        loop {
            trace.extend(pump(Duration::from_millis(120)));
            let current = frame::Frame::capture(hwnd)?;
            if let Some((x, y)) = current.candidate_mark(&base_frame, anchor, bottom) {
                if y - bottom < 20 {
                    println!(
                        "static composition geometry-only change: anchor ({anchor},{bottom}), candidate mark ({x},{y})"
                    );
                    current.save("06-repositioned")?;
                    break;
                }
            }
            if start.elapsed() > Duration::from_secs(3) {
                current.save("06-geometry-only-failed")?;
                return Err("same-composition native candidate did not follow new geometry".into());
            }
        }
    }
    key(hwnd, VK_SPACE.0)?;
    for ev in pump(Duration::from_millis(500)) {
        println!("{ev:?}");
        trace.push(ev);
    }
    if !trace.iter().any(|e| matches!(e, ImeEvent::Commit { .. })) {
        key(hwnd, b'1'.into())?;
        trace.extend(pump(Duration::from_millis(250)));
    }
    assert!(
        trace
            .iter()
            .any(|e| matches!(e,ImeEvent::Preedit{text,..} if !text.is_empty())),
        "installed TIP produced no preedit: {trace:?}"
    );
    let commits = trace
        .iter()
        .filter_map(|e| {
            if let ImeEvent::Commit { text, .. } = e {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(commits.len(), 1, "{trace:?}");
    assert!(
        commits[0]
            .chars()
            .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)),
        "{commits:?}"
    );
    Ok(())
}
