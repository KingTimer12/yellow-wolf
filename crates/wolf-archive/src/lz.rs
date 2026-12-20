//! DxLib LZ decoder (`DXArchive::Decode`).

use crate::ArchiveError;

const MIN_COMPRESS: usize = 4;
/// Upper bound for preallocation; sizes come from untrusted data.
const MAX_PREALLOC: usize = 64 << 20;

/// Decodes a DxLib LZ stream (`u32 dest_size, u32 src_size, u8 keycode, data`).
pub(crate) fn lz_decode(src: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    const ERR: ArchiveError = ArchiveError::Corrupt("lz");
    if src.len() < 9 {
        return Err(ERR);
    }
    let dest_size = u32::from_le_bytes([src[0], src[1], src[2], src[3]]) as usize;
    let src_size = u32::from_le_bytes([src[4], src[5], src[6], src[7]]) as usize;
    let keycode = src[8];
    let data = src.get(9..src_size.max(9)).ok_or(ERR)?;
    let byte = |i: usize| data.get(i).copied().ok_or(ERR);

    let mut out = Vec::with_capacity(dest_size.min(MAX_PREALLOC));
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        if b != keycode {
            out.push(b);
            i += 1;
            continue;
        }
        let mut code = byte(i + 1)?;
        i += 2;
        if code == keycode {
            out.push(keycode);
            continue;
        }
        if code > keycode {
            code -= 1;
        }
        let mut len = usize::from(code >> 3);
        if code & 0x4 != 0 {
            len |= usize::from(byte(i)?) << 5;
            i += 1;
        }
        len += MIN_COMPRESS;
        let dist = match code & 0x3 {
            0 => {
                i += 1;
                usize::from(byte(i - 1)?)
            }
            1 => {
                i += 2;
                usize::from(byte(i - 2)?) | usize::from(byte(i - 1)?) << 8
            }
            2 => {
                i += 3;
                usize::from(byte(i - 3)?) | usize::from(byte(i - 2)?) << 8 | usize::from(byte(i - 1)?) << 16
            }
            _ => return Err(ERR),
        } + 1;
        if dist > out.len() || out.len() + len > dest_size {
            return Err(ERR);
        }
        let start = out.len() - dist;
        for k in 0..len {
            let v = out[start + k];
            out.push(v);
        }
    }
    if out.len() != dest_size {
        return Err(ERR);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(dest_size: u32, keycode: u8, body: &[u8]) -> Vec<u8> {
        let mut src = Vec::new();
        src.extend_from_slice(&dest_size.to_le_bytes());
        src.extend_from_slice(&((9 + body.len()) as u32).to_le_bytes());
        src.push(keycode);
        src.extend_from_slice(body);
        src
    }

    #[test]
    fn lz_literals_and_escape() {
        let src = stream(4, 0xAA, &[b'A', b'B', 0xAA, 0xAA, b'C']);
        assert_eq!(lz_decode(&src).unwrap(), vec![b'A', b'B', 0xAA, b'C']);
    }

    #[test]
    fn lz_back_reference_overlapping() {
        // code 0 → len 4, distance byte 1 → distance 2
        let src = stream(6, 0xAA, &[b'A', b'B', 0xAA, 0x00, 0x01]);
        assert_eq!(lz_decode(&src).unwrap(), b"ABABAB");
    }

    #[test]
    fn lz_code_above_keycode_is_decremented() {
        // keycode 0x10, code byte 0x11 → 0x10 → len (0x10>>3)+4 = 6, dist byte 0 → 1
        let src = stream(7, 0x10, &[b'Z', 0x10, 0x11, 0x00]);
        assert_eq!(lz_decode(&src).unwrap(), b"ZZZZZZZ");
    }

    #[test]
    fn lz_huge_declared_size_is_error_not_abort() {
        let src = stream(u32::MAX, 0xAA, b"A");
        assert!(lz_decode(&src).is_err());
    }

    #[test]
    fn lz_bad_distance_is_error() {
        let src = stream(6, 0xAA, &[b'A', 0xAA, 0x00, 0x05]);
        assert!(matches!(lz_decode(&src), Err(ArchiveError::Corrupt(_))));
    }

    #[test]
    fn lz_truncated_is_error() {
        assert!(lz_decode(&[1, 2, 3]).is_err());
        let mut src = stream(6, 0xAA, &[b'A', 0xAA]);
        src.truncate(src.len());
        assert!(lz_decode(&src).is_err());
    }
}
