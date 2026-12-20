use thiserror::Error;
use wolf_archive::ArchiveError;

/// Errors from installing, listing or removing games.
#[derive(Debug, Error)]
pub enum LibraryError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not extract the game: {0} (if the archive key was not detected, retry with --key)")]
    Archive(#[from] ArchiveError),
    #[error("unsupported archive {0}: use a folder, .zip or .7z")]
    UnsupportedArchive(String),
    #[error("archive entry escapes the destination: {0}")]
    UnsafePath(String),
    #[error("no Wolf game found: no Data folder or Data.wolf found")]
    NoGame,
    #[error("no installed game with id {0}")]
    NotFound(String),
    #[error("library registry is unreadable: {0}")]
    Registry(#[from] serde_json::Error),
    #[error("download failed: {0}")]
    Http(String),
}

impl LibraryError {
    /// True when retrying with a user-supplied archive key may help.
    pub fn needs_key(&self) -> bool {
        matches!(
            self,
            Self::Archive(ArchiveError::WrongKey | ArchiveError::ProKey(_) | ArchiveError::UnsupportedCrypt { .. })
        )
    }
}
