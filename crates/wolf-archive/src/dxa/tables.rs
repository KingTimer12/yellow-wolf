//! Name, file and directory tables of a DXA v8 archive.

use super::header::read_u64;
use crate::ArchiveError;

const ATTR_DIRECTORY: u64 = 0x10;
const FILE_HEAD_SIZE: u64 = 72;
const NONE: u64 = u64::MAX;
const MAX_KEY_STRING: usize = 2048 - 8;
const MAX_DEPTH: usize = 64;

/// A file found while walking the directory tree.
#[derive(Debug, Clone)]
pub(crate) struct RawFile {
    /// Original names from the root down, raw bytes (archive code page).
    pub(crate) components: Vec<Vec<u8>>,
    /// Upper-cased name of the file followed by containing directories (inner first).
    pub(crate) key_suffix: Vec<u8>,
    pub(crate) data_address: u64,
    pub(crate) data_size: u64,
    pub(crate) press_size: u64,
    pub(crate) huff_size: u64,
}

pub(crate) struct Tables<'a> {
    pub(crate) buf: &'a [u8],
    pub(crate) file_table: u64,
    pub(crate) dir_table: u64,
}

struct Name {
    upper: Vec<u8>,
    original: Vec<u8>,
}

fn c_str(b: &[u8]) -> Vec<u8> {
    b.iter().take_while(|&&c| c != 0).copied().collect()
}

impl Tables<'_> {
    fn name(&self, addr: u64) -> Result<Name, ArchiveError> {
        const E: ArchiveError = ArchiveError::Corrupt("name table");
        let a = usize::try_from(addr).map_err(|_| E)?;
        let h = self.buf.get(a..a + 4).ok_or(E)?;
        let pack = usize::from(u16::from_le_bytes([h[0], h[1]]));
        let parity = u16::from_le_bytes([h[2], h[3]]);
        let len = pack * 4;
        let upper = c_str(self.buf.get(a + 4..a + 4 + len).ok_or(E)?);
        let original = c_str(self.buf.get(a + 4 + len..a + 4 + 2 * len).ok_or(E)?);
        let sum = upper.iter().fold(0u16, |s, &b| s.wrapping_add(u16::from(b)));
        if sum != parity || upper.len() != original.len() {
            return Err(E);
        }
        Ok(Name { upper, original })
    }

    fn file_head(&self, offset: u64) -> Result<[u64; 9], ArchiveError> {
        let base = self.file_table.checked_add(offset).ok_or(ArchiveError::Corrupt("file table"))?;
        let mut f = [0u64; 9];
        for (i, v) in f.iter_mut().enumerate() {
            *v = read_u64(self.buf, base + 8 * i as u64)?;
        }
        Ok(f)
    }

    fn dir(&self, offset: u64) -> Result<[u64; 4], ArchiveError> {
        let base = self.dir_table.checked_add(offset).ok_or(ArchiveError::Corrupt("dir table"))?;
        let mut d = [0u64; 4];
        for (i, v) in d.iter_mut().enumerate() {
            *v = read_u64(self.buf, base + 8 * i as u64)?;
        }
        Ok(d)
    }

    /// Walks the tree from the root directory (`DirP + 0`).
    pub(crate) fn walk(&self) -> Result<Vec<RawFile>, ArchiveError> {
        let mut out = Vec::new();
        self.walk_dir(0, &mut Vec::new(), &mut Vec::new(), &mut out)?;
        Ok(out)
    }

    fn walk_dir(
        &self,
        dir_offset: u64,
        path: &mut Vec<Vec<u8>>,
        dir_uppers: &mut Vec<Vec<u8>>,
        out: &mut Vec<RawFile>,
    ) -> Result<(), ArchiveError> {
        if path.len() > MAX_DEPTH {
            return Err(ArchiveError::Corrupt("directory depth"));
        }
        let [_, _, count, first] = self.dir(dir_offset)?;
        if count > self.buf.len() as u64 / FILE_HEAD_SIZE {
            return Err(ArchiveError::Corrupt("directory size"));
        }
        for i in 0..count {
            let f = self.file_head(first + i * FILE_HEAD_SIZE)?;
            let name = self.name(f[0])?;
            if name.original.is_empty() {
                return Err(ArchiveError::Corrupt("empty name"));
            }
            path.push(name.original);
            if f[1] & ATTR_DIRECTORY != 0 {
                dir_uppers.push(name.upper);
                self.walk_dir(f[5], path, dir_uppers, out)?;
                dir_uppers.pop();
            } else {
                let mut key_suffix = name.upper;
                for d in dir_uppers.iter().rev() {
                    key_suffix.extend_from_slice(d);
                }
                key_suffix.truncate(MAX_KEY_STRING);
                out.push(RawFile {
                    components: path.clone(),
                    key_suffix,
                    data_address: f[5],
                    data_size: f[6],
                    press_size: f[7],
                    huff_size: f[8],
                });
            }
            path.pop();
        }
        Ok(())
    }
}

pub(crate) fn is_none(v: u64) -> bool {
    v == NONE
}
