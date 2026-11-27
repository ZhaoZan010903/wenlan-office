use super::{ImeEvent, PixelRect, Snapshot, replacement};
mod caption;
pub use caption::{attach_caption, caption_state};
mod dialogs;
mod host;
pub(crate) use dialogs::choose_path;
pub use dialogs::known_folder;
pub use dialogs::print_file;
mod profile;
pub use profile::use_test_pinyin;
mod store;
// One TSF view per attached document context.
const VIEW_COOKIE: u32 = 0;
pub use host::{attach, cancel, detach, drain, focus, layout_changed, profile_description, sync};
