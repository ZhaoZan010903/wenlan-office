//! Persist a local diagnostic before handing the panic to the previous hook.
use std::{
    backtrace::Backtrace,
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn install() {
    let previous = std::panic::take_hook();
    let directory = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("WenLan");
    std::panic::set_hook(Box::new(move |info| {
        let _ = append(&directory, info, Backtrace::force_capture());
        previous(info);
    }));
}
fn append(dir: &Path, info: impl std::fmt::Display, stack: Backtrace) -> io::Result<()> {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let thread = std::thread::current();
    std::fs::create_dir_all(dir)?;
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("crash.log"))?;
    let record = format!(
        "\nUTC Unix {}.{:03}  PID {}  thread {}\n{info}\n{stack}\n",
        at.as_secs(),
        at.subsec_millis(),
        std::process::id(),
        thread.name().unwrap_or("unnamed")
    );
    out.write_all(record.as_bytes())?;
    out.sync_data()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crash_records_keep_timestamp_and_forced_stack() -> io::Result<()> {
        const CHILD: &str = "WENLAN_TEST_CRASH_HOOK_CHILD";
        if let Some(message) = std::env::var_os(CHILD) {
            install();
            panic!("{}", message.to_string_lossy());
        }
        let dir = tempfile::tempdir()?;
        for message in ["first diagnostic", "second diagnostic"] {
            let result = std::process::Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "crash::tests::crash_records_keep_timestamp_and_forced_stack",
                ])
                .env("LOCALAPPDATA", dir.path())
                .env("RUST_BACKTRACE", "0")
                .env(CHILD, message)
                .output()?;
            assert!(!result.status.success());
        }
        let entries = std::fs::read_to_string(dir.path().join("WenLan").join("crash.log"))?;
        assert_eq!(entries.matches("UTC Unix ").count(), 2);
        assert!(entries.contains("first diagnostic") && entries.contains("second diagnostic"));
        assert!(entries.contains("0:"));
        Ok(())
    }
}
