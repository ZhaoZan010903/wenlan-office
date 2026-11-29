//! End-to-end evidence uses the same Worker entry point as the real launcher.
use super::*;
use std::{
    io::Write,
    path::PathBuf,
    process::{Child, Command, Stdio},
};
struct Worker(Child, HWND, HWND);
fn original_selection_intact(state_log: &str, text: &str) -> bool {
    let Some(checkpoint) = state_log
        .lines()
        .last()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
    else {
        return false;
    };
    let e = &checkpoint["State"]["editor"];
    e["text"] == text
        && e["span"]["anchor"]["byte"] == 3
        && e["span"]["focus"]["byte"] == 9
        && e["undo"].as_array().is_some_and(Vec::is_empty)
        && e["draft"].is_null()
}
fn wait_log(path: &std::path::Path, timeout: Duration, wanted: impl Fn(&str) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if std::fs::read_to_string(path).is_ok_and(|s| wanted(&s)) {
            return true;
        }
        thread::sleep(Duration::from_millis(80));
    }
    false
}
fn measure(
    dir: &std::path::Path,
    tag: &str,
    trace: &std::path::Path,
    baseline: &frame::Frame,
    current: &frame::Frame,
) -> Result<Option<(i32, i32)>, Box<dyn std::error::Error>> {
    let log = std::fs::read_to_string(trace)?;
    let rect = log.lines().rev().find_map(|line| {
        line.strip_prefix("tsf Trace(\"GetTextExt ACP 1..")
            .and_then(|s| s.split_once(" screen "))
            .filter(|(end, _)| end.parse::<i32>().is_ok_and(|end| end > 1))
            .and_then(|(_, s)| s.strip_suffix("\")"))
    });
    let coords: Vec<i32> = if std::env::var_os("WENLAN_AB_ICED").is_some() {
        let bb = log.lines().rev().find_map(|line| {
            line.split_once("caret=Box2 { x: ")
                .and_then(|(_, v)| v.split_once(" }"))
                .map(|(v, _)| v)
        });
        let numbers = bb
            .unwrap_or_default()
            .replace(", y: ", ",")
            .replace(", width: ", ",")
            .replace(", height: ", ",");
        let fields: Vec<f32> = numbers.split(',').filter_map(|n| n.parse().ok()).collect();
        if let [x, y, w, h] = fields[..] {
            vec![
                current.x + x.round() as i32,
                current.y + y.round() as i32,
                current.x + (x + w).round() as i32,
                current.y + (y + h).round() as i32,
            ]
        } else {
            vec![]
        }
    } else {
        rect.unwrap_or_default()
            .split(',')
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    if let [x, _, _, bottom] = coords[..]
        && let Some((mx, my)) = current.candidate_mark(baseline, x, bottom)
    {
        std::fs::write(
            dir.join(format!("{tag}-position.txt")),
            format!(
                "screen anchor_x={x} line_bottom={bottom} first_blue_mark_x={mx} first_blue_mark_y={my} delta_x={} delta_y={}",
                mx - x,
                my - bottom
            ),
        )?;
        return Ok(Some((mx, my)));
    }
    if std::env::var_os("WENLAN_IME_MEASURE_LIGHT_THEME").is_some() {
        return Err(format!(
            "{tag}: missing preedit screen rectangle or first selection mark in actual screenshot"
        )
        .into());
    }
    Ok(None)
}
#[allow(
    unsafe_code,
    reason = "Drive only the spawned window's ordinary wheel messages and move that same foreground HWND"
)]
fn follow_window(
    scenario: &str,
    hwnd: HWND,
    dir: &std::path::Path,
    trace: &std::path::Path,
    baseline: &frame::Frame,
    first: (i32, i32),
) -> Result<(), Box<dyn std::error::Error>> {
    if scenario == "move" {
        return follow_move(hwnd, dir, trace, baseline, first);
    }
    let pack =
        |x: i32, y: i32| LPARAM((((y as u32 & 0xffff) << 16) | (x as u32 & 0xffff)) as isize);
    // SAFETY: Both messages target the foreground worker and carry integer fields
    // only. WM_MOUSEMOVE takes client coordinates and WM_MOUSEWHEEL takes screen coordinates.
    unsafe {
        if GetForegroundWindow() != hwnd {
            return Err("probe lost focus before its wheel test".into());
        }
        PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), pack(300, 320))?;
        PostMessageW(
            Some(hwnd),
            WM_MOUSEWHEEL,
            WPARAM(((-120i32 as u32) << 16) as usize),
            pack(baseline.x + 300, baseline.y + 320),
        )?;
    }
    if !wait_log(trace, Duration::from_secs(5), |s| {
        s.lines()
            .rev()
            .filter(|s| s.starts_with("frame "))
            .take(1)
            .any(|l| l.contains("phase=Preedit") && !l.contains("scroll=[0.0, 0.0]"))
    }) {
        return Err("worker did not apply wheel during preedit".into());
    }
    let start = Instant::now();
    let mut after_key = false;
    loop {
        thread::sleep(Duration::from_millis(140));
        let current = frame::Frame::capture(hwnd)?;
        let label = if after_key {
            "scrolled-after-key"
        } else {
            "scrolled"
        };
        let pos = measure(dir, label, trace, baseline, &current)
            .ok()
            .flatten();
        if let Some(p) = pos
            && p.1 < first.1
            && (scenario != "scroll-next-key" || after_key)
        {
            current.save(label)?;
            return Ok(());
        }
        if !after_key && start.elapsed() > Duration::from_secs(3) {
            current.save("scrolled")?;
            if scenario != "scroll-next-key" {
                return Err("visible candidate did not move upwards with vertical scroll".into());
            }
            key(hwnd, b'O'.into())?;
            after_key = true;
        }
        if start.elapsed() > Duration::from_secs(8) {
            return Err("visible candidate did not move even after the next typed letter".into());
        }
    }
}
#[allow(
    unsafe_code,
    reason = "Move only the explicitly spawned worker's top-level, foreground HWND"
)]
fn follow_move(
    hwnd: HWND,
    dir: &std::path::Path,
    trace: &std::path::Path,
    baseline: &frame::Frame,
    first: (i32, i32),
) -> Result<(), Box<dyn std::error::Error>> {
    let mut rect = RECT::default();
    // SAFETY: Move only the foreground test window. Coordinates are from its
    // current rectangle. No user window is resized, activated or reordered.
    unsafe {
        if GetForegroundWindow() != hwnd {
            return Err("probe lost focus before its move test".into());
        }
        GetWindowRect(hwnd, &mut rect)?;
        SetWindowPos(
            hwnd,
            None,
            rect.left + 36,
            rect.top + 28,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    thread::sleep(Duration::from_millis(500));
    let moved = frame::Frame::capture(hwnd)?;
    moved.save("tsf-moved")?;
    let third =
        measure(dir, "moved", trace, baseline, &moved)?.ok_or("moved candidate marker absent")?;
    let shift = (moved.x - baseline.x, moved.y - baseline.y);
    if shift == (0, 0) || (third.0 - first.0, third.1 - first.1) != shift {
        return Err(format!(
            "window delta {shift:?}, visible first candidate {first:?} -> {third:?}"
        )
        .into());
    }
    Ok(())
}
impl Drop for Worker {
    #[allow(
        unsafe_code,
        reason = "Close only the spawned probe's window and restore focus if the probe still owns it"
    )]
    fn drop(&mut self) {
        // SAFETY: GetForegroundWindow takes no pointer; only its opaque handle is compared.
        let held = unsafe { GetForegroundWindow() } == self.1;
        if !self.1.is_invalid() {
            // SAFETY: The HWND was identified from the child's PID and caption.
            // WM_CLOSE carries no pointer across the process boundary.
            unsafe {
                let _ = PostMessageW(Some(self.1), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        for _ in 0..50 {
            if self.0.try_wait().ok().flatten().is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20))
        }
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
        if held && !self.2.is_invalid() {
            // SAFETY: The saved foreground HWND is passed by value for best-effort restoration.
            unsafe {
                let _ = SetForegroundWindow(self.2);
            }
        }
    }
}
#[allow(
    unsafe_code,
    reason = "Find only a visible top-level HWND belonging to the explicitly spawned worker PID"
)]
// SAFETY: Called only by synchronous EnumWindows with the live search tuple as token.
unsafe extern "system" fn find(hwnd: HWND, token: LPARAM) -> windows::core::BOOL {
    // SAFETY: EnumWindows invokes synchronously with our live (PID, HWND) pair.
    let item = unsafe { &mut *(token.0 as *mut (u32, HWND)) };
    let mut pid = 0;
    // SAFETY: The enumerator supplies an opaque HWND. The PID slot and bounded
    // title buffer remain writable throughout their respective Win32 calls.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == item.0 && IsWindowVisible(hwnd).as_bool() {
            let mut title = [0u16; 128];
            let n = GetWindowTextW(hwnd, &mut title);
            let title = String::from_utf16_lossy(&title[..n.max(0) as usize]);
            if title.contains("原生渲染与输入探针") || title == "文澜 WenLan · 本地办公"
            {
                item.1 = hwnd;
                return windows::core::BOOL(0);
            }
        }
    }
    windows::core::BOOL(1)
}
#[test]
#[ignore = "requires WENLAN_IME_APP path, an interactive desktop, and active Chinese Microsoft Pinyin"]
#[allow(
    unsafe_code,
    reason = "Operating-system verification of a specifically spawned GUI worker and its client area"
)]
fn desktop_probe_replaces_selection_and_undoes_exactly_once()
-> Result<(), Box<dyn std::error::Error>> {
    let exe = PathBuf::from(
        std::env::var_os("WENLAN_IME_APP")
            .ok_or("set WENLAN_IME_APP to the built wenlan-app executable")?,
    );
    let dir = PathBuf::from(
        std::env::var_os("WENLAN_IME_EVIDENCE")
            .ok_or("set WENLAN_IME_EVIDENCE to the evidence directory")?,
    );
    std::fs::create_dir_all(&dir)?;
    let iced = std::env::var_os("WENLAN_AB_ICED").is_some();
    let prefix = if iced { "iced" } else { "tsf" };
    let states = dir.join(format!("{prefix}-state.jsonl"));
    let trace = dir.join(format!("{prefix}-app.log"));
    let mut command = Command::new(exe);
    command.arg("--probe-worker");
    if iced {
        command.arg("--iced-ime");
    }
    if std::env::var_os("WENLAN_IME_SOFTWARE").is_some() {
        command.arg("--software").env("ICED_BACKEND", "tiny-skia");
    }
    // SAFETY: Query only the foreground handle, solely for conditional restoration.
    let old = unsafe { GetForegroundWindow() };
    std::fs::write(&trace, [])?;
    let mut child = command
        .env("WENLAN_PROBE_TRACE", &trace)
        .env("WENLAN_PROBE_MICROSOFT_PINYIN", "1")
        .stdin(Stdio::piped())
        .stdout(std::fs::File::create(&states)?)
        .stderr(std::fs::File::create(
            dir.join(format!("{prefix}-stderr.txt")),
        )?)
        .spawn()?;
    let input = r#"{"editor":{"version":1,"text":"甲旧字乙","span":{"anchor":{"byte":3,"upstream":false},"focus":{"byte":9,"upstream":false}},"phase":"Closed","draft":null,"undo":[],"redo":[],"preferred_x":null},"zoom":1,"scroll":[0,0],"frozen":false}"#;
    let zoom = std::env::var("WENLAN_IME_ZOOM")
        .unwrap_or_else(|_| "1".into())
        .parse::<f32>()?;
    if ![1.0, 1.25, 1.5, 2.0].contains(&zoom) {
        return Err("unsupported probe zoom".into());
    }
    let scenario = std::env::var("WENLAN_IME_SCENARIO").unwrap_or_default();
    if !["", "scroll", "move", "scroll-next-key"].contains(&scenario.as_str()) {
        return Err("unknown WENLAN_IME_SCENARIO".into());
    }
    let follow = !scenario.is_empty();
    let suffix = if follow {
        "\\n第二行\\n第三行\\n第四行"
    } else {
        ""
    };
    let before = format!("\"text\":\"甲旧字乙{suffix}\"");
    let after = format!("\"text\":\"甲你好乙{suffix}\"");
    let input = input
        .replace("\"zoom\":1", &format!("\"zoom\":{zoom}"))
        .replace("\"text\":\"甲旧字乙\"", &before)
        .replace(
            "\"frozen\":false",
            if follow {
                "\"frozen\":true"
            } else {
                "\"frozen\":false"
            },
        );
    let resume: serde_json::Value = serde_json::from_str(&input)?;
    let original = resume["editor"]["text"]
        .as_str()
        .ok_or("missing fixture text")?;
    child
        .stdin
        .take()
        .ok_or("worker stdin")?
        .write_all(input.as_bytes())?;
    let mut worker = Worker(child, HWND::default(), old);
    for _ in 0..350 {
        let mut found = (worker.0.id(), HWND::default());
        // SAFETY: find receives only this live stack pair during synchronous enumeration.
        let _ = unsafe {
            EnumWindows(
                Some(find),
                LPARAM((&mut found as *mut (u32, HWND)) as isize),
            )
        };
        if !found.1.is_invalid() {
            worker.1 = found.1;
            break;
        }
        if let Some(s) = worker.0.try_wait()? {
            return Err(format!("worker exited {s}").into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    let hwnd = worker.1;
    if hwnd.is_invalid() {
        return Err("probe window did not appear".into());
    }
    activate_owned(hwnd)?;
    if !iced {
        assert!(wait_log(&trace, Duration::from_secs(20), |s| s.contains("host TSF")));
    }
    thread::sleep(Duration::from_millis(900));
    let initial = frame::Frame::capture(hwnd)?;
    std::fs::write(
        dir.join(format!("{prefix}-client.txt")),
        format!("{} {} {} {}", initial.x, initial.y, initial.w, initial.h),
    )?;
    initial.save(&format!("{prefix}-initial"))?;
    if !original_selection_intact(&std::fs::read_to_string(&states)?, original) {
        return Err("fixture text, selection or undo changed before the first test key".into());
    }
    key(hwnd, b'N'.into())?;
    wait_log(&trace, Duration::from_secs(4), |s| {
        s.contains("phase=Preedit") || s.contains("tsf Start")
    });
    let mut log = std::fs::read_to_string(&trace)?;
    if !log.contains("phase=Preedit") && !log.contains("tsf Start") {
        // The Pinyin profile remembers English/Chinese mode. Undo the one
        // Latin probe character, then toggle the profile with its Shift key.
        chord(hwnd, &[VK_CONTROL.0, b'Z'.into()])?;
        thread::sleep(Duration::from_millis(160));
        key(hwnd, VK_SHIFT.0)?;
        thread::sleep(Duration::from_millis(250));
        key(hwnd, b'N'.into())?;
        thread::sleep(Duration::from_millis(250));
    }
    for (vk, word) in [(b'I', "ni"), (b'H', "h"), (b'A', "ha"), (b'O', "hao")] {
        if vk == b'O' && scenario == "scroll-next-key" {
            break;
        }
        key(hwnd, vk.into())?;
        wait_log(&states, Duration::from_secs(8), |s| {
            s.lines()
                .last()
                .unwrap_or_default()
                .split("\"draft\":")
                .nth(1)
                .is_some_and(|suffix| suffix.contains(word))
        });
    }
    thread::sleep(Duration::from_millis(300));
    let candidate = frame::Frame::capture(hwnd)?;
    candidate.save(&format!("{prefix}-candidate"))?;
    let pos = measure(&dir, "candidate", &trace, &initial, &candidate)?;
    if follow {
        follow_window(
            &scenario,
            hwnd,
            &dir,
            &trace,
            &initial,
            pos.ok_or("initial candidate mark absent")?,
        )?
    }
    key(hwnd, VK_SPACE.0)?;
    wait_log(&states, Duration::from_secs(15), |s| {
        s.lines().last().unwrap_or_default().contains(&after)
    });
    let state = std::fs::read_to_string(&states)?;
    if !state.lines().last().unwrap_or_default().contains(&after) {
        return Err(format!(
            "worker did not replace selected text; inspect {}",
            states.display()
        )
        .into());
    }
    chord(hwnd, &[VK_CONTROL.0, b'Z'.into()])?;
    wait_log(&states, Duration::from_secs(12), |s| {
        s.lines().last().unwrap_or_default().contains(&before)
    });
    let state = std::fs::read_to_string(&states)?;
    assert!(state.lines().last().unwrap_or_default().contains(&before));
    assert!(
        original_selection_intact(&state, original),
        "Undo must restore the original UTF-8 byte selection 3..9 with an empty undo stack"
    );
    log = std::fs::read_to_string(&trace)?;
    assert!(log.contains("undo=1"));
    if !iced {
        assert_eq!(log.lines().filter(|s| s.contains("tsf Commit")).count(), 1);
    }
    frame::Frame::capture(hwnd)?.save(&format!("{prefix}-undo"))?;
    println!("selection restored; evidence {}", dir.display());
    Ok(())
}

fn wait_slide(
    hwnd: HWND,
    size: (i32, i32),
    color: Option<[u8; 3]>,
) -> anyhow::Result<frame::Frame> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let captured = frame::Frame::capture(hwnd)?;
        if (captured.w, captured.h) == size {
            let index = ((captured.h as usize * 9 / 10) * captured.w as usize
                + captured.w as usize / 2)
                * 4;
            let bgr = &captured.bgra[index..index + 3];
            if color.is_none_or(|rgb| {
                [bgr[2], bgr[1], bgr[0]]
                    .into_iter()
                    .zip(rgb)
                    .all(|(a, b)| a.abs_diff(b) < 12)
            }) {
                return Ok(captured);
            }
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "放映未显示预期页面，目标 {size:?} / {color:?}，实测 {}×{}",
            captured.w,
            captured.h
        );
        thread::sleep(Duration::from_millis(160));
    }
}
#[allow(
    unsafe_code,
    reason = "Read the active worker's monitor dimensions using its verified HWND"
)]
fn verify_show_keys(hwnd: HWND) -> anyhow::Result<()> {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    let window = frame::Frame::capture(hwnd)?;
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: hwnd belongs to the worker. GetMonitorInfoW only writes to this live stack object.
    unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .ok()?;
    }
    let rect = monitor.rcMonitor;
    let fullscreen = (rect.right - rect.left, rect.bottom - rect.top);
    let first = Some([205, 241, 210]);
    let second = Some([231, 210, 170]);
    key(hwnd, VK_F5.0)?;
    wait_slide(hwnd, fullscreen, first)?.save("F5第一页")?;
    key(hwnd, VK_RIGHT.0)?;
    wait_slide(hwnd, fullscreen, second)?;
    key(hwnd, VK_LEFT.0)?;
    wait_slide(hwnd, fullscreen, first)?;
    key(hwnd, VK_SPACE.0)?;
    wait_slide(hwnd, fullscreen, second)?;
    key(hwnd, VK_ESCAPE.0)?;
    wait_slide(hwnd, (window.w, window.h), None)?;
    chord(hwnd, &[VK_SHIFT.0, VK_F5.0])?;
    wait_slide(hwnd, fullscreen, second)?.save("Shift-F5当前页")?;
    key(hwnd, VK_ESCAPE.0)?;
    wait_slide(hwnd, (window.w, window.h), None)?;
    println!(
        "F5 / Right / Left / Space / Esc / Shift+F5 / Esc verified by owned client dimensions and slide pixels: {fullscreen:?}"
    );
    Ok(())
}

/// Confirm the text that was actually serialized, including shared spreadsheet strings.
fn office_contains(path: &std::path::Path, text: &str) -> anyhow::Result<bool> {
    use wenlan_ooxml::{docx::Document, opc::Package, pptx::Presentation, xlsx::Spreadsheet};
    let file = std::fs::File::open(path)?;
    if path.extension().is_some_and(|v| v == "pptx") {
        let mut deck = Presentation::open(file, Default::default())?;
        let page = deck.slides()[0].id;
        return Ok(deck
            .resolved_layer(page)?
            .objects
            .iter()
            .any(|s| s.text().contains(text)));
    }
    let mut package = Package::open(file, Default::default())?;
    if path.extension().is_some_and(|v| v == "docx") {
        Ok(Document::read(&mut package)?
            .try_body()?
            .text()
            .contains(text))
    } else {
        Ok(Spreadsheet::read(&mut package)?
            .sheets
            .iter()
            .any(|s| s.cells.values().any(|v| v.value.to_string().contains(text))))
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop and the installed Microsoft Pinyin profile"]
#[allow(
    unsafe_code,
    reason = "Identify the test worker by its PID and route ordinary keyboard input only while that HWND owns focus"
)]
fn desktop_office_pinyin_commits_and_persists_in_all_three_packages() -> anyhow::Result<()> {
    use wenlan_app::local::Local;
    use wenlan_ooxml::{
        docx::Document,
        pptx::DeckBuilder,
        xlsx::{Spreadsheet, Worksheet},
    };
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("documents");
    let profile = temp.path().join("profile");
    std::fs::create_dir(&root)?;
    Local::open(&profile)?.select_root(&root)?;
    let exe = std::env::var_os("WENLAN_IME_APP")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_wenlan-app")));
    let evidence = std::env::var_os("WENLAN_IME_EVIDENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().into());
    std::fs::create_dir_all(&evidence)?;
    // SAFETY: The foreground window is captured only to restore it on drop.
    let old = unsafe { GetForegroundWindow() };
    let mut previous: Option<Worker> = None;
    for (ext, screen) in [
        ("xlsx", "16-excel-edit"),
        ("docx", "17-word-edit"),
        ("pptx", "18-slides-edit"),
    ] {
        let path = root.join(format!("办公输入.{ext}"));
        let mut bytes = Vec::new();
        match ext {
            "xlsx" => Spreadsheet::new(Worksheet::new(
                wenlan_model::id::SheetId::from_u128(1)?,
                "工作表1",
                "xl/worksheets/sheet1.xml",
            ))
            .write(&mut bytes)?,
            "docx" => Document::new().write_new(&mut bytes)?,
            _ => {
                use wenlan_ooxml::pptx::{LayoutKind, PageId, SlideDraft};
                let mut deck = DeckBuilder::default();
                let mut first = SlideDraft::new(PageId(256), LayoutKind::Cover, "首页", "", "");
                first.background = Some("CDF1D2".into());
                let mut second = SlideDraft::new(PageId(257), LayoutKind::Body, "第二页", "", "");
                second.background = Some("E7D2AA".into());
                deck.slides = vec![first, second];
                deck.write(&mut bytes)?;
            }
        };
        std::fs::write(&path, bytes)?;
        let trace = evidence.join(format!("{ext}-tsf.log"));
        std::fs::write(&trace, [])?;
        let frames = temp.path().join(ext);
        let mut cmd = Command::new(&exe);
        if std::env::var_os("WENLAN_IME_SOFTWARE").is_some() {
            cmd.arg("--software").env("ICED_BACKEND", "tiny-skia");
        }
        let child = cmd
            .args(["--desktop-worker", "--measure-step6"])
            .arg(&frames)
            .args(["--capture-hold-ms", "120000", "--profile"])
            .arg(&profile)
            .arg(&path)
            .env("WENLAN_PROBE_MICROSOFT_PINYIN", "1")
            .env("WENLAN_STEP6_IME_TRACE", &trace)
            .spawn()?;
        let mut worker = Worker(child, HWND::default(), old);
        let pid = worker.0.id();
        anyhow::ensure!(
            wait_log(
                &frames.join(format!("{screen}.json")),
                Duration::from_secs(35),
                |s| {
                    serde_json::from_str::<serde_json::Value>(s)
                        .is_ok_and(|m| m["pid"] == pid && m["screen"] == screen)
                }
            ),
            "{ext} editor did not reach its own window"
        );
        let mut found = (pid, HWND::default());
        // SAFETY: EnumWindows only borrows this stack record synchronously.
        unsafe {
            EnumWindows(
                Some(find),
                LPARAM((&mut found as *mut (u32, HWND)) as isize),
            )
            .ok();
        }
        let hwnd = found.1;
        anyhow::ensure!(!hwnd.is_invalid(), "{ext}: missing owned HWND");
        worker.1 = hwnd;
        activate_hit_checked(hwnd, true)?;
        drop(previous.take());
        key(hwnd, VK_F2.0)?;
        thread::sleep(Duration::from_millis(420));
        key(hwnd, b'N'.into())?;
        let started = |s: &str| s.lines().any(|l| l.ends_with(" Start"));
        if !wait_log(&trace, Duration::from_secs(2), started) {
            chord(hwnd, &[VK_CONTROL.0, b'Z'.into()])?;
            key(hwnd, VK_SHIFT.0)?;
            thread::sleep(Duration::from_millis(300));
            key(hwnd, b'N'.into())?;
        }
        anyhow::ensure!(
            wait_log(&trace, Duration::from_secs(6), started),
            "{ext}: no Microsoft Pinyin composition"
        );
        for ch in b"IHAO" {
            key(hwnd, (*ch).into())?;
            thread::sleep(Duration::from_millis(190));
        }
        key(hwnd, VK_SPACE.0)?;
        anyhow::ensure!(
            wait_log(&trace, Duration::from_secs(6), |s| s
                .lines()
                .any(|l| l.ends_with(" Commit"))),
            "{ext}: no TSF commit"
        );
        chord(hwnd, &[VK_CONTROL.0, b'S'.into()])?;
        let deadline = Instant::now() + Duration::from_secs(12);
        while !office_contains(&path, "你好").unwrap_or(false) {
            anyhow::ensure!(
                Instant::now() < deadline,
                "{ext}: package reopened without committed text"
            );
            thread::sleep(Duration::from_millis(100));
        }
        std::fs::copy(&path, evidence.join(format!("中文输入回读.{ext}")))?;
        if ext == "pptx" {
            verify_show_keys(hwnd)?;
        }
        println!(
            "{ext} PID {pid}: TSF Start / Preedit / Commit; Ctrl+S; reopened package contains 你好"
        );
        previous = Some(worker);
    }
    Ok(())
}

#[test]
#[ignore = "requires an interactive Windows desktop and the installed Microsoft Pinyin profile"]
#[allow(
    unsafe_code,
    reason = "Identify and foreground only the newly launched private desktop worker; reuse foreground-guarded SendInput for every key"
)]
fn desktop_writing_pinyin_replaces_and_undoes_in_real_markdown_and_txt() -> anyhow::Result<()> {
    use wenlan_app::local::Local;
    // Cargo launches integration tests in the member crate. Resolve the
    // documented target/... paths relative to the workspace product directory.
    let artifact_path = |p: std::ffi::OsString| {
        let path = PathBuf::from(p);
        if path.starts_with("target") {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(path)
        } else {
            path
        }
    };
    let exe = std::env::var_os("WENLAN_IME_APP")
        .map(artifact_path)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_wenlan-app")));
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let disk = temp.path().join("disk");
    std::fs::create_dir(&disk)?;
    Local::open(&profile)?.select_root(&disk)?;
    // SAFETY: GetForegroundWindow does not dereference a caller-owned pointer.
    let old = unsafe { GetForegroundWindow() };
    let mut previous_window: Option<Worker> = None;
    let evidence = std::env::var_os("WENLAN_IME_EVIDENCE")
        .map(artifact_path)
        .unwrap_or_else(|| temp.path().to_owned());
    std::fs::create_dir_all(&evidence)?;
    for ext in ["md", "txt"] {
        let path = disk.join(format!("微软拼音.{ext}"));
        let original = "甲旧字乙";
        std::fs::write(&path, original)?;
        let trace = evidence.join(format!("writing-{ext}-tsf.log"));
        std::fs::write(&trace, [])?;
        let frames = temp.path().join(format!("frames-{ext}"));
        let mut command = Command::new(&exe);
        if std::env::var_os("WENLAN_IME_SOFTWARE").is_some() {
            command.arg("--software").env("ICED_BACKEND", "tiny-skia");
        }
        let child = command
            .arg("--desktop-worker")
            .arg("--measure-step6")
            .arg(&frames)
            .args(["--capture-hold-ms", "120000"])
            .arg("--profile")
            .arg(&profile)
            .arg(&path)
            .env("WENLAN_PROBE_MICROSOFT_PINYIN", "1")
            .env("WENLAN_STEP6_IME_TRACE", &trace)
            .spawn()?;
        let mut worker = Worker(child, HWND::default(), old);
        for _ in 0..350 {
            let mut found = (worker.0.id(), HWND::default());
            // SAFETY: EnumWindows borrows this live (spawned PID, HWND) pair synchronously.
            let _ = unsafe {
                EnumWindows(
                    Some(find),
                    LPARAM((&mut found as *mut (u32, HWND)) as isize),
                )
            };
            if !found.1.is_invalid() {
                worker.1 = found.1;
                break;
            }
            anyhow::ensure!(
                worker.0.try_wait()?.is_none(),
                "desktop worker exited before its window was created"
            );
            thread::sleep(Duration::from_millis(100));
        }
        let hwnd = worker.1;
        anyhow::ensure!(!hwnd.is_invalid(), "owned desktop window did not appear");
        println!("{ext}: found owned desktop HWND for PID {}", worker.0.id());
        let db = Local::worker(&profile)?;
        let metadata = db.inspect(&path)?.metadata;
        let deadline = Instant::now() + Duration::from_secs(18);
        while db.existing_binding(&metadata)?.is_none() {
            anyhow::ensure!(
                Instant::now() < deadline,
                "{ext} did not open as a bound writable tab"
            );
            thread::sleep(Duration::from_millis(100));
        }
        println!("{ext}: document bound to {}", profile.display());
        // The SQLite worker binds the file before the UI selects its tab or
        // lays out its writing surface. Wait for an actual rendered frame
        // of that editor in this process before clicking through to TSF.
        let screen = if ext == "md" {
            "02-markdown"
        } else {
            "03-text"
        };
        let marker = frames.join(format!("{screen}.json"));
        anyhow::ensure!(
            wait_log(&marker, Duration::from_secs(30), |s| {
                serde_json::from_str::<serde_json::Value>(s).is_ok_and(|m| {
                    m["pid"] == worker.0.id()
                        && m["screen"] == screen
                        && m["width"].as_u64().is_some_and(|v| v > 0)
                        && m["height"].as_u64().is_some_and(|v| v > 0)
                })
            }),
            "{ext}: owned editor did not report its rendered frame"
        );
        println!(
            "{ext}: verified rendered {screen} frame for PID {}",
            worker.0.id()
        );
        // Keep the first worker alive until Windows reports that the second
        // owns focus, so closing the first cannot foreground an unrelated app.
        activate_hit_checked(hwnd, true)?;
        drop(previous_window.take());
        println!("{ext}: verified foreground and focused HWND");
        let select_original = || -> anyhow::Result<()> {
            let step = |vk: VIRTUAL_KEY, expected: &str| -> anyhow::Result<()> {
                key(hwnd, vk.0)?;
                anyhow::ensure!(
                    wait_log(&trace, Duration::from_secs(3), |s| s
                        .lines()
                        .rev()
                        .find(|line| line.starts_with("key="))
                        .is_some_and(|l| l.ends_with(expected))),
                    "expected {ext} keyboard selection {expected}; trace {}",
                    trace.display()
                );
                Ok(())
            };
            step(VK_HOME, "anchor=0 head=0")?;
            step(VK_RIGHT, "anchor=1 head=1")?;
            // Keep the physical modifier down until the application has
            // actually processed both arrows, as when selecting by hand.
            send_strokes(hwnd, [(VK_LSHIFT.0, KEYBD_EVENT_FLAGS(0))])?;
            let selection = (|| -> anyhow::Result<()> {
                step(VK_RIGHT, "shift=true anchor=1 head=2")?;
                step(VK_RIGHT, "shift=true anchor=1 head=3")
            })();
            send_strokes(hwnd, [(VK_LSHIFT.0, KEYEVENTF_KEYUP)])?;
            selection?;
            Ok(())
        };
        use anyhow::Context;
        select_original().context("select original two characters in the owned document")?;
        println!("{ext}: sent Home, Right, Shift+Right twice");
        key(hwnd, b'N'.into())?;
        if !wait_log(&trace, Duration::from_secs(4), |s| {
            s.lines().any(|l| l.ends_with(" Start"))
        }) {
            chord(hwnd, &[VK_CONTROL.0, b'Z'.into()])?;
            key(hwnd, VK_SHIFT.0)?;
            thread::sleep(Duration::from_millis(300));
            select_original()?;
            key(hwnd, b'N'.into())?;
        }
        anyhow::ensure!(
            wait_log(&trace, Duration::from_secs(8), |s| s
                .lines()
                .any(|l| l.ends_with(" Start"))),
            "{ext}: Microsoft Pinyin did not open composition ({:?})",
            std::fs::read_to_string(&trace)
        );
        println!("{ext}: TSF Start recorded");
        for c in b"IHAO" {
            key(hwnd, (*c).into())?;
            thread::sleep(Duration::from_millis(220));
        }
        key(hwnd, VK_SPACE.0)?;
        anyhow::ensure!(
            wait_log(&trace, Duration::from_secs(8), |s| s
                .lines()
                .any(|l| l.ends_with(" Commit"))),
            "no TSF commit for {ext}"
        );
        chord(hwnd, &[VK_CONTROL.0, b'S'.into()])?;
        anyhow::ensure!(
            wait_log(&path, Duration::from_secs(12), |s| s == "甲你好乙"),
            "selected replacement read back from {ext}: {:?}",
            std::fs::read_to_string(&path)?
        );
        chord(hwnd, &[VK_CONTROL.0, b'Z'.into()])?;
        thread::sleep(Duration::from_millis(180));
        chord(hwnd, &[VK_CONTROL.0, b'S'.into()])?;
        anyhow::ensure!(
            wait_log(&path, Duration::from_secs(12), |s| s == original),
            "single undo did not restore {ext} bytes ({:?})",
            std::fs::read_to_string(&path)?
        );
        let log = std::fs::read_to_string(&trace)?;
        let commits = log.lines().filter(|l| l.ends_with(" Commit")).count();
        assert_eq!(commits, 1, "{log}");
        anyhow::ensure!(
            log.lines().any(|l| l.ends_with(" Preedit")),
            "{ext}: missing TSF preedit"
        );
        let backup = temp.path().join(format!("original.{ext}"));
        db.export_backup_version(metadata.id, metadata.sha256, &backup)?;
        anyhow::ensure!(
            std::fs::read(&backup)? == original.as_bytes(),
            "{ext}: original backup bytes differ"
        );
        println!(
            "{ext}: physical Microsoft Pinyin Start/Preedit/Commit, {commits} commit; Ctrl+S read 甲你好乙; one Ctrl+Z and Ctrl+S read 甲旧字乙; backup retained"
        );
        previous_window = Some(worker);
    }
    Ok(())
}
