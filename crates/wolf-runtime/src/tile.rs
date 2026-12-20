/// A decoded map cell value.
///
/// Values below 100000 are chips of the tileset's base image. From 100000 up the value
/// is `(slot + 1) * 100000 + pattern`: slot 0 is the empty tile, slot `k` is the tileset's
/// `k`-th autotile, and the pattern's four decimal digits pick, for the top-left,
/// top-right, bottom-left and bottom-right quarters, one of the autotile's 5 blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    Empty,
    Base(u32),
    Auto { slot: u32, quarters: [u8; 4] },
}

const AUTO_BASE: u32 = 100_000;
const BLOCKS: u32 = 5;

impl Tile {
    /// Decodes `value` for a tileset with `autotile_count` autotiles. Anything that does
    /// not name an existing autotile and valid blocks is [`Tile::Empty`].
    pub fn decode(value: u32, autotile_count: usize) -> Tile {
        if value < AUTO_BASE {
            return Tile::Base(value);
        }
        let slot = value / AUTO_BASE - 1;
        let pattern = value % AUTO_BASE;
        if slot == 0 || usize::try_from(slot).map_or(true, |s| s > autotile_count) || pattern >= 10_000 {
            return Tile::Empty;
        }
        let digit = |place: u32| pattern / place % 10;
        let digits = [digit(1000), digit(100), digit(10), digit(1)];
        if digits.iter().any(|&d| d >= BLOCKS) {
            return Tile::Empty;
        }
        Tile::Auto { slot, quarters: digits.map(|d| d as u8) }
    }
}

#[cfg(test)]
mod tests {
    use super::Tile;

    #[test]
    fn base_chip() {
        assert_eq!(Tile::decode(5, 4), Tile::Base(5));
    }

    #[test]
    fn slot_zero_is_empty() {
        assert_eq!(Tile::decode(100_000, 4), Tile::Empty);
        assert_eq!(Tile::decode(104_444, 4), Tile::Empty);
    }

    #[test]
    fn autotile_quarters() {
        assert_eq!(Tile::decode(203_120, 4), Tile::Auto { slot: 1, quarters: [3, 1, 2, 0] });
    }

    #[test]
    fn garbage_is_empty() {
        assert_eq!(Tile::decode(223_104_444, 4), Tile::Empty);
        assert_eq!(Tile::decode(600_000, 4), Tile::Empty);
        assert_eq!(Tile::decode(200_005, 4), Tile::Empty);
    }
}
