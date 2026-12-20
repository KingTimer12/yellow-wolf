//! The 64-byte DXA v8 header.

use crate::ArchiveError;

pub(crate) const HEADER_SIZE: usize = 64;
pub(crate) const FLAG_NO_KEY: u32 = 0x1;
pub(crate) const FLAG_NO_HEAD_PRESS: u32 = 0x2;

#[derive(Debug, Clone)]
pub(crate) struct Header {
    pub(crate) head_size: u32,
    pub(crate) data_start: u64,
    pub(crate) name_table_start: u64,
    pub(crate) file_table_start: u64,
    pub(crate) dir_table_start: u64,
    pub(crate) char_code: u32,
    pub(crate) flags: u32,
    pub(crate) huffman_kb: u8,
    pub(crate) reserve: [u8; 15],
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

impl Header {
    /// Checks magic and version; returns `NotDxa` for anything else.
    pub(crate) fn check_magic(bytes: &[u8]) -> Result<(), ArchiveError> {
        if bytes.len() < 4 || &bytes[0..2] != b"DX" {
            return Err(ArchiveError::NotDxa);
        }
        let version = u16::from_le_bytes([bytes[2], bytes[3]]);
        if version != 8 {
            return Err(ArchiveError::UnsupportedVersion(version));
        }
        if bytes.len() < HEADER_SIZE {
            return Err(ArchiveError::Corrupt("header"));
        }
        Ok(())
    }

    pub(crate) fn parse(b: &[u8; HEADER_SIZE]) -> Header {
        let mut reserve = [0u8; 15];
        reserve.copy_from_slice(&b[49..64]);
        Header {
            head_size: u32_at(b, 4),
            data_start: u64_at(b, 8),
            name_table_start: u64_at(b, 16),
            file_table_start: u64_at(b, 24),
            dir_table_start: u64_at(b, 32),
            char_code: u32_at(b, 40),
            flags: u32_at(b, 44),
            huffman_kb: b[48],
            reserve,
        }
    }

    pub(crate) fn crypt_version(&self) -> u16 {
        (self.flags >> 16) as u16
    }
}

pub(crate) fn read_u64(b: &[u8], o: u64) -> Result<u64, ArchiveError> {
    let o = usize::try_from(o).map_err(|_| ArchiveError::Corrupt("offset"))?;
    let s = b.get(o..o.checked_add(8).ok_or(ArchiveError::Corrupt("offset"))?);
    s.map(|s| u64_at(s, 0)).ok_or(ArchiveError::Corrupt("table offset"))
}
