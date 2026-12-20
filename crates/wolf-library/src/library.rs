//! The game library: installed games on disk plus a JSON registry.

use crate::LibraryError;
use crate::unpack::{find_game_root, unpack};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use wolf_archive::{ArchiveError, KeySpec, extract_game};

const REGISTRY: &str = "library.json";
/// Folder of cover images inside the library root; never a game id.
pub(crate) const COVERS: &str = "covers";
/// Folder of downloaded caches (catalog covers) inside the library root; never a game id.
pub(crate) const CACHE: &str = "cache";

/// An installed game, as stored in the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub title: String,
    pub source: String,
    pub version: Option<String>,
    /// Cover image path relative to the library root (`covers/<id>.<ext>`).
    #[serde(default)]
    pub cover: Option<String>,
    /// Install time, unix seconds.
    pub installed_at: u64,
}

/// Where a game being installed comes from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    /// Free text such as `local:<path>`, `url:<url>` or `itch:<game id>`.
    pub source: String,
    pub version: Option<String>,
    /// Preferred id and fallback title; the archive or folder name is used when absent.
    pub id_hint: Option<String>,
    /// Cover image URL.
    pub cover: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Registry {
    games: Vec<Installed>,
}

/// The library folder: one sub-folder per game and `library.json`.
#[derive(Debug)]
pub struct Library {
    root: PathBuf,
    registry: Registry,
    /// Allows `http://` cover URLs (tests only; covers are `https` only otherwise).
    pub(crate) insecure_covers: bool,
}

/// `<data dir>/yellow-wolf/games`.
pub fn default_root() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("yellow-wolf").join("games"))
}

/// Lowercase ASCII letters, digits and single dashes; `game` when nothing is left.
pub(crate) fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "game".into() } else { out }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Library {
    /// Opens (and creates) the library at `root`. A missing registry means an empty library.
    pub fn open(root: &Path) -> Result<Self, LibraryError> {
        fs::create_dir_all(root)?;
        let path = root.join(REGISTRY);
        let registry = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Registry::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { root: root.to_path_buf(), registry, insecure_covers: false })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn games(&self) -> &[Installed] {
        &self.registry.games
    }

    pub fn game_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    /// Installs the game in a folder, `.zip` or `.7z` at `path`.
    pub fn install_path(
        &mut self,
        path: &Path,
        origin: Origin,
        key: &KeySpec,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Installed, LibraryError> {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let name = origin.id_hint.clone().filter(|h| !h.trim().is_empty()).unwrap_or(stem);
        let id = self.free_id(&slug(&name));
        let dest = self.game_dir(&id);
        let temp = tempfile::tempdir_in(&self.root)?;
        let source_dir = if path.is_dir() {
            path.to_path_buf()
        } else {
            progress(&format!("unpacking {}", path.display()));
            unpack(path, temp.path())?;
            temp.path().to_path_buf()
        };
        let game_root = find_game_root(&source_dir).ok_or(LibraryError::NoGame)?;
        extract_game(&game_root, &dest, key, progress).map_err(|e| match e {
            ArchiveError::NotAGame(_) => LibraryError::NoGame,
            e => e.into(),
        })?;
        drop(temp);
        let result = self.finish_install(&id, &dest, name, origin, progress);
        if result.is_err() {
            let _ = fs::remove_dir_all(&dest);
        }
        result
    }

    fn finish_install(
        &mut self,
        id: &str,
        dest: &Path,
        name: String,
        origin: Origin,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Installed, LibraryError> {
        let dat = dest.join("Data/BasicData/Game.dat");
        let bytes = fs::read(&dat).map_err(|_| LibraryError::NoGame)?;
        let title = match wolf_data::GameInfo::from_bytes(&bytes) {
            Ok(info) if !info.title.trim().is_empty() => info.title,
            Ok(_) => name,
            Err(e) => {
                tracing::warn!("{}: {e}; using {name:?} as the title", dat.display());
                name
            }
        };
        let cover = origin.cover.as_deref().and_then(|url| self.fetch_cover(id, url, progress));
        let game = Installed {
            id: id.to_string(),
            title,
            source: origin.source,
            version: origin.version,
            cover,
            installed_at: now(),
        };
        self.registry.games.push(game.clone());
        if let Err(e) = self.save() {
            self.registry.games.pop();
            return Err(e);
        }
        Ok(game)
    }

    /// Deletes the game's folder and its registry entry.
    pub fn remove(&mut self, id: &str) -> Result<(), LibraryError> {
        let pos = self.registry.games.iter().position(|g| g.id == id).ok_or_else(|| LibraryError::NotFound(id.into()))?;
        let game = self.registry.games.remove(pos);
        self.save()?;
        let dir = self.game_dir(id);
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        if let Some(cover) = game.cover {
            let _ = fs::remove_file(self.root.join(cover));
        }
        Ok(())
    }

    /// Absolute path of the game's stored cover image, if it has one.
    pub fn cover_path(&self, id: &str) -> Option<PathBuf> {
        let game = self.registry.games.iter().find(|g| g.id == id)?;
        game.cover.as_ref().map(|c| self.root.join(c))
    }

    fn free_id(&self, base: &str) -> String {
        let taken =
            |id: &str| id == COVERS || id == CACHE || self.registry.games.iter().any(|g| g.id == id) || self.root.join(id).exists();
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).unwrap_or_else(|| base.to_string())
    }

    fn save(&self) -> Result<(), LibraryError> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
        tmp.write_all(&serde_json::to_vec_pretty(&self.registry)?)?;
        tmp.persist(self.root.join(REGISTRY)).map_err(|e| LibraryError::Io(e.error))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::path::Path;
    use wolf_archive::KeySpec;

    fn fake_game(dir: &Path) {
        fs::create_dir_all(dir.join("Data/BasicData")).unwrap();
        fs::create_dir_all(dir.join("Data/MapData")).unwrap();
        fs::write(dir.join("Data/BasicData/Game.dat"), b"not a real game dat").unwrap();
        fs::write(dir.join("Data/MapData/a.mps"), b"map").unwrap();
        fs::write(dir.join("Game.ini"), b"[DEFAULT]").unwrap();
    }

    fn origin(hint: &str) -> Origin {
        Origin { source: "local:test".into(), version: None, id_hint: Some(hint.into()), cover: None }
    }

    fn install(lib: &mut Library, path: &Path, o: Origin) -> Result<Installed, LibraryError> {
        lib.install_path(path, o, &KeySpec::Auto, &mut |_| {})
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zw = zip::ZipWriter::new(fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(bytes).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn installs_from_folder() {
        let src = tempfile::tempdir().unwrap();
        let game = src.path().join("My Game");
        fake_game(&game);
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        let g = install(&mut lib, &game, origin("My Game")).unwrap();
        assert_eq!(g.id, "my-game");
        assert_eq!(g.title, "My Game");
        assert_eq!(g.cover, None);
        assert!(root.path().join("my-game/Data/BasicData/Game.dat").is_file());
        assert_eq!(lib.games().len(), 1);
        assert_eq!(lib.game_dir("my-game"), root.path().join("my-game"));
    }

    #[test]
    fn installs_from_zip_with_nested_root() {
        let src = tempfile::tempdir().unwrap();
        let z = src.path().join("pack.zip");
        write_zip(&z, &[
            ("pack/readme.txt", b"hi"),
            ("pack/Game v1/Data/BasicData/Game.dat", b"dat"),
            ("pack/Game v1/Game.ini", b"ini"),
        ]);
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        let g = install(&mut lib, &z, Origin { id_hint: None, ..origin("") }).unwrap();
        assert_eq!(g.id, "pack");
        assert!(root.path().join("pack/Data/BasicData/Game.dat").is_file());
        assert!(root.path().join("pack/Game.ini").is_file());
    }

    #[test]
    fn finds_nested_game_root() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("a/b/Data/BasicData")).unwrap();
        fs::create_dir_all(d.path().join("a/b/c/Data/BasicData")).unwrap();
        fs::create_dir_all(d.path().join("z/Data")).unwrap(); // Data without BasicData or .wolf: not a game
        fs::create_dir_all(d.path().join("y")).unwrap();
        fs::write(d.path().join("y/Data.wolf"), b"x").unwrap();
        assert_eq!(crate::unpack::find_game_root(d.path()), Some(d.path().join("y")));
        fs::remove_dir_all(d.path().join("y")).unwrap();
        assert_eq!(crate::unpack::find_game_root(d.path()), Some(d.path().join("a/b")));
        fs::remove_dir_all(d.path().join("a")).unwrap();
        assert_eq!(crate::unpack::find_game_root(d.path()), None);
    }

    #[test]
    fn zip_slip_is_rejected() {
        let src = tempfile::tempdir().unwrap();
        let z = src.path().join("evil.zip");
        write_zip(&z, &[("../evil.txt", b"x"), ("g/Data/BasicData/Game.dat", b"dat")]);
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path().join("lib").as_path()).unwrap();
        let err = install(&mut lib, &z, origin("evil")).unwrap_err();
        assert!(matches!(err, LibraryError::UnsafePath(_)), "{err:?}");
        assert!(!root.path().join("evil.txt").exists());
        assert!(lib.games().is_empty());
    }

    #[test]
    fn sevenz_slip_is_rejected() {
        let src = tempfile::tempdir().unwrap();
        let z = src.path().join("evil.7z");
        let mut w = sevenz_rust2::ArchiveWriter::create(&z).unwrap();
        w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("../evil.txt"), Some(&b"x"[..])).unwrap();
        w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("g/Data/BasicData/Game.dat"), Some(&b"dat"[..])).unwrap();
        w.finish().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path().join("lib").as_path()).unwrap();
        let err = install(&mut lib, &z, origin("evil")).unwrap_err();
        assert!(matches!(err, LibraryError::UnsafePath(_)), "{err:?}");
        assert!(!root.path().join("evil.txt").exists());
    }

    #[test]
    fn installs_from_sevenz() {
        let src = tempfile::tempdir().unwrap();
        let z = src.path().join("Seven.7z");
        let mut w = sevenz_rust2::ArchiveWriter::create(&z).unwrap();
        w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("Seven/Data/BasicData/Game.dat"), Some(&b"dat"[..])).unwrap();
        w.finish().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        let g = install(&mut lib, &z, Origin { id_hint: None, ..origin("") }).unwrap();
        assert_eq!(g.id, "seven");
        assert!(root.path().join("seven/Data/BasicData/Game.dat").is_file());
    }

    #[test]
    fn rar_is_unsupported() {
        let src = tempfile::tempdir().unwrap();
        let r = src.path().join("x.rar");
        fs::write(&r, b"Rar!\x1a\x07\x00junk").unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        let err = install(&mut lib, &r, origin("x")).unwrap_err();
        assert!(matches!(err, LibraryError::UnsupportedArchive(_)), "{err:?}");
    }

    #[test]
    fn failed_install_leaves_library_unchanged() {
        let src = tempfile::tempdir().unwrap();
        let z = src.path().join("nogame.zip");
        write_zip(&z, &[("readme.txt", b"hi")]);
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        let err = install(&mut lib, &z, origin("nogame")).unwrap_err();
        assert!(matches!(err, LibraryError::NoGame), "{err:?}");
        assert!(lib.games().is_empty());
        let left: Vec<_> = fs::read_dir(root.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert!(left.iter().all(|n| n == "library.json"), "{left:?}");
    }

    #[test]
    fn registry_survives_reopen() {
        let src = tempfile::tempdir().unwrap();
        fake_game(src.path());
        let root = tempfile::tempdir().unwrap();
        {
            let mut lib = Library::open(root.path()).unwrap();
            install(&mut lib, src.path(), origin("Kept")).unwrap();
        }
        let lib = Library::open(root.path()).unwrap();
        assert_eq!(lib.games().len(), 1);
        assert_eq!(lib.games()[0].id, "kept");
        assert_eq!(lib.games()[0].source, "local:test");
    }

    #[test]
    fn duplicate_ids_get_suffix() {
        let src = tempfile::tempdir().unwrap();
        fake_game(src.path());
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        assert_eq!(install(&mut lib, src.path(), origin("My Game")).unwrap().id, "my-game");
        assert_eq!(install(&mut lib, src.path(), origin("My Game")).unwrap().id, "my-game-2");
        assert_eq!(install(&mut lib, src.path(), origin("My Game")).unwrap().id, "my-game-3");
    }

    #[test]
    fn covers_id_is_reserved() {
        let src = tempfile::tempdir().unwrap();
        fake_game(src.path());
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        assert_eq!(install(&mut lib, src.path(), origin("Covers")).unwrap().id, "covers-2");
    }

    #[test]
    fn cache_id_is_reserved() {
        let src = tempfile::tempdir().unwrap();
        fake_game(src.path());
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        assert_eq!(install(&mut lib, src.path(), origin("Cache")).unwrap().id, "cache-2");
    }

    #[test]
    fn needs_key_flags_key_errors() {
        assert!(LibraryError::Archive(ArchiveError::WrongKey).needs_key());
        assert!(LibraryError::Archive(ArchiveError::ProKey("x".into())).needs_key());
        assert!(!LibraryError::Archive(ArchiveError::NotDxa).needs_key());
        assert!(!LibraryError::NoGame.needs_key());
    }

    #[test]
    fn slug_handles_odd_names() {
        assert_eq!(crate::library::slug("  Hello,  World! v1.2 "), "hello-world-v1-2");
        assert_eq!(crate::library::slug("ゲーム"), "game");
    }

    #[test]
    fn remove_deletes_dir_and_entry() {
        let src = tempfile::tempdir().unwrap();
        fake_game(src.path());
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        install(&mut lib, src.path(), origin("My Game")).unwrap();
        lib.remove("my-game").unwrap();
        assert!(!root.path().join("my-game").exists());
        assert!(lib.games().is_empty());
        assert!(matches!(lib.remove("my-game"), Err(LibraryError::NotFound(_))));
        assert!(Library::open(root.path()).unwrap().games().is_empty());
    }

    #[test]
    fn installs_reference_game() {
        let Ok(game) = std::env::var("WOLF_TEST_EXTRACTED") else { return };
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        let g = install(&mut lib, Path::new(&game), origin("ref")).unwrap();
        assert_ne!(g.title, "ref");
        assert!(!g.title.is_empty());
    }
}
