//! Reads and decrypts Wolf RPG Editor `.wolf` archives (DxLib DXArchive v8 and
//! Wolf v3.x crypto) and extracts installed games to plain files.

mod cipher;
mod dxa;
mod error;
mod extract;
mod inner;
mod huffman;
mod lz;
mod key;
mod rng;
mod wolf;

pub use dxa::{Archive, Entry, KeySpec};
pub use error::ArchiveError;
pub use extract::{ExtractReport, extract_game};
pub use wolf::known_key_name;
