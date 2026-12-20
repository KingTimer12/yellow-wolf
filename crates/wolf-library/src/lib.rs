//! Installs Wolf RPG Editor games into a local library and keeps a registry of them.

mod download;
mod error;
mod library;
mod unpack;

pub use download::Fetch;
pub use error::LibraryError;
pub use library::{Installed, Library, Origin, default_root};
