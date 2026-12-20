//! Glue between source plugins and the game library, shared by `wolf-tool` and the launcher.

use std::path::{Path, PathBuf};
use thiserror::Error;
use wolf_archive::KeySpec;
use wolf_library::{Fetch, Installed, Library, LibraryError, Origin};
use wolf_plugin::{Download, File, Game, Manifest, Source, UreqTransport, discover};

#[cfg(feature = "testing")]
pub mod testing;

/// A catalog of games: a loaded plugin, or a fake in tests.
pub trait GameSource: Send {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn catalog(&mut self, page: u32) -> Result<Vec<Game>, String>;
    fn files(&mut self, game: &str) -> Result<Vec<File>, String>;
    fn resolve(&mut self, game: &str, file: &str) -> Result<Download, String>;
}

impl GameSource for Source {
    fn id(&self) -> &str {
        &self.manifest().id
    }
    fn name(&self) -> &str {
        &self.manifest().name
    }
    fn catalog(&mut self, page: u32) -> Result<Vec<Game>, String> {
        Source::catalog(self, page).map_err(|e| e.to_string())
    }
    fn files(&mut self, game: &str) -> Result<Vec<File>, String> {
        Source::files(self, game).map_err(|e| e.to_string())
    }
    fn resolve(&mut self, game: &str, file: &str) -> Result<Download, String> {
        Source::resolve(self, game, file).map_err(|e| e.to_string())
    }
}

/// Why an install from a source failed.
#[derive(Debug, Error)]
pub enum InstallError {
    #[error("{0}")]
    Source(String),
    #[error(transparent)]
    Library(#[from] LibraryError),
}

/// Where the library and the plugins live.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// Library root; `wolf_library::default_root()` when absent.
    pub library: Option<PathBuf>,
    /// Plugin folders; the default search path when empty.
    pub plugins: Vec<PathBuf>,
}

impl Places {
    pub fn library_root(&self) -> Result<PathBuf, String> {
        self.library.clone().or_else(wolf_library::default_root).ok_or_else(|| "no data directory; pass --library".into())
    }

    /// The given plugin folders, else the user data folder, the build's `plugins/dist` and `./plugins/dist`.
    pub fn plugin_dirs(&self) -> Vec<PathBuf> {
        if !self.plugins.is_empty() {
            return self.plugins.clone();
        }
        let mut dirs = Vec::new();
        if let Some(d) = dirs::data_dir() {
            dirs.push(d.join("yellow-wolf").join("plugins"));
        }
        if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            dirs.push(exe_dir.join("../../plugins/dist"));
        }
        dirs.push(PathBuf::from("plugins/dist"));
        dirs
    }

    /// Plugins found, first one wins for a repeated id.
    pub fn plugins(&self) -> Vec<(PathBuf, Manifest)> {
        let mut seen = std::collections::HashSet::new();
        discover(&self.plugin_dirs()).into_iter().filter(|(_, m)| seen.insert(m.id.clone())).collect()
    }

    /// Loads the plugin with this id.
    pub fn load(&self, id: &str) -> Result<Box<dyn GameSource>, String> {
        let Some((wasm, manifest)) = self.plugins().into_iter().find(|(_, m)| m.id == id) else {
            return Err(format!("no source plugin {id:?}"));
        };
        let bytes = std::fs::read(&wasm).map_err(|e| format!("reading {}: {e}", wasm.display()))?;
        let source = Source::load(&bytes, manifest, Box::new(UreqTransport::new())).map_err(|e| e.to_string())?;
        Ok(Box::new(source))
    }
}

fn is_archive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".zip") || n.ends_with(".7z")
}

/// The file to install: a Windows archive, else any archive, else a Windows file.
pub fn pick_file(files: &[File]) -> Result<&File, String> {
    let windows = |f: &&File| f.platforms.iter().any(|p| p == "windows");
    files
        .iter()
        .filter(windows)
        .find(|f| is_archive(&f.name))
        .or_else(|| files.iter().find(|f| is_archive(&f.name)))
        .or_else(|| files.iter().find(windows))
        .ok_or_else(|| {
            let names: Vec<String> = files.iter().map(|f| format!("{} ({})", f.name, f.id)).collect();
            format!("no Windows or .zip/.7z file to install; pick one with --file: {}", names.join(", "))
        })
}

/// The catalog entry of `game`, scanning up to `pages` pages.
pub fn find_listed(src: &mut dyn GameSource, game: &str, pages: u32) -> Option<Game> {
    for page in 0..pages {
        let games = src.catalog(page).ok()?;
        if games.is_empty() {
            return None;
        }
        if let Some(g) = games.into_iter().find(|g| g.id == game) {
            return Some(g);
        }
    }
    None
}

/// Resolves `file` of `game` and downloads it right away (links can expire within a minute).
/// `cover` is the cover URL and `title` the preferred id (usually from the catalog entry).
#[allow(clippy::too_many_arguments)]
pub fn install_from_source(
    lib: &mut Library,
    src: &mut dyn GameSource,
    game: &str,
    file: &str,
    cover: Option<String>,
    title: Option<String>,
    key: &KeySpec,
    progress: &mut dyn FnMut(&str),
) -> Result<Installed, InstallError> {
    progress("resolving download");
    let d = src.resolve(game, file).map_err(InstallError::Source)?;
    let fetch = Fetch { url: d.url, file_name: Some(d.file_name), headers: d.headers };
    let origin = Origin {
        source: format!("{}:{game}", src.id()),
        cover,
        id_hint: title,
        ..Origin::default()
    };
    Ok(lib.install_url(&fetch, origin, key, progress)?)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeSource, serve_game_zip};
    use wolf_archive::KeySpec;
    use wolf_library::Library;
    use wolf_plugin::{File, Game};

    fn file(id: &str, name: &str, platforms: &[&str]) -> File {
        File { id: id.into(), name: name.into(), size: None, platforms: platforms.iter().map(|p| p.to_string()).collect() }
    }

    #[test]
    fn pick_file_prefers_windows() {
        let files = vec![file("1", "Credits.txt", &[]), file("2", "mac.zip", &["osx"]), file("3", "game.zip", &["windows"])];
        assert_eq!(pick_file(&files).expect("picked").id, "3");
    }

    #[test]
    fn pick_file_falls_back_to_archive() {
        let files = vec![file("1", "Credits.txt", &[]), file("2", "Game.7z", &[])];
        assert_eq!(pick_file(&files).expect("picked").id, "2");
    }

    #[test]
    fn pick_file_lists_names_when_nothing_fits() {
        let files = vec![file("1", "Credits.txt", &[]), file("2", "manual.pdf", &[])];
        let err = pick_file(&files).expect_err("nothing to pick");
        assert!(err.contains("Credits.txt") && err.contains("manual.pdf") && err.contains("--file"), "{err}");
    }

    #[test]
    fn install_from_source_uses_title_as_id() {
        let url = serve_game_zip();
        let mut src = FakeSource::new("fake", url);
        let root = tempfile::tempdir().expect("tempdir");
        let mut lib = Library::open(root.path()).expect("library");
        let listed = src.catalog(0).expect("catalog").remove(0);
        let g = install_from_source(&mut lib, &mut src, &listed.id, "f1", None, Some(listed.title), &KeySpec::Auto, &mut |_| {})
            .expect("installed");
        assert_eq!(g.source, "fake:g1");
        assert_eq!(g.id, "first-game");
        assert!(root.path().join("first-game/Data/BasicData/Game.dat").is_file());
    }

    #[test]
    fn find_listed_scans_pages() {
        let mut src = FakeSource::new("fake", String::new());
        assert_eq!(find_listed(&mut src, "g2", 3).map(|g: Game| g.title), Some("Second Game".into()));
        assert!(find_listed(&mut src, "nope", 3).is_none());
    }

    #[test]
    fn places_prefer_given_plugin_dirs() {
        let places = Places { library: None, plugins: vec!["x".into()] };
        assert_eq!(places.plugin_dirs(), vec![std::path::PathBuf::from("x")]);
    }
}
