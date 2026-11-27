#![cfg_attr(windows, windows_subsystem = "windows")]

mod probe;
mod supervisor;
mod viewport;

fn main() -> anyhow::Result<()> {
    supervisor::run()
}
