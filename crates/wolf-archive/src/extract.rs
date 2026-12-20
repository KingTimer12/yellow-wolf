//! Extracts an installed game: archives become plain folders.

use std::fs;
use std::path::{Path, PathBuf};

use crate::inner::{is_encrypted_inner, strip_anti_unpack_prefix};
use crate::{Archive, ArchiveError, KeySpec};

/// Summary of an [`extract_game`] run.
#[derive(Debug, Default, Clone)]
pub struct ExtractReport {
    archives: usize,
    files: usize,
    bytes: u64,
    crypt_versions: Vec<(String, u16)>,
    encrypted_inner_files: usize,
}

impl ExtractReport {
    /// Number of `.wolf` archives extracted.
    pub fn archives(&self) -> usize {
        self.archives
    }

    /// Number of files written (archive entries plus copied loose files).
    pub fn files(&self) -> usize {
        self.files
    }

    /// Total bytes written.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Crypt version of each archive, by archive file name.
    pub fn crypt_versions(&self) -> &[(String, u16)] {
        &self.crypt_versions
    }

    /// Data files whose inner encryption was kept (they are decrypted when loaded).
    pub fn encrypted_inner_files(&self) -> usize {
        self.encrypted_inner_files
    }
}

/// Validates one archive path component and returns it unchanged.
fn safe_component(c: &str) -> Result<&str, ArchiveError> {
    let bad = c.is_empty()
        || c == "."
        || c == ".."
        || c.contains([':', '\\', '/', '\0'])
        || c.ends_with([' ', '.']);
    if bad { Err(ArchiveError::UnsafePath(c.to_owned())) } else { Ok(c) }
}

fn is_skipped(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("dll"))
}

fn is_wolf(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("wolf"))
}

struct Extractor {
    out: PathBuf,
    /// Keys tried before the built-in ones: the user's, then a Wolf Pro key.
    keys: Vec<Vec<u8>>,
    report: ExtractReport,
}

/// Recovers the archive key from a Wolf Pro game's key carrier (`Data/Game.wolf`, ...).
fn pro_key(carrier: &Path) -> Result<Vec<u8>, ArchiveError> {
    let mut bytes = fs::read(carrier)?;
    let key = fenriir::pro::dxarc_key(&mut bytes).map_err(|e| ArchiveError::ProKey(e.to_string()))?;
    Ok(key.key_buffer())
}

impl Extractor {
    fn write(&mut self, rel: &Path, bytes: &[u8]) -> Result<(), ArchiveError> {
        let path = self.out.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, bytes)?;
        self.report.files += 1;
        self.report.bytes += bytes.len() as u64;
        Ok(())
    }

    fn archive(&mut self, file: &Path, into: &Path, progress: &mut dyn FnMut(&str)) -> Result<(), ArchiveError> {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        progress(&name);
        let keys: Vec<&[u8]> = self.keys.iter().map(Vec::as_slice).collect();
        let ar = Archive::open_with_keys(fs::read(file)?, &keys)?;
        self.report.crypt_versions.push((name, ar.crypt_version()));
        self.report.archives += 1;
        let basic_data = into.file_name().is_some_and(|n| n.eq_ignore_ascii_case("BasicData"));
        for e in ar.entries() {
            let mut rel = into.to_path_buf();
            for c in e.path().split('/') {
                rel.push(safe_component(c)?);
            }
            let mut bytes = ar.read(e)?;
            let leaf = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let in_basic = basic_data || rel.parent().and_then(|p| p.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("BasicData"));
            if in_basic {
                bytes = strip_anti_unpack_prefix(&leaf, bytes);
                if is_encrypted_inner(&leaf, &bytes) {
                    tracing::warn!("{}: encrypted inner data left as-is", rel.display());
                    self.report.encrypted_inner_files += 1;
                }
            }
            self.write(&rel, &bytes)?;
        }
        Ok(())
    }

    /// Copies loose files (not archives, not executables), overwriting entries
    /// extracted from archives: loose files win, as in the Wolf engine.
    fn copy_loose(&mut self, dir: &Path, rel: &Path) -> Result<(), ArchiveError> {
        let mut items: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        items.sort_by_key(|e| e.file_name());
        for item in items {
            let path = item.path();
            let rel_path = rel.join(item.file_name());
            if item.file_type()?.is_dir() {
                self.copy_loose(&path, &rel_path)?;
            } else if !is_skipped(&path) && !(is_wolf(&path) && Self::is_archive_slot(&rel_path)) {
                let bytes = fs::read(&path)?;
                self.write(&rel_path, &bytes)?;
            }
        }
        Ok(())
    }

    /// `Data/X.wolf` or a root `Data.wolf`.
    fn is_archive_slot(rel: &Path) -> bool {
        let parts: Vec<_> = rel.components().collect();
        match parts.as_slice() {
            [_] => true,
            [d, _] => d.as_os_str().eq_ignore_ascii_case("Data"),
            _ => false,
        }
    }
}

fn data_dir(game_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(game_dir).ok()?;
    entries
        .filter_map(Result::ok)
        .find(|e| e.file_name().eq_ignore_ascii_case("Data") && e.path().is_dir())
        .map(|e| e.path())
}

fn data_wolf(game_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(game_dir).ok()?;
    entries
        .filter_map(Result::ok)
        .find(|e| e.file_name().eq_ignore_ascii_case("Data.wolf") && e.path().is_file())
        .map(|e| e.path())
}

fn partial_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".partial");
    dest.with_file_name(name)
}

/// Extracts the game in `game_dir` to `dest`: every `Data/X.wolf` becomes
/// `Data/X/…`, a root `Data.wolf` becomes `Data/…`, loose files are copied
/// (and win over archive entries), executables and DLLs are skipped. Work is
/// done in `<dest>.partial`, which replaces `dest` only on success.
pub fn extract_game(game_dir: &Path, dest: &Path, key: &KeySpec, progress: &mut dyn FnMut(&str)) -> Result<ExtractReport, ArchiveError> {
    let data = data_dir(game_dir);
    let single = data_wolf(game_dir);
    if data.is_none() && single.is_none() {
        return Err(ArchiveError::NotAGame(game_dir.to_path_buf()));
    }
    let partial = partial_path(dest);
    if partial.exists() {
        fs::remove_dir_all(&partial)?;
    }
    fs::create_dir_all(&partial)?;
    let mut ex = Extractor { out: partial.clone(), keys: Vec::new(), report: ExtractReport::default() };
    if let KeySpec::KeyString(k) = key {
        ex.keys.push(k.clone());
    }
    let result = (|| {
        if let Some(single) = &single {
            ex.archive(single, Path::new("Data"), progress)?;
        }
        if let Some(data) = &data {
            let mut wolves: Vec<PathBuf> = fs::read_dir(data)?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_wolf(p))
                .collect();
            wolves.sort();
            // A Pro game hides its archive key in a carrier archive, which holds no game files.
            if let Some(carrier) = wolves.iter().find(|p| fenriir::game::is_carrier(p)) {
                ex.keys.push(pro_key(carrier)?);
            }
            for w in wolves.iter().filter(|p| !fenriir::game::is_carrier(p)) {
                let stem = w.file_stem().map(|s| s.to_os_string()).unwrap_or_default();
                ex.archive(w, &Path::new("Data").join(stem), progress)?;
            }
        }
        ex.copy_loose(game_dir, Path::new(""))?;
        if dest.exists() {
            fs::remove_dir_all(dest)?;
        }
        fs::rename(&partial, dest)?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(ex.report),
        Err(e) => {
            let _ = fs::remove_dir_all(&partial);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_builder::{build_archive, build_archive_raw};
    use std::fs;

    fn game_with(archives: &[(&str, Vec<u8>)]) -> tempfile::TempDir {
        let g = tempfile::tempdir().unwrap();
        fs::create_dir_all(g.path().join("Data")).unwrap();
        fs::write(g.path().join("Game.ini"), b"[DEFAULT]").unwrap();
        fs::write(g.path().join("GamePro.exe"), b"MZ").unwrap();
        for (name, bytes) in archives {
            fs::write(g.path().join("Data").join(name), bytes).unwrap();
        }
        g
    }

    fn run(game: &Path, dest: &Path) -> Result<ExtractReport, ArchiveError> {
        extract_game(game, dest, &KeySpec::Auto, &mut |_| {})
    }

    #[test]
    fn extracts_into_data_subdirs() {
        let g = game_with(&[("BasicData.wolf", build_archive(&[("Game.dat", b"GAME")], 0x3))]);
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("game");
        let report = run(g.path(), &dest).unwrap();
        assert_eq!(fs::read(dest.join("Data/BasicData/Game.dat")).unwrap(), b"GAME");
        assert!(dest.join("Game.ini").exists());
        assert!(!dest.join("GamePro.exe").exists());
        assert!(!dest.join("Data/BasicData.wolf").exists());
        assert!(!out.path().join("game.partial").exists());
        assert_eq!((report.archives(), report.files()), (1, 2));
    }

    #[test]
    fn loose_files_override_archive_entries() {
        let g = game_with(&[("BasicData.wolf", build_archive(&[("Game.dat", b"OLD")], 0x3))]);
        fs::create_dir_all(g.path().join("Data/BasicData")).unwrap();
        fs::write(g.path().join("Data/BasicData/Game.dat"), b"NEW").unwrap();
        let out = tempfile::tempdir().unwrap();
        run(g.path(), &out.path().join("g")).unwrap();
        assert_eq!(fs::read(out.path().join("g/Data/BasicData/Game.dat")).unwrap(), b"NEW");
    }

    #[test]
    fn rejects_parent_dir_entry() {
        let g = game_with(&[("Evil.wolf", build_archive(&[("../evil.txt", b"x")], 0x3))]);
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("game");
        assert!(matches!(run(g.path(), &dest), Err(ArchiveError::UnsafePath(_))));
        assert!(!dest.exists());
        assert!(!out.path().join("game.partial").exists());
        assert!(!out.path().join("evil.txt").exists());
    }

    #[test]
    fn re_extract_replaces_dest() {
        let g = game_with(&[("BasicData.wolf", build_archive(&[("Game.dat", b"GAME")], 0x3))]);
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("game");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("stale.txt"), b"old").unwrap();
        run(g.path(), &dest).unwrap();
        assert!(!dest.join("stale.txt").exists());
        assert!(dest.join("Data/BasicData/Game.dat").exists());
    }

    #[test]
    fn japanese_name_roundtrips() {
        let name = encoding_rs::SHIFT_JIS.encode("画像.png").0.into_owned();
        let g = game_with(&[("Picture.wolf", build_archive_raw(&[(&name, b"img")], 0x3))]);
        let out = tempfile::tempdir().unwrap();
        run(g.path(), &out.path().join("g")).unwrap();
        assert_eq!(fs::read(out.path().join("g/Data/Picture/画像.png")).unwrap(), b"img");
    }

    #[test]
    fn single_data_wolf_extracts_to_data() {
        let g = tempfile::tempdir().unwrap();
        fs::write(g.path().join("Data.wolf"), build_archive(&[("BasicData/Game.dat", b"G")], 0x3)).unwrap();
        let out = tempfile::tempdir().unwrap();
        run(g.path(), &out.path().join("g")).unwrap();
        assert_eq!(fs::read(out.path().join("g/Data/BasicData/Game.dat")).unwrap(), b"G");
    }

    #[test]
    fn bad_pro_carrier_is_error() {
        let g = game_with(&[
            ("Game.wolf", b"not a carrier".to_vec()),
            ("BasicData.wolf", build_archive(&[("Game.dat", b"GAME")], 0x3)),
        ]);
        let out = tempfile::tempdir().unwrap();
        assert!(matches!(run(g.path(), &out.path().join("g")), Err(ArchiveError::ProKey(_))));
    }

    #[test]
    fn not_a_game_folder() {
        let g = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        assert!(matches!(run(g.path(), &out.path().join("g")), Err(ArchiveError::NotAGame(_))));
    }

    #[test]
    fn anti_unpack_prefix_stripped_on_extract() {
        let mut dat = crate::inner::ANTI_UNPACK_PREFIX.to_vec();
        dat.extend_from_slice(b"\0W");
        let g = game_with(&[("BasicData.wolf", build_archive(&[("Game.dat", &dat)], 0x3))]);
        let out = tempfile::tempdir().unwrap();
        run(g.path(), &out.path().join("g")).unwrap();
        assert_eq!(fs::read(out.path().join("g/Data/BasicData/Game.dat")).unwrap(), b"\0W");
    }
}
