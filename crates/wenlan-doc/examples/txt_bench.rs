//! cargo run --locked --offline --release -p wenlan-doc --example txt_bench -- 100
//! Use a separate process for each sample size so peak RSS belongs to that run.
use std::{
    collections::BTreeMap,
    error::Error,
    hint::black_box,
    io::{BufWriter, Write},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use wenlan_doc::text::{Error as TextError, TextDocument};

fn main() -> Result<(), Box<dyn Error>> {
    let mib: usize = std::env::args().nth(1).as_deref().unwrap_or("10").parse()?;
    if !matches!(mib, 10 | 100) {
        return Err("expected 10 or 100 MiB".into());
    }
    let size = mib * 1024 * 1024;
    let mut source = tempfile::tempfile()?;
    let line = "第123456行 文澜 TXT / mixed English emoji 😀 / 指定行跳转与搜索。\r\n";
    let block = line.repeat(512);
    let mut left = size;
    {
        let mut writer = BufWriter::new(&mut source);
        while left >= block.len() {
            writer.write_all(block.as_bytes())?;
            left -= block.len();
        }
        while left >= line.len() {
            writer.write_all(line.as_bytes())?;
            left -= line.len();
        }
        writer.write_all(&vec![b'x'; left])?;
        writer.flush()?;
    }
    let runs = if mib == 10 { 15 } else { 7 };
    let mut samples = BTreeMap::<&str, Vec<Duration>>::new();
    let mut pieces = 0;
    for run in 0..runs {
        let start = Instant::now();
        let mut doc = TextDocument::open(&mut source, None)?;
        let open = start.elapsed();
        samples.entry("open").or_default().push(open);
        let first = doc.viewport(0, 55)?;
        assert!(first.contains("指定行"));
        samples
            .entry("open+first_55_lines")
            .or_default()
            .push(start.elapsed());
        pieces = doc.piece_count();
        assert!(pieces <= size / 16000 + 1);
        let line_index = (doc.line_count() / 3 + 7919 * run) % doc.line_count();
        let now = Instant::now();
        let range = doc.line_range(line_index)?;
        black_box(doc.slice_utf16(range)?);
        samples
            .entry("jump_line+read")
            .or_default()
            .push(now.elapsed());
        let now = Instant::now();
        let r = doc.line_range(doc.line_count() / 2)?;
        doc.edit(r.start..r.start, "中部编辑")?;
        samples
            .entry("middle_insert")
            .or_default()
            .push(now.elapsed());
        if mib == 100 {
            let now = Instant::now();
            let token = AtomicBool::new(false);
            let mut read_through = 0;
            let result = doc.search("指定行", &token, |range| {
                read_through = range.end;
                if read_through >= doc.len_utf16() / 3 {
                    token.store(true, Ordering::Release);
                }
                Ok(true)
            });
            assert!(matches!(result, Err(TextError::Cancelled)));
            assert!(read_through >= doc.len_utf16() / 3);
            samples
                .entry("literal_scan_cancel_at_one_third")
                .or_default()
                .push(now.elapsed());
            let mut dest = tempfile::tempfile()?;
            let now = Instant::now();
            let mut writer = BufWriter::new(&mut dest);
            doc.write_to(&mut writer, &AtomicBool::new(false))?;
            writer.flush()?;
            drop(writer);
            assert_eq!(
                dest.metadata()?.len(),
                size as u64 + "中部编辑".len() as u64
            );
            samples
                .entry("stream_save")
                .or_default()
                .push(now.elapsed());
        }
    }
    println!(
        "size={mib} MiB, samples={runs}, snapshot_piece_count={pieces}, immutable file-backed snapshot"
    );
    for (name, mut values) in samples {
        values.sort_unstable();
        let q = |p: usize| values[(p * values.len()).div_ceil(100) - 1].as_secs_f64() * 1000.;
        println!(
            "{name}: P50={:.3} ms P95={:.3} ms max={:.3} ms",
            q(50),
            q(95),
            q(100)
        );
    }
    #[cfg(windows)]
    {
        // Query this benchmark process's high-water mark after the final sample.
        let cmd = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
            .output()?;
        if !out.status.success() {
            return Err("could not query benchmark peak working set".into());
        }
        println!(
            "peak_working_set_bytes={}",
            String::from_utf8(out.stdout)?.trim().parse::<u64>()?
        );
    }
    #[cfg(target_os = "linux")]
    if let Some(hwm) = std::fs::read_to_string("/proc/self/status")?
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
    {
        println!("{hwm}")
    }
    Ok(())
}
