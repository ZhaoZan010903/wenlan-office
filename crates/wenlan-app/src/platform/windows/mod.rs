use super::{ImeEvent, PixelRect, Snapshot, replacement};
mod caption;
mod clipboard;
pub use clipboard::{clipboard_markdown, copy_markdown_html};
mod placement;
pub use caption::{attach_caption, caption_state, set_caption_dark, set_caption_fullscreen};
pub use placement::{normal_placement, restore_placement};
mod dialogs;
mod host;
pub(crate) use dialogs::choose_path;
pub use dialogs::print_file;
pub use dialogs::{computer_drives, known_folder};
mod profile;
pub use profile::use_test_pinyin;
mod store;
// One TSF view per attached document context.
const VIEW_COOKIE: u32 = 0;
pub use host::{attach, cancel, detach, drain, focus, layout_changed, profile_description, sync};

#[allow(
    unsafe_code,
    reason = "Read the user's Windows accessibility preference for client-area animations"
)]
pub fn client_animations() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut enabled = windows::core::BOOL(1);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes a single BOOL to the supplied live stack variable.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
        && enabled.as_bool()
}
