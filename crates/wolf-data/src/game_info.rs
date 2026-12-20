use fenriir::rpg::coder::{Decoded, FileType};
use fenriir::rpg::game_dat::GameDat;

use crate::DataError;
use crate::text::decode;

/// Game-wide settings from `BasicData/Game.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameInfo {
    pub title: String,
    pub font: String,
    pub sub_fonts: [String; 3],
    /// Whether the project's text is UTF-8 (Wolf 3.x) rather than Shift-JIS.
    pub utf8: bool,
    /// Game screen size in pixels.
    pub screen: (u32, u32),
    /// Default hero chip (`CharaChip/...`), empty when the game sets it from events.
    pub hero_graphic: String,
}

const DEFAULT_SCREEN: (u32, u32) = (640, 480);

/// Reads the screen size from Game.dat's word block (u16 LE words 16 and 17, as
/// observed in Wolf 3.x). Falls back to 640x480 when absent or implausible.
fn screen_from_words(words: &[u8]) -> (u32, u32) {
    let word = |i: usize| words.get(i * 2..i * 2 + 2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])));
    match (word(16), word(17)) {
        (Some(w), Some(h)) if (160..=4096).contains(&w) && (120..=4096).contains(&h) => (w, h),
        _ => DEFAULT_SCREEN,
    }
}

impl GameInfo {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DataError> {
        let decoded = Decoded::load(bytes, FileType::GameDat, None)?;
        let mut cursor = decoded.cursor();
        let dat = GameDat::parse(&mut cursor, decoded.was_encrypted())?;
        let utf8 = cursor.is_utf8();
        Ok(Self {
            title: decode(&dat.title, utf8),
            font: decode(&dat.font, utf8),
            sub_fonts: dat.sub_fonts.each_ref().map(|f| decode(f, utf8)),
            utf8,
            screen: screen_from_words(&dat.unknown_word_data),
            hero_graphic: decode(&dat.default_pc_graphic, utf8),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::GameInfo;

    fn words(width: u16, height: u16) -> Vec<u8> {
        let mut w = vec![0u8; 40];
        w[32..34].copy_from_slice(&width.to_le_bytes());
        w[34..36].copy_from_slice(&height.to_le_bytes());
        w
    }

    #[test]
    fn screen_from_words_reads_size() {
        assert_eq!(super::screen_from_words(&words(1280, 720)), (1280, 720));
    }

    #[test]
    fn screen_from_words_falls_back() {
        assert_eq!(super::screen_from_words(&words(1280, 720)[..35]), (640, 480));
        assert_eq!(super::screen_from_words(&words(0, 720)), (640, 480));
        assert_eq!(super::screen_from_words(&words(9000, 720)), (640, 480));
    }

    #[test]
    fn game_info_rejects_garbage() {
        assert!(GameInfo::from_bytes(&[1, 2, 3]).is_err());
    }
}
