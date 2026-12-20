//! Library and source commands: install, list and remove games; browse source plugins.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use wolf_archive::KeySpec;
use wolf_library::{Fetch, Library, Origin};
use wolf_plugin::{File, Manifest, Source, UreqTransport, discover};

/// How many catalog pages to scan for a game's entry (cover, title) when installing from a source.
const COVER_PAGES: u32 = 5;

/// Where the library and the plugins live.
pub(crate) struct Places {
    pub library: Option<PathBuf>,
    pub plugins: Vec<PathBuf>,
}

impl Places {
    fn library(&self) -> Result<Library> {
        let root = match &self.library {
            Some(r) => r.clone(),
            None => wolf_library::default_root().context("no data directory; pass --library")?,
        };
        Library::open(&root).with_context(|| format!("opening library {}", root.display()))
    }

    fn plugin_dirs(&self) -> Vec<PathBuf> {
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

    fn plugins(&self) -> Vec<(PathBuf, Manifest)> {
        let mut seen = std::collections::HashSet::new();
        discover(&self.plugin_dirs()).into_iter().filter(|(_, m)| seen.insert(m.id.clone())).collect()
    }

    fn source(&self, id: &str) -> Result<Source> {
        let plugins = self.plugins();
        let Some((wasm, manifest)) = plugins.into_iter().find(|(_, m)| m.id == id) else {
            bail!("no source plugin {id:?}; see `wolf-tool sources`");
        };
        let bytes = std::fs::read(&wasm).with_context(|| format!("reading {}", wasm.display()))?;
        Ok(Source::load(&bytes, manifest, Box::new(UreqTransport::new()))?)
    }
}

pub(crate) fn sources(places: &Places) {
    for (_, m) in places.plugins() {
        println!("{}\t{}\t{}", m.id, m.name, m.version);
    }
}

pub(crate) fn catalog(places: &Places, source: &str, page: u32) -> Result<()> {
    for g in places.source(source)?.catalog(page)? {
        println!("{}\t{}\t{}\t{}\t{}", g.id, g.title, g.author, g.platforms.join(","), g.cover.unwrap_or_default());
    }
    Ok(())
}

fn size_text(size: Option<u64>) -> String {
    size.map_or_else(|| "?".into(), |b| format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0)))
}

pub(crate) fn files(places: &Places, source: &str, game: &str) -> Result<()> {
    for f in places.source(source)?.files(game)? {
        println!("{}\t{}\t{}\t{}", f.id, f.name, size_text(f.size), f.platforms.join(","));
    }
    Ok(())
}

fn is_archive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".zip") || n.ends_with(".7z")
}

/// The file to install: a Windows archive, else any archive, else a Windows file.
pub(crate) fn pick_file(files: &[File]) -> Result<&File, String> {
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

fn progress(msg: &str) {
    eprintln!("{msg}");
}

/// Installs from a local path or an `http(s)` URL.
pub(crate) fn install_target(places: &Places, target: &str, key: &KeySpec, cover: Option<String>) -> Result<()> {
    let mut lib = places.library()?;
    let is_url = target.starts_with("http://") || target.starts_with("https://");
    let game = if is_url {
        let origin = Origin { source: format!("url:{target}"), cover, ..Origin::default() };
        lib.install_url(&Fetch { url: target.into(), ..Fetch::default() }, origin, key, &mut progress)?
    } else {
        let path = Path::new(target);
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let origin = Origin { source: format!("local:{}", abs.display()), cover, ..Origin::default() };
        lib.install_path(path, origin, key, &mut progress)?
    };
    println!("installed {}\t{}", game.id, game.title);
    Ok(())
}

fn find_game(src: &mut Source, game: &str) -> Option<wolf_plugin::Game> {
    for page in 0..COVER_PAGES {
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

/// Installs a game from a source plugin: pick a file, resolve it, download right away.
pub(crate) fn install_source(
    places: &Places,
    source: &str,
    game: &str,
    file: Option<String>,
    key: &KeySpec,
    cover: Option<String>,
) -> Result<()> {
    let mut lib = places.library()?;
    let mut src = places.source(source)?;
    let files = src.files(game)?;
    let file_id = match file {
        Some(id) => id,
        None => pick_file(&files).map_err(anyhow::Error::msg)?.id.clone(),
    };
    let listed = find_game(&mut src, game);
    let cover = cover.or_else(|| listed.as_ref().and_then(|g| g.cover.clone()));
    let id_hint = listed.map(|g| g.title);
    // The resolved link can expire within a minute: download immediately.
    let d = src.resolve(game, &file_id)?;
    let fetch = Fetch { url: d.url, file_name: Some(d.file_name), headers: d.headers };
    let origin = Origin { source: format!("{source}:{game}"), cover, id_hint, ..Origin::default() };
    let installed = lib.install_url(&fetch, origin, key, &mut progress)?;
    println!("installed {}\t{}", installed.id, installed.title);
    Ok(())
}

pub(crate) fn games(places: &Places) -> Result<()> {
    let lib = places.library()?;
    for g in lib.games() {
        let cover = lib.cover_path(&g.id).map(|p| p.display().to_string()).unwrap_or_default();
        println!("{}\t{}\t{}\t{}\t{}", g.id, g.title, g.source, g.version.as_deref().unwrap_or("-"), cover);
    }
    Ok(())
}

pub(crate) fn remove(places: &Places, id: &str) -> Result<()> {
    places.library()?.remove(id)?;
    println!("removed {id}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wolf_plugin::File;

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
}
