//! `.wolf` archives (DxLib DXArchive), read through the `fenriir` crate.

use fenriir::dxa::{self, detect};
use fenriir::error::DxaError;

use crate::ArchiveError;

/// Which key to use when opening an archive.
#[derive(Debug, Clone)]
pub enum KeySpec {
    /// Detect from the archive's crypt version and the built-in key table.
    Auto,
    /// Use this key string (tried before the built-in keys).
    KeyString(Vec<u8>),
}

/// A file stored in an archive.
#[derive(Debug, Clone)]
pub struct Entry {
    path: String,
    size: u64,
    index: usize,
}

impl Entry {
    /// Path inside the archive, `/`-separated, original case.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Uncompressed size in bytes, as the archive records it.
    pub fn size(&self) -> u64 {
        self.size
    }
}

/// An opened archive held in memory.
pub struct Archive {
    inner: dxa::Archive<'static>,
    entries: Vec<Entry>,
    crypt_version: u16,
}

/// Archive names are Shift-JIS (code page 932) unless the archive says UTF-8.
fn decode_name(raw: &[u8], code_page: u32) -> String {
    let encoding = if code_page == 65001 { encoding_rs::UTF_8 } else { encoding_rs::SHIFT_JIS };
    encoding.decode_without_bom_handling(raw).0.into_owned()
}

/// Pro archives (crypt version 1000+, and the ChaCha `0xC8` variant) need a key derived
/// from the game's carrier file.
fn needs_pro_key(crypt_version: u16) -> bool {
    crypt_version >= 1000 || crypt_version == detect::CC2_PRO_VERSION
}

fn convert(err: DxaError, crypt_version: u16, user_key: bool) -> ArchiveError {
    match err {
        DxaError::BadMagic => ArchiveError::NotDxa,
        DxaError::UnsupportedVersion { version, .. } => ArchiveError::UnsupportedVersion(version),
        DxaError::Undecryptable { .. } if !user_key && needs_pro_key(crypt_version) => {
            ArchiveError::UnsupportedCrypt { crypt_version }
        }
        DxaError::Undecryptable { .. } => ArchiveError::WrongKey,
        other => ArchiveError::Corrupt(other.to_string()),
    }
}

impl Archive {
    /// Opens an archive from its bytes.
    pub fn open(bytes: Vec<u8>, key: &KeySpec) -> Result<Archive, ArchiveError> {
        match key {
            KeySpec::Auto => Self::open_with_keys(bytes, &[]),
            KeySpec::KeyString(k) => Self::open_with_keys(bytes, &[k.as_slice()]),
        }
    }

    /// Opens an archive, trying `extra_keys` before the built-in ones.
    pub(crate) fn open_with_keys(bytes: Vec<u8>, extra_keys: &[&[u8]]) -> Result<Archive, ArchiveError> {
        // No magic check here: v5/v6 headers are obfuscated with the key, so they do not
        // start with "DX"; fenriir tries the plain and the keyed reads and reports bad magic.
        // Only v8 headers carry a crypt version; older generations report 0.
        let crypt_version = detect::crypt_version(&bytes).unwrap_or(0);
        let user_key = !extra_keys.is_empty();
        let plain_magic = bytes.starts_with(b"DX");
        let (inner, _) = detect::open_owned(bytes, extra_keys).map_err(|e| match e {
            // No plain magic and no key that reads the header: not an archive, or one whose
            // key is unknown.
            _ if !plain_magic && user_key => ArchiveError::WrongKey,
            _ if !plain_magic => ArchiveError::NotDxa,
            e => convert(e, crypt_version, user_key),
        })?;
        let code_page = inner.char_code_format();
        let entries = inner
            .entries()
            .iter()
            .enumerate()
            .map(|(index, e)| Entry { path: decode_name(&e.path, code_page), size: e.size, index })
            .collect();
        Ok(Archive { inner, entries, crypt_version })
    }

    /// All files, in archive order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The Wolf crypt version from the header (0 for plain DxLib archives).
    pub fn crypt_version(&self) -> u16 {
        self.crypt_version
    }

    /// Reads, decrypts and decompresses one file.
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>, ArchiveError> {
        let entry = self.inner.entries().get(e.index).ok_or_else(|| ArchiveError::Corrupt("entry from another archive".into()))?;
        self.inner.read(entry).map_err(|err| convert(err, self.crypt_version, false))
    }
}

/// Name of the built-in key for a crypt version, if any.
pub fn known_key_name(crypt_version: u16) -> Option<&'static str> {
    if crypt_version == 0 {
        return None;
    }
    detect::key_for(crypt_version).map(|k| k.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_builder::{build_archive, build_archive_raw};
    use fenriir::dxa::builder::Builder;
    use fenriir::dxa::header::Generation;

    #[test]
    fn reads_plain_archive_with_subdir() {
        let a = build_archive(&[("Game.dat", b"GAME"), ("Map/A.mps", b"MAPA")], 0x3);
        let ar = Archive::open(a, &KeySpec::Auto).unwrap();
        let paths: Vec<_> = ar.entries().iter().map(Entry::path).collect();
        assert_eq!(paths, ["Game.dat", "Map/A.mps"]);
        assert_eq!(ar.read(&ar.entries()[1]).unwrap(), b"MAPA");
        assert_eq!(ar.entries()[0].size(), 4);
    }

    #[test]
    fn reads_wolf_v331_archive() {
        let key = detect::key_for(0x14B).unwrap().key;
        let mut b = Builder::new(Generation::V8).key(key).crypt_version(0x14B);
        // The Wolf 3.31 cipher needs a body of at least 0x400 bytes: use incompressible data.
        let mut state = 0x1234_5678u32;
        let data: Vec<u8> = (0..4096)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            })
            .collect();
        b.insert(b"Game.dat", data.clone()).unwrap();
        let ar = Archive::open(b.finish().unwrap(), &KeySpec::Auto).unwrap();
        assert_eq!(ar.crypt_version(), 0x14B);
        assert_eq!(ar.read(&ar.entries()[0]).unwrap(), data);
    }

    #[test]
    fn user_key_opens_custom_archive_and_wrong_key_fails() {
        let mut b = Builder::new(Generation::V8).key(b"MyOwnKey");
        b.insert(b"Game.dat", b"secret".to_vec()).unwrap();
        let bytes = b.finish().unwrap();
        let ar = Archive::open(bytes.clone(), &KeySpec::KeyString(b"MyOwnKey".to_vec())).unwrap();
        assert_eq!(ar.read(&ar.entries()[0]).unwrap(), b"secret");
        assert!(matches!(
            Archive::open(bytes, &KeySpec::KeyString(b"NotTheKey".to_vec())),
            Err(ArchiveError::WrongKey)
        ));
    }

    #[test]
    fn truncated_archive_is_error_not_panic() {
        let mut a = build_archive(&[("Game.dat", b"GAME")], 0x3);
        a.truncate(70);
        assert!(Archive::open(a, &KeySpec::Auto).is_err());
    }

    #[test]
    fn not_dxa() {
        let r = Archive::open(b"PK\x03\x04 not dxa".to_vec(), &KeySpec::Auto);
        assert!(matches!(r, Err(ArchiveError::NotDxa)), "{:?}", r.err());
    }

    #[test]
    fn opens_obfuscated_v6_header() {
        use fenriir::dxa::builder::Builder;
        use fenriir::dxa::header::Generation;
        let mut b = Builder::new(Generation::V6).key(b"oldkey");
        b.insert(b"Game.dat", b"GAME".to_vec()).unwrap();
        let bytes = b.finish().unwrap();
        assert!(!bytes.starts_with(b"DX"), "v6 header should be obfuscated by the key");
        let ar = Archive::open(bytes, &KeySpec::KeyString(b"oldkey".to_vec())).unwrap();
        assert_eq!(ar.entries()[0].path(), "Game.dat");
        assert_eq!(ar.read(&ar.entries()[0]).unwrap(), b"GAME");
    }

    #[test]
    fn shift_jis_names_decode() {
        let name = encoding_rs::SHIFT_JIS.encode("画像.png").0.into_owned();
        let ar = Archive::open(build_archive_raw(&[(&name, b"img")], 0x3), &KeySpec::Auto).unwrap();
        assert_eq!(ar.entries()[0].path(), "画像.png");
    }

    #[test]
    fn key_names() {
        assert_eq!(known_key_name(0x14B), Some("Wolf RPG v3.31"));
        assert_eq!(known_key_name(0), None);
        assert_eq!(known_key_name(0x999), None);
    }
}
