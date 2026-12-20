//! Text decoding. Wolf 3.x stores UTF-8, Wolf 2.x Shift-JIS; the file's magic says which.

/// Decode a Wolf string. Invalid sequences become U+FFFD instead of failing.
pub fn decode(bytes: &[u8], utf8: bool) -> String {
    let encoding = if utf8 { encoding_rs::UTF_8 } else { encoding_rs::SHIFT_JIS };
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn decode_shift_jis() {
        assert_eq!(decode(&[0x82, 0xA0], false), "あ");
    }

    #[test]
    fn decode_utf8() {
        assert_eq!(decode("あ".as_bytes(), true), "あ");
    }
}
