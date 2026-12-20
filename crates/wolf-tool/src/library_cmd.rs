//! Library and source commands: install, list and remove games; browse source plugins.

use anyhow::{Context, Result};
use std::path::Path;
use wolf_archive::KeySpec;
use wolf_library::{Fetch, Library, Origin};
use wolf_sources::{GameSource, Places, find_listed, install_from_source, pick_file};

/// How many catalog pages to scan for a game's entry (cover, title) when installing from a source.
const COVER_PAGES: u32 = 5;

fn library(places: &Places) -> Result<Library> {
    let root = places.library_root().map_err(anyhow::Error::msg)?;
    Library::open(&root).with_context(|| format!("opening library {}", root.display()))
}

fn source(places: &Places, id: &str) -> Result<Box<dyn GameSource>> {
    places.load(id).map_err(|e| anyhow::anyhow!("{e}; see `wolf-tool sources`"))
}

pub(crate) fn sources(places: &Places) {
    for (_, m) in places.plugins() {
        println!("{}\t{}\t{}", m.id, m.name, m.version);
    }
}

pub(crate) fn catalog(places: &Places, src_id: &str, page: u32) -> Result<()> {
    for g in source(places, src_id)?.catalog(page).map_err(anyhow::Error::msg)? {
        println!("{}\t{}\t{}\t{}\t{}", g.id, g.title, g.author, g.platforms.join(","), g.cover.unwrap_or_default());
    }
    Ok(())
}

fn size_text(size: Option<u64>) -> String {
    size.map_or_else(|| "?".into(), |b| format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0)))
}

pub(crate) fn files(places: &Places, src_id: &str, game: &str) -> Result<()> {
    for f in source(places, src_id)?.files(game).map_err(anyhow::Error::msg)? {
        println!("{}\t{}\t{}\t{}", f.id, f.name, size_text(f.size), f.platforms.join(","));
    }
    Ok(())
}

fn progress(msg: &str) {
    eprintln!("{msg}");
}

/// Installs from a local path or an `http(s)` URL.
pub(crate) fn install_target(places: &Places, target: &str, key: &KeySpec, cover: Option<String>) -> Result<()> {
    let mut lib = library(places)?;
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

/// Installs a game from a source plugin: pick a file, resolve it, download right away.
pub(crate) fn install_source(
    places: &Places,
    src_id: &str,
    game: &str,
    file: Option<String>,
    key: &KeySpec,
    cover: Option<String>,
) -> Result<()> {
    let mut lib = library(places)?;
    let mut src = source(places, src_id)?;
    let files = src.files(game).map_err(anyhow::Error::msg)?;
    let file_id = match file {
        Some(id) => id,
        None => pick_file(&files).map_err(anyhow::Error::msg)?.id.clone(),
    };
    let listed = find_listed(src.as_mut(), game, COVER_PAGES);
    let cover = cover.or_else(|| listed.as_ref().and_then(|g| g.cover.clone()));
    let title = listed.map(|g| g.title);
    let installed = install_from_source(&mut lib, src.as_mut(), game, &file_id, cover, title, key, &mut progress)?;
    println!("installed {}\t{}", installed.id, installed.title);
    Ok(())
}

pub(crate) fn games(places: &Places) -> Result<()> {
    let lib = library(places)?;
    for g in lib.games() {
        let cover = lib.cover_path(&g.id).map(|p| p.display().to_string()).unwrap_or_default();
        println!("{}\t{}\t{}\t{}\t{}", g.id, g.title, g.source, g.version.as_deref().unwrap_or("-"), cover);
    }
    Ok(())
}

pub(crate) fn remove(places: &Places, id: &str) -> Result<()> {
    library(places)?.remove(id)?;
    println!("removed {id}");
    Ok(())
}
