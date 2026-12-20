use fenriir::rpg::coder::{Cursor, Decoded, FileType};
use fenriir::rpg::database;

use crate::DataError;
use crate::text::decode;

/// Upper bound on autotile slots; real files have 15 (2.x) or 31 (3.x).
const MAX_AUTOTILES: usize = 64;

/// One tileset from `BasicData/TileSetData.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileSet {
    pub name: String,
    pub base_image: String,
    /// Autotile image paths (15 in Wolf 2.x, 31 in 3.x); empty strings for unused slots.
    pub autotiles: Vec<String>,
    /// Tag number per tile.
    pub tags: Vec<u8>,
    /// Passability and drawing flags per tile.
    pub flags: Vec<u32>,
}

impl TileSet {
    /// All tilesets of a `TileSetData.dat`, in id order.
    pub fn list_from_bytes(bytes: &[u8]) -> Result<Vec<Self>, DataError> {
        let decoded = Decoded::load(bytes, FileType::TileSetData, None)?;
        let data = decoded.bytes();
        let mut cursor = decoded.cursor();
        // Same magic as a database `.dat`; decryption strips it.
        if !decoded.was_encrypted() {
            cursor.verify_magic(&database::MAGIC)?;
        }
        let utf8 = cursor.is_utf8();
        let _version = cursor.u8()?;
        let count = cursor.u32()?;
        let mut sets = Vec::new();
        for _ in 0..count {
            sets.push(Self::parse(&mut cursor, data, utf8)?);
        }
        Ok(sets)
    }

    fn parse(cursor: &mut Cursor<'_>, data: &[u8], utf8: bool) -> Result<Self, DataError> {
        let name = decode(cursor.read_str()?, utf8);
        let base_image = decode(cursor.read_str()?, utf8);
        // The slot count differs between versions and is not stored: read strings until the
        // separator byte that precedes the tag list.
        let mut autotiles = Vec::new();
        while autotiles.len() < MAX_AUTOTILES && starts_with_string(&data[cursor.offset()..]) {
            autotiles.push(decode(cursor.read_str()?, utf8));
        }
        let _separator = cursor.u8()?;
        let tags = cursor.read_byte_array()?.to_vec();
        let _separator = cursor.u8()?;
        let flags = cursor.read_int_array()?;
        if tags.len() != flags.len() {
            return Err(DataError::Malformed("tileset tag and flag counts differ"));
        }
        Ok(Self { name, base_image, autotiles, tags, flags })
    }
}

/// Whether `rest` begins with a Wolf string: a `u32` length of at least 1, then that many
/// bytes ending in its only NUL.
fn starts_with_string(rest: &[u8]) -> bool {
    let Some((len, body)) = rest.split_first_chunk::<4>() else { return false };
    let len = u32::from_le_bytes(*len) as usize;
    len >= 1 && body.get(..len).is_some_and(|s| s.iter().position(|&b| b == 0) == Some(len - 1))
}

#[cfg(test)]
mod tests {
    use super::TileSet;

    const MAGIC_SJIS: [u8; 9] = [0x57, 0x00, 0x00, 0x4F, 0x4C, 0x00, 0x46, 0x4D, 0x00];

    fn push_str(out: &mut Vec<u8>, s: &[u8]) {
        out.extend_from_slice(&(s.len() as u32 + 1).to_le_bytes());
        out.extend_from_slice(s);
        out.push(0);
    }

    /// A one-tileset file: leading zero, magic, version byte, count, one record.
    fn file(utf8: bool, name: &[u8], autotiles: usize, tiles: &[(u8, u32)]) -> Vec<u8> {
        let mut magic = MAGIC_SJIS;
        if utf8 {
            magic[5] = 0x55;
        }
        let mut out = vec![0];
        out.extend_from_slice(&magic);
        out.push(0xD3);
        out.extend_from_slice(&1u32.to_le_bytes());
        push_str(&mut out, name);
        push_str(&mut out, b"MapChip/base.png");
        push_str(&mut out, b"MapChip/auto.png");
        for _ in 1..autotiles {
            push_str(&mut out, b"");
        }
        out.push(0xFF);
        out.extend_from_slice(&(tiles.len() as u32).to_le_bytes());
        out.extend(tiles.iter().map(|t| t.0));
        out.push(0xFF);
        out.extend_from_slice(&(tiles.len() as u32).to_le_bytes());
        for t in tiles {
            out.extend_from_slice(&t.1.to_le_bytes());
        }
        out.push(0xCF);
        out
    }

    #[test]
    fn tileset_v3_with_31_autotiles() {
        let sets = TileSet::list_from_bytes(&file(true, "城".as_bytes(), 31, &[(1, 0x10), (2, 0x20)])).unwrap();
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].name, "城");
        assert_eq!(sets[0].base_image, "MapChip/base.png");
        assert_eq!(sets[0].autotiles.len(), 31);
        assert_eq!(sets[0].autotiles[0], "MapChip/auto.png");
        assert_eq!(sets[0].tags, vec![1, 2]);
        assert_eq!(sets[0].flags, vec![0x10, 0x20]);
    }

    #[test]
    fn tileset_v2_with_15_autotiles() {
        // "城" in Shift-JIS.
        let sets = TileSet::list_from_bytes(&file(false, &[0x8F, 0xE9], 15, &[(3, 0x30)])).unwrap();
        assert_eq!(sets[0].name, "城");
        assert_eq!(sets[0].autotiles.len(), 15);
        assert_eq!(sets[0].tags, vec![3]);
    }

    #[test]
    fn tileset_truncated_is_error() {
        let bytes = file(true, b"a", 31, &[(1, 1)]);
        assert!(TileSet::list_from_bytes(&bytes[..bytes.len() - 6]).is_err());
    }
}
