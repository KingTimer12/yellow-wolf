//! Error type.

/// Errors produced while reading or extracting archives.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a DXArchive file")]
    NotDxa,
    #[error("unsupported DXArchive version {0}")]
    UnsupportedVersion(u16),
    #[error("unsupported Wolf crypt version {crypt_version:#x}")]
    UnsupportedCrypt { crypt_version: u16 },
    #[error("wrong or unknown archive key")]
    WrongKey,
    #[error("corrupt archive data ({0})")]
    Corrupt(String),
    #[error("unsafe path in archive: {0}")]
    UnsafePath(String),
    #[error("could not recover the Wolf Pro archive key: {0}")]
    ProKey(String),
    #[error("not a Wolf RPG game folder (no Data/ or Data.wolf): {0}")]
    NotAGame(std::path::PathBuf),
}
