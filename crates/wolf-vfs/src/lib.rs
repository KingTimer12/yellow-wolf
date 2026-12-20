//! Access to the files of an installed (already extracted) game: resolves Wolf-style
//! paths (`Data\MapChip\x.png`) case-insensitively over the game directory.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

/// Errors from [`GameFs`].
#[derive(Debug, thiserror::Error)]
pub enum VfsError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not an installed game (no Data folder): {0}")]
    NotAGame(PathBuf),
    #[error("file not found: {0}")]
    NotFound(String),
}

/// Lowercased name → real name, per directory.
type Listing = HashMap<String, OsString>;

/// Read access to an installed game's files with Wolf path semantics.
pub struct GameFs {
    root: PathBuf,
    cache: Mutex<HashMap<PathBuf, Listing>>,
}

impl GameFs {
    /// Opens the game installed at `root` (must contain a `Data` folder).
    pub fn open(root: &Path) -> Result<GameFs, VfsError> {
        let fs = GameFs { root: root.to_path_buf(), cache: Mutex::new(HashMap::new()) };
        if fs.resolve("Data").is_none_or(|p| !p.is_dir()) {
            return Err(VfsError::NotAGame(root.to_path_buf()));
        }
        Ok(fs)
    }

    /// The game's root folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Forgets cached directory listings (call after the game writes files).
    pub fn invalidate(&self) {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Maps a Wolf path (`\` or `/`, any case) to an existing file or folder
    /// under the root. Absolute paths and `..` are rejected.
    pub fn resolve(&self, wolf_path: &str) -> Option<PathBuf> {
        let normalized = wolf_path.replace('\\', "/");
        let rel = Path::new(&normalized);
        let mut current = self.root.clone();
        for c in rel.components() {
            match c {
                Component::Normal(name) => {
                    let wanted = name.to_str()?.to_lowercase();
                    let real = self.lookup(&current, &wanted)?;
                    current.push(real);
                }
                Component::CurDir => {}
                _ => return None,
            }
        }
        (current != self.root).then_some(current)
    }

    fn lookup(&self, dir: &Path, wanted_lower: &str) -> Option<OsString> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if !cache.contains_key(dir) {
            let listing: Listing = std::fs::read_dir(dir)
                .ok()?
                .filter_map(Result::ok)
                .filter_map(|e| {
                    let name = e.file_name();
                    name.to_str().map(|s| (s.to_lowercase(), name.clone()))
                })
                .collect();
            cache.insert(dir.to_path_buf(), listing);
        }
        cache.get(dir)?.get(wanted_lower).cloned()
    }

    /// Reads a whole file by Wolf path.
    pub fn read(&self, wolf_path: &str) -> Result<Vec<u8>, VfsError> {
        let path = self.resolve(wolf_path).ok_or_else(|| VfsError::NotFound(wolf_path.to_owned()))?;
        Ok(std::fs::read(path)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn game() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("Data/MapChip")).unwrap();
        fs::write(d.path().join("Data/MapChip/Tile.png"), b"png").unwrap();
        d
    }

    #[test]
    fn resolves_case_insensitive_backslash() {
        let d = game();
        let fs = GameFs::open(d.path()).unwrap();
        assert_eq!(fs.resolve(r"Data\mapchip\TILE.PNG"), Some(d.path().join("Data").join("MapChip").join("Tile.png")));
        assert_eq!(fs.read("data/MapChip/tile.png").unwrap(), b"png");
    }

    #[test]
    fn rejects_escape() {
        let d = game();
        let fs = GameFs::open(d.path()).unwrap();
        assert!(fs.resolve(r"Data\..\..\secret").is_none());
        assert!(fs.resolve(r"C:\Windows\win.ini").is_none());
        assert!(fs.resolve("/etc/passwd").is_none());
    }

    #[test]
    fn not_a_game() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(GameFs::open(d.path()), Err(VfsError::NotAGame(_))));
    }

    #[test]
    fn read_missing_is_not_found() {
        let d = game();
        let fs = GameFs::open(d.path()).unwrap();
        assert!(matches!(fs.read("Data/nope.png"), Err(VfsError::NotFound(_))));
    }

    #[test]
    fn sees_files_created_after_first_lookup_of_other_dir() {
        let d = game();
        let gfs = GameFs::open(d.path()).unwrap();
        assert!(gfs.resolve("Data/Save/a.sav").is_none());
        fs::create_dir_all(d.path().join("Data/Save")).unwrap();
        fs::write(d.path().join("Data/Save/a.sav"), b"s").unwrap();
        gfs.invalidate();
        assert!(gfs.resolve("Data/Save/A.SAV").is_some());
    }

    #[test]
    fn game_fs_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<GameFs>();
    }
}
