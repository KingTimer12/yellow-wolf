use crate::Dir;

/// Frame layout of a character sheet (`CharaChip/*.png`).
///
/// Wolf sheets are 3 frames x 4 directions, or 6 x 4 for 8 directions (diagonals in
/// the right half). Characters are never wider than tall, so a 3x4 split giving wide
/// frames means the sheet is 6x4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharSheet {
    frame_w: u32,
    frame_h: u32,
    eight_dir: bool,
}

impl CharSheet {
    pub fn new(width: u32, height: u32) -> CharSheet {
        let (w, h) = (width / 3, height / 4);
        if w > h {
            CharSheet { frame_w: width / 6, frame_h: h, eight_dir: true }
        } else {
            CharSheet { frame_w: w, frame_h: h, eight_dir: false }
        }
    }

    pub fn eight_dir(&self) -> bool {
        self.eight_dir
    }

    pub fn frame_size(&self) -> (u32, u32) {
        (self.frame_w, self.frame_h)
    }

    /// Source rectangle `(x, y, w, h)` of animation `frame` (0..3) facing `dir`.
    pub fn frame_rect(&self, dir: Dir, frame: u32) -> (u32, u32, u32, u32) {
        (frame.min(2) * self.frame_w, dir as u32 * self.frame_h, self.frame_w, self.frame_h)
    }
}

#[cfg(test)]
mod tests {
    use super::CharSheet;
    use crate::Dir;

    #[test]
    fn wide_frames_mean_eight_directions() {
        let sheet = CharSheet::new(288, 256);
        assert!(sheet.eight_dir());
        assert_eq!(sheet.frame_size(), (48, 64));
        assert_eq!(sheet.frame_rect(Dir::Right, 2), (96, 128, 48, 64));
    }

    #[test]
    fn square_frames_mean_four_directions() {
        let sheet = CharSheet::new(96, 128);
        assert!(!sheet.eight_dir());
        assert_eq!(sheet.frame_size(), (32, 32));
        assert_eq!(sheet.frame_rect(Dir::Up, 1), (32, 96, 32, 32));
    }
}
