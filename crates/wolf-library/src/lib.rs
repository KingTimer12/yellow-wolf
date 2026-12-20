//! Installs Wolf RPG Editor games into a local library and keeps a registry of them.

mod error;
mod library;
mod unpack;

pub use error::LibraryError;
pub use library::{Installed, Library, Origin, default_root};
