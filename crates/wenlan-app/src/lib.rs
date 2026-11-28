//! Native graphics and input probe. Model colors are resolved only at the window boundary.
pub mod editor;
pub mod local;
pub mod office;
pub mod pdf_view;
pub mod platform;
pub mod render;
pub mod ui;
pub mod writing;

use iced::futures::channel::mpsc;
use std::sync::Mutex;

static WAKE: Mutex<Option<mpsc::UnboundedSender<()>>> = Mutex::new(None);

/// Wake iced after a TSF edit on the UI apartment or a graphics error on the driver thread.
pub fn wake_ui() {
    if let Some(sender) = WAKE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = sender.unbounded_send(());
    }
}

pub fn wake_events() -> mpsc::UnboundedReceiver<()> {
    let (tx, rx) = mpsc::unbounded();
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    rx
}

pub fn theme() -> wenlan_model::drawing::Theme {
    wenlan_model::drawing::Theme::corporate_clean_light()
}
