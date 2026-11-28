#![cfg_attr(windows, windows_subsystem = "windows")]

mod crash;
mod probe;
mod shell;
mod supervisor;
mod viewport;

fn main() -> anyhow::Result<()> {
    crash::install();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    if [
        "--probe",
        "--probe-worker",
        "--verify-recovery",
        "--iced-ime",
    ]
    .iter()
    .any(|flag| has(flag))
    {
        return supervisor::run();
    }
    if has("--software") && !has("--desktop-worker") {
        let status = std::process::Command::new(std::env::current_exe()?)
            .args(&args)
            .arg("--desktop-worker")
            .env("ICED_BACKEND", "tiny-skia")
            .status()?;
        anyhow::ensure!(status.success(), "软件渲染窗口退出：{status}");
        return Ok(());
    }
    shell::run()
}
