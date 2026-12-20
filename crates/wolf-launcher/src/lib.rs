//! GPUI Kit launcher: game library, install, browse sources, start games.

mod app;
mod library_page;
mod play;

pub use app::{Launcher, Page};
pub use play::{host_path, play};
