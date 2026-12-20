//! DxLib DXArchive version 8 reader.

mod header;
mod tables;

use crate::ArchiveError;
use crate::cipher::Cipher;
use crate::huffman::huffman_decode;
use crate::key::{DEFAULT_KEY_STRING, key_create};
use crate::lz::lz_decode;
use header::{FLAG_NO_HEAD_PRESS, FLAG_NO_KEY, HEADER_SIZE, Header};
use tables::{RawFile, Tables, is_none};

use crate::rng::XorShift32;
use crate::wolf::aes::WolfAes;
use crate::wolf::crypt::{WolfTable, crypt_addresses};
use crate::wolf::{KNOWN_KEYS, is_new_crypt, is_v35};

/// Undoes the whole-file Wolf v3.31+ layers (port of the `g_newCrypt` branch of
/// UberWolf's `DXArchive::DecodeArchive`), leaving data that the Wolf stream
/// table decrypts like a DX key would. Unlike UberWolf, small files are not skipped.
fn new_crypt_predecode(bytes: &mut [u8], head: &mut [u8; HEADER_SIZE], cv: u16, key_string: &[u8]) -> Result<Header, ArchiveError> {
    crypt_addresses(head, cv);
    bytes[..HEADER_SIZE].copy_from_slice(head);
    let header = Header::parse(head);
    let mut pwd = [0u8; 15];
    pwd.copy_from_slice(&head[49..64]);
    let size = bytes.len();
    if size >= 2 * HEADER_SIZE {
        WolfTable::new(cv, &pwd, key_string, true, None).xor(&mut bytes[HEADER_SIZE..size - HEADER_SIZE], HEADER_SIZE as u64);
    }
    let mut aes = WolfAes::new(&pwd, cv, [0; 4]);
    let body = size - HEADER_SIZE;
    let mut body_size = 0x400usize;
    if is_v35(cv) {
        let mut seed = u32::from(pwd[2]) * u32::from(pwd[4]) + u32::from(pwd[12]);
        if seed == 0 {
            seed = 1;
        }
        let mut xs = XorShift32::new(seed);
        xs.next();
        if size >= (xs.next() % 500 + 800) as usize {
            xs.next();
        }
        body_size = body;
        if body_size >= (xs.next() % 500 + 800) as usize {
            body_size = (xs.next() % 500 + 800) as usize;
        }
    }
    aes.ctr_apply(&mut bytes[HEADER_SIZE..HEADER_SIZE + body_size.min(body)]);
    let fnts = usize::try_from(header.name_table_start).map_err(|_| ArchiveError::WrongKey)?;
    let tail = bytes.get_mut(fnts..).ok_or(ArchiveError::WrongKey)?;
    aes.ctr_apply(tail);
    Ok(header)
}

const MAX_KEY_STRING: usize = 63;

/// Which key to use when opening an archive.
#[derive(Debug, Clone)]
pub enum KeySpec {
    /// Detect from the archive's crypt version and the built-in key table.
    Auto,
    /// Use this key string.
    KeyString(Vec<u8>),
}

/// A file stored in an archive.
#[derive(Debug, Clone)]
pub struct Entry {
    path: String,
    file_key: Option<[u8; 7]>,
    data_address: u64,
    data_size: u64,
    press_size: u64,
    huff_size: u64,
}

impl Entry {
    /// Path inside the archive, `/`-separated, original case.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Uncompressed size in bytes.
    pub fn size(&self) -> u64 {
        self.data_size
    }
}

/// An opened DXA v8 archive held in memory.
pub struct Archive {
    bytes: Vec<u8>,
    header: Header,
    cipher: Cipher,
    entries: Vec<Entry>,
}

fn decode_name(raw: &[u8], char_code: u32) -> String {
    if char_code == 65001 {
        String::from_utf8_lossy(raw).into_owned()
    } else {
        encoding_rs::SHIFT_JIS.decode_without_bom_handling(raw).0.into_owned()
    }
}

fn slice(bytes: &[u8], start: u64, len: u64) -> Result<&[u8], ArchiveError> {
    const E: ArchiveError = ArchiveError::Corrupt("data out of range");
    let s = usize::try_from(start).map_err(|_| E)?;
    let l = usize::try_from(len).map_err(|_| E)?;
    bytes.get(s..s.checked_add(l).ok_or(E)?).ok_or(E)
}

impl Archive {
    /// Opens an archive from its bytes.
    pub fn open(mut bytes: Vec<u8>, key: &KeySpec) -> Result<Archive, ArchiveError> {
        Header::check_magic(&bytes)?;
        let mut head = [0u8; HEADER_SIZE];
        head.copy_from_slice(&bytes[..HEADER_SIZE]);
        let cv = Header::parse(&head).crypt_version();
        if cv == 0x64 || cv == 0xC8 || cv >= 1000 {
            return Err(ArchiveError::UnsupportedCrypt { crypt_version: cv });
        }
        let candidates = Self::key_candidates(cv, key)?;

        if is_new_crypt(cv) {
            let k = candidates.into_iter().next().ok_or(ArchiveError::UnsupportedCrypt { crypt_version: cv })?;
            let header = new_crypt_predecode(&mut bytes, &mut head, cv, &k)?;
            let mut pwd = [0u8; 15];
            pwd.copy_from_slice(&head[49..64]);
            let cipher = Cipher::Wolf(Box::new(WolfTable::new(cv, &pwd, &k, false, None)));
            return match Self::read_tables(&bytes, &header, &cipher, &k) {
                Ok(entries) => Ok(Archive { bytes, header, cipher, entries }),
                Err(ArchiveError::Corrupt(_)) => Err(ArchiveError::WrongKey),
                Err(e) => Err(e),
            };
        }

        let header = Header::parse(&head);
        if header.flags & FLAG_NO_KEY != 0 {
            let entries = Self::read_tables(&bytes, &header, &Cipher::None, &[])?;
            return Ok(Archive { bytes, header, cipher: Cipher::None, entries });
        }
        for k in candidates {
            let cipher = Cipher::dx(&k);
            match Self::read_tables(&bytes, &header, &cipher, &k) {
                Ok(entries) => return Ok(Archive { bytes, header, cipher, entries }),
                Err(ArchiveError::Corrupt(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Err(ArchiveError::WrongKey)
    }

    /// Key strings to try, truncated to the DxLib maximum.
    fn key_candidates(cv: u16, key: &KeySpec) -> Result<Vec<Vec<u8>>, ArchiveError> {
        let list: Vec<Vec<u8>> = match key {
            KeySpec::KeyString(k) => vec![k.clone()],
            KeySpec::Auto if cv == 0 => KNOWN_KEYS
                .iter()
                .filter(|k| k.crypt_version == 0)
                .map(|k| k.key_string.to_vec())
                .chain([DEFAULT_KEY_STRING.to_vec()])
                .collect(),
            KeySpec::Auto => {
                let v: Vec<Vec<u8>> =
                    KNOWN_KEYS.iter().filter(|k| k.crypt_version == cv).map(|k| k.key_string.to_vec()).collect();
                if v.is_empty() {
                    return Err(ArchiveError::UnsupportedCrypt { crypt_version: cv });
                }
                v
            }
        };
        Ok(list.into_iter().map(|mut k| {
            k.truncate(MAX_KEY_STRING);
            k
        }).collect())
    }

    fn read_tables(bytes: &[u8], header: &Header, cipher: &Cipher, key_string: &[u8]) -> Result<Vec<Entry>, ArchiveError> {
        let start = header.name_table_start;
        let table_bytes = if header.flags & FLAG_NO_HEAD_PRESS != 0 {
            let mut t = slice(bytes, start, u64::from(header.head_size))?.to_vec();
            cipher.apply(&mut t, 0, None);
            t
        } else {
            let len = (bytes.len() as u64).checked_sub(start).ok_or(ArchiveError::Corrupt("tables"))?;
            let mut t = slice(bytes, start, len)?.to_vec();
            cipher.apply(&mut t, 0, None);
            lz_decode(&huffman_decode(&t)?)?
        };
        if table_bytes.len() != header.head_size as usize {
            return Err(ArchiveError::Corrupt("table size"));
        }
        let tables = Tables { buf: &table_bytes, file_table: header.file_table_start, dir_table: header.dir_table_start };
        let raw = tables.walk()?;
        Ok(raw.into_iter().map(|f| Self::entry(f, header, cipher, key_string)).collect())
    }

    fn entry(f: RawFile, header: &Header, cipher: &Cipher, key_string: &[u8]) -> Entry {
        let path = f.components.iter().map(|c| decode_name(c, header.char_code)).collect::<Vec<_>>().join("/");
        let file_key = cipher.uses_file_keys().then(|| {
            let mut s = key_string.to_vec();
            s.extend_from_slice(&f.key_suffix);
            key_create(&s)
        });
        Entry {
            path,
            file_key,
            data_address: f.data_address,
            data_size: f.data_size,
            press_size: f.press_size,
            huff_size: f.huff_size,
        }
    }

    /// Files in the archive, in tree order (directories excluded).
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Crypt version stored in the high 16 bits of the header flags.
    pub fn crypt_version(&self) -> u16 {
        self.header.crypt_version()
    }

    /// Reads and decrypts `len` bytes of an entry's stored data starting at `offset`.
    fn stored(&self, e: &Entry, offset: u64, len: u64) -> Result<Vec<u8>, ArchiveError> {
        let start = self
            .header
            .data_start
            .checked_add(e.data_address)
            .and_then(|s| s.checked_add(offset))
            .ok_or(ArchiveError::Corrupt("data out of range"))?;
        let mut v = slice(&self.bytes, start, len)?.to_vec();
        self.cipher.apply(&mut v, e.data_size.wrapping_add(offset), e.file_key.as_ref());
        Ok(v)
    }

    /// Huffman-decodes `huff_size` bytes into `total` bytes, handling the
    /// partial (head/tail only) mode.
    fn huffman_part(&self, e: &Entry, total: u64) -> Result<Vec<u8>, ArchiveError> {
        let dec = huffman_decode(&self.stored(e, 0, e.huff_size)?)?;
        let kb = u64::from(self.header.huffman_kb) * 1024;
        if self.header.huffman_kb == 0xFF || total <= kb * 2 {
            return Ok(dec);
        }
        let k = kb as usize;
        let t = usize::try_from(total).map_err(|_| ArchiveError::Corrupt("size"))?;
        if dec.len() < 2 * k {
            return Err(ArchiveError::Corrupt("huffman part"));
        }
        let mut out = vec![0u8; t];
        out[..k].copy_from_slice(&dec[..k]);
        out[t - k..].copy_from_slice(&dec[k..2 * k]);
        let middle = self.stored(e, e.huff_size, total - 2 * kb)?;
        out[k..t - k].copy_from_slice(&middle);
        Ok(out)
    }

    /// Reads and fully decodes an entry.
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>, ArchiveError> {
        if e.data_size == 0 {
            return Ok(Vec::new());
        }
        let out = match (is_none(e.press_size), is_none(e.huff_size)) {
            (false, false) => lz_decode(&self.huffman_part(e, e.press_size)?)?,
            (false, true) => lz_decode(&self.stored(e, 0, e.press_size)?)?,
            (true, false) => self.huffman_part(e, e.data_size)?,
            (true, true) => self.stored(e, 0, e.data_size)?,
        };
        if out.len() as u64 != e.data_size {
            return Err(ArchiveError::Corrupt("size mismatch"));
        }
        Ok(out)
    }
}

#[cfg(test)]
pub(crate) mod test_builder;

#[cfg(test)]
mod tests {
    use super::test_builder::build_archive;
    use super::*;

    #[test]
    fn reads_plain_archive_with_subdir() {
        let a = build_archive(&[("Game.dat", b"GAME"), ("Map/A.mps", b"MAPA")], 0x1 | 0x2, None);
        let ar = Archive::open(a, &KeySpec::Auto).unwrap();
        let paths: Vec<_> = ar.entries().iter().map(|e| e.path().to_owned()).collect();
        assert_eq!(paths, ["Game.dat", "Map/A.mps"]);
        assert_eq!(ar.read(&ar.entries()[1]).unwrap(), b"MAPA");
        assert_eq!(ar.entries()[0].size(), 4);
    }

    #[test]
    fn reads_dx_keyed_archive() {
        let a = build_archive(&[("x.txt", b"secret"), ("D/y.txt", b"other")], 0x2, Some(b"mykey123"));
        let ar = Archive::open(a, &KeySpec::KeyString(b"mykey123".to_vec())).unwrap();
        assert_eq!(ar.read(&ar.entries()[0]).unwrap(), b"secret");
        assert_eq!(ar.read(&ar.entries()[1]).unwrap(), b"other");
    }

    #[test]
    fn wrong_key_is_error() {
        let a = build_archive(&[("x.txt", b"secret")], 0x2, Some(b"mykey123"));
        assert!(matches!(
            Archive::open(a, &KeySpec::KeyString(b"other!!!".to_vec())),
            Err(ArchiveError::WrongKey)
        ));
    }

    #[test]
    fn auto_key_uses_default_key_string() {
        let a = build_archive(&[("x.txt", b"secret")], 0x2, Some(crate::key::DEFAULT_KEY_STRING));
        let ar = Archive::open(a, &KeySpec::Auto).unwrap();
        assert_eq!(ar.read(&ar.entries()[0]).unwrap(), b"secret");
    }

    #[test]
    fn no_head_press_tables_read_from_name_table_start() {
        // Data section is non-empty, so reading tables from offset 64 would fail.
        let big = vec![7u8; 300];
        let a = build_archive(&[("big.bin", &big)], 0x1 | 0x2, None);
        let ar = Archive::open(a, &KeySpec::Auto).unwrap();
        assert_eq!(ar.read(&ar.entries()[0]).unwrap(), big);
    }

    #[test]
    fn truncated_archive_is_corrupt_not_panic() {
        let mut a = build_archive(&[("x.txt", b"secret")], 0x3, None);
        a.truncate(a.len() - 10);
        assert!(Archive::open(a, &KeySpec::Auto).is_err());
    }

    #[test]
    fn data_out_of_range_is_corrupt() {
        let mut a = build_archive(&[("x.txt", b"secret")], 0x3, None);
        // data_start pointing past the end
        a[8..16].copy_from_slice(&(1u64 << 40).to_le_bytes());
        let r = Archive::open(a, &KeySpec::Auto).and_then(|ar| ar.read(&ar.entries()[0]));
        assert!(r.is_err());
    }

    #[test]
    fn not_dxa() {
        assert!(matches!(
            Archive::open(b"PK\x03\x04".to_vec(), &KeySpec::Auto),
            Err(ArchiveError::NotDxa)
        ));
    }

    #[test]
    fn pro_and_chacha_crypt_unsupported() {
        for cv in [1000u32, 1010, 0x64, 0xC8] {
            let mut a = build_archive(&[("x.txt", b"secret")], 0x3, None);
            a[44..48].copy_from_slice(&(0x3 | (cv << 16)).to_le_bytes());
            assert!(matches!(
                Archive::open(a, &KeySpec::Auto),
                Err(ArchiveError::UnsupportedCrypt { crypt_version }) if u32::from(crypt_version) == cv
            ));
        }
    }

    #[test]
    fn unknown_crypt_version_without_key_unsupported() {
        let mut a = build_archive(&[("x.txt", b"secret")], 0x2, Some(b"mykey123"));
        a[44..48].copy_from_slice(&(0x2u32 | (0x200 << 16)).to_le_bytes());
        assert!(matches!(Archive::open(a, &KeySpec::Auto), Err(ArchiveError::UnsupportedCrypt { .. })));
    }

    #[test]
    fn shift_jis_names_decode() {
        let name = encoding_rs::SHIFT_JIS.encode("画像.png").0.into_owned();
        let a = super::test_builder::build_archive_raw(&[(&name, b"x")], 0x3, None);
        let ar = Archive::open(a, &KeySpec::Auto).unwrap();
        assert_eq!(ar.entries()[0].path(), "画像.png");
    }
}
