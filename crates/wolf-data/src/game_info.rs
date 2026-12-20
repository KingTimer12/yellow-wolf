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
        })
    }
}

#[cfg(test)]
mod tests {
    use super::GameInfo;

    #[test]
    fn game_info_rejects_garbage() {
        assert!(GameInfo::from_bytes(&[1, 2, 3]).is_err());
    }
}
