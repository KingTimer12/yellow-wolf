//! Reads Wolf RPG Editor `.wolf` archives and extracts installed games to plain files.
//!
//! Archive formats and every Wolf/Pro cipher come from the `fenriir` crate; this crate adds
//! safe extraction (path checks, atomic `.partial` folder) and a small owned API.

mod dxa;
mod error;
mod extract;
mod inner;
#[cfg(test)]
mod test_builder;

pub use dxa::{Archive, Entry, KeySpec, known_key_name};
pub use error::ArchiveError;
pub use extract::{ExtractReport, extract_game};
