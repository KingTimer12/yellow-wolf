//! Wolf RPG project data (Game.dat, databases, CommonEvent.dat, TileSetData.dat,
//! maps `.mps`) as owned domain types with decoded text.
//!
//! Decryption, decompression and the binary formats come from the `fenriir` crate;
//! this crate converts its borrowed views into plain types. No file I/O: callers pass bytes.

mod error;
mod game_info;
pub mod text;

pub use error::DataError;
pub use game_info::GameInfo;
