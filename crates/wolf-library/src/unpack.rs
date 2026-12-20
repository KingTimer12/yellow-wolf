//! Archive unpacking (zip, 7z) and detection of the game folder inside it.

use crate::LibraryError;
use std::collections::VecDeque;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Zip,
    SevenZ,
}

fn kind_of(path: &Path) -> Result<Kind, LibraryError> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        Some("zip") => return Ok(Kind::Zip),
        Some("7z") => return Ok(Kind::SevenZ),
        _ => {}
    }
    let mut magic = [0u8; 6];
    let n = fs::File::open(path)?.read(&mut magic)?;
    match &magic[..n] {
        [b'P', b'K', 3, 4, ..] => Ok(Kind::Zip),
        [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C] => Ok(Kind::SevenZ),
        _ => Err(LibraryError::UnsupportedArchive(path.display().to_string())),
    }
}

/// Unpacks the `.zip` or `.7z` at `archive` into `into`, rejecting entries that escape it.
pub(crate) fn unpack(archive: &Path, into: &Path) -> Result<(), LibraryError> {
    match kind_of(archive)? {
        Kind::Zip => unzip(archive, into),
        Kind::SevenZ => un7z(archive, into),
    }
}

fn unzip(archive: &Path, into: &Path) -> Result<(), LibraryError> {
    let mut zip = zip::ZipArchive::new(fs::File::open(archive)?)
        .map_err(|e| LibraryError::UnsupportedArchive(format!("{}: {e}", archive.display())))?;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| LibraryError::UnsupportedArchive(format!("{}: {e}", archive.display())))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(LibraryError::UnsafePath(String::from_utf8_lossy(entry.name_raw()).into_owned()));
        };
        let out = into.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
        } else {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent)?;
            }
            std::io::copy(&mut entry, &mut fs::File::create(&out)?)?;
        }
    }
    Ok(())
}

fn is_safe_relative(name: &str) -> bool {
    let p = Path::new(name);
    !name.contains(':') && p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && !name.split(['/', '\\']).any(|c| c == "..")
}

fn un7z(archive: &Path, into: &Path) -> Result<(), LibraryError> {
    let bad = |e: sevenz_rust2::Error| LibraryError::UnsupportedArchive(format!("{}: {e}", archive.display()));
    let listing = sevenz_rust2::Archive::open(archive).map_err(bad)?;
    if let Some(entry) = listing.files.iter().find(|e| !is_safe_relative(e.name())) {
        return Err(LibraryError::UnsafePath(entry.name().to_string()));
    }
    sevenz_rust2::decompress_with_extract_fn(fs::File::open(archive)?, into, sevenz_rust2::default_entry_extract_fn)
        .map_err(bad)
}

fn child_named(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
}

fn looks_like_game(dir: &Path) -> bool {
    if child_named(dir, "Data.wolf").is_some_and(|p| p.is_file()) {
        return true;
    }
    let Some(data) = child_named(dir, "Data").filter(|p| p.is_dir()) else { return false };
    if child_named(&data, "BasicData").is_some_and(|p| p.is_dir()) {
        return true;
    }
    fs::read_dir(&data).into_iter().flatten().filter_map(Result::ok).any(|e| {
        e.path().is_file() && e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("wolf"))
    })
}

/// Returns the shallowest folder under `dir` (or `dir` itself) that looks like a Wolf game:
/// it has `Data.wolf`, or a `Data` folder with `BasicData` or `*.wolf` archives.
pub(crate) fn find_game_root(dir: &Path) -> Option<PathBuf> {
    let mut queue = VecDeque::from([dir.to_path_buf()]);
    while let Some(d) = queue.pop_front() {
        if looks_like_game(&d) {
            return Some(d);
        }
        let mut subs: Vec<PathBuf> = fs::read_dir(&d)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        subs.sort();
        queue.extend(subs);
    }
    None
}
