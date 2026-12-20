//! DxLib DXArchive v8 key creation and XOR application.

/// Key string DxLib uses when none (or one shorter than 4 bytes) is given.
pub(crate) const DEFAULT_KEY_STRING: &[u8] = b"DXBDXARC";

/// Builds the 7-byte DXA v8 key from a key string.
pub(crate) fn key_create(src: &[u8]) -> [u8; 7] {
    let src = if src.len() < 4 { DEFAULT_KEY_STRING } else { src };
    let crc = |parity: usize| {
        let mut h = crc32fast::Hasher::new();
        let bytes: Vec<u8> = src.iter().skip(parity).step_by(2).copied().collect();
        h.update(&bytes);
        h.finalize().to_le_bytes()
    };
    let (c0, c1) = (crc(0), crc(1));
    [c0[0], c0[1], c0[2], c0[3], c1[0], c1[1], c1[2]]
}

/// XORs `data` with `key`, as if `data` started at stream position `pos`.
pub(crate) fn key_conv(data: &mut [u8], pos: u64, key: &[u8; 7]) {
    let mut k = (pos % 7) as usize;
    for b in data {
        *b ^= key[k];
        k = if k == 6 { 0 } else { k + 1 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_conv_is_involution_and_positional() {
        let key = key_create(b"abcdefgh");
        let mut d = *b"hello world";
        key_conv(&mut d, 3, &key);
        assert_ne!(&d, b"hello world");
        let mut other = *b"hello world";
        key_conv(&mut other, 4, &key);
        assert_ne!(d, other);
        key_conv(&mut d, 3, &key);
        assert_eq!(&d, b"hello world");
    }

    #[test]
    fn key_create_short_uses_default() {
        assert_eq!(key_create(b"ab"), key_create(DEFAULT_KEY_STRING));
    }
}
