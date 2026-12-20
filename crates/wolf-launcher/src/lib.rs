//! GPUI Kit launcher: game library, install, browse sources, start games.

mod app;
mod assets;
mod explore_page;
mod install;
mod library_page;
mod play;

pub use app::{Launcher, Page};
pub use assets::LauncherAssets;
pub use install::{Target, run_install};
pub use play::{host_path, play};
