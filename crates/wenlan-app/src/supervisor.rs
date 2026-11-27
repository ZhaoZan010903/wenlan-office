//! iced chooses its compositor when it creates the event loop. Keep the most recent
//! input session in the launcher so even a terminated graphics process can be replaced.
#[cfg(test)]
mod tests;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Command, Stdio},
};
use wenlan_app::editor::Session;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Resume {
    pub editor: Session,
    pub zoom: f32,
    pub scroll: [f32; 2],
    pub frozen: bool,
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Restart {
    Software,
    Gpu,
    DeviceLost,
}

#[derive(Serialize, Deserialize)]
pub enum Notice {
    State(Resume),
    Restart(Restart),
    DeviceDestroyed,
    SoftwareRestored,
}

pub fn recovery_fixture() -> Resume {
    let mut editor = wenlan_app::editor::Editor::new("甲乙");
    editor.select_acp(2..2);
    editor.insert("丙");
    editor.select_acp(0..1);
    editor.ime_open();
    editor.ime_preedit("ni", Some((2, 2)));
    Resume {
        editor: editor.snapshot(),
        zoom: 1.25,
        scroll: [0., 0.],
        frozen: true,
    }
}

pub fn notify(notice: Notice) -> Result<()> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &notice)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

/// A dying driver may interrupt stdout between two bytes of a UTF-8 character.
/// Only publish complete records, leaving the previous checkpoint intact.
fn read_notices(mut reader: impl BufRead, mut receive: impl FnMut(Notice)) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return Ok(()),
            Ok(_) => {
                if line.ends_with(b"\n")
                    && let Ok(notice) = serde_json::from_slice(&line)
                {
                    receive(notice);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

pub fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let mut software = has("--software");
    let diagnostic = has("--verify-recovery");
    let native = has("--iced-ime") || !cfg!(windows);
    if has("--probe-worker") {
        let resume: Option<Resume> = serde_json::from_reader(std::io::stdin().lock())?;
        return crate::probe::run(software, native, resume, diagnostic);
    }
    let exe = std::env::current_exe()?;
    let mut session = diagnostic.then(recovery_fixture);
    let mut lost_once = false;
    let mut losses = 0;
    loop {
        let mut command = Command::new(&exe);
        command.arg("--probe-worker");
        if diagnostic {
            command.arg("--verify-recovery");
        }
        if software {
            command.arg("--software").env("ICED_BACKEND", "tiny-skia");
        } else {
            command.env("ICED_BACKEND", "wgpu,tiny-skia");
        }
        if native {
            command.arg("--iced-ime");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("could not start the native probe window")?;
        {
            let input = child.stdin.take().context("missing worker input")?;
            serde_json::to_writer(input, &session)?;
        }
        let mut restart = None;
        let mut destroyed = false;
        let mut restored = false;
        let output = child.stdout.take().context("missing worker output")?;
        read_notices(BufReader::new(output), |event| match event {
            Notice::State(state) => {
                // A closing HWND may send a late focus-loss notification.
                if restart.is_none() {
                    session = Some(state);
                }
            }
            Notice::Restart(reason) => restart = Some(reason),
            Notice::DeviceDestroyed => destroyed = true,
            Notice::SoftwareRestored => restored = true,
        })?;
        let status = child.wait()?;
        if diagnostic {
            anyhow::ensure!(
                session == Some(recovery_fixture()),
                "changed preedit, selection, history or viewport during recovery"
            );
            if software {
                anyhow::ensure!(
                    restored && losses == 2 && status.success(),
                    "software recovery did not complete after two real losses"
                );
                return Ok(());
            }
            anyhow::ensure!(
                destroyed,
                "the diagnostic did not destroy the live compositor device"
            );
            losses += 1;
        }
        match (restart, status.success()) {
            (None, true) => return Ok(()),
            (Some(Restart::Software), _) => software = true,
            (Some(Restart::Gpu), _) => {
                software = false;
                lost_once = false;
            }
            (_, _) if software => anyhow::bail!("software probe terminated with {status}"),
            (_, _) => {
                software = lost_once;
                lost_once = true;
            }
        }
    }
}
