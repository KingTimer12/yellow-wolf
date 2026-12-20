bitflags::bitflags! {
    /// Abstract buttons the game reads, whatever produced them (keyboard, gamepad, touch).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Buttons: u16 {
        const UP = 1 << 0;
        const DOWN = 1 << 1;
        const LEFT = 1 << 2;
        const RIGHT = 1 << 3;
        const CONFIRM = 1 << 4;
        const CANCEL = 1 << 5;
        const MENU = 1 << 6;
        const SHIFT = 1 << 7;
    }
}

/// A facing direction. The discriminant is the row in a character sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Dir {
    #[default]
    Down = 0,
    Left = 1,
    Right = 2,
    Up = 3,
}

impl Dir {
    /// Tile offset of one step in this direction.
    pub fn delta(self) -> (i32, i32) {
        match self {
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
            Dir::Up => (0, -1),
        }
    }
}

impl Buttons {
    /// The held direction; vertical wins when two are held.
    pub fn direction(self) -> Option<Dir> {
        [(Buttons::UP, Dir::Up), (Buttons::DOWN, Dir::Down), (Buttons::LEFT, Dir::Left), (Buttons::RIGHT, Dir::Right)]
            .into_iter()
            .find_map(|(b, d)| self.contains(b).then_some(d))
    }
}

#[cfg(test)]
mod tests {
    use super::{Buttons, Dir};

    #[test]
    fn single_direction() {
        assert_eq!(Buttons::LEFT.direction(), Some(Dir::Left));
        assert_eq!(Buttons::CONFIRM.direction(), None);
    }

    #[test]
    fn vertical_wins_over_horizontal() {
        assert_eq!((Buttons::UP | Buttons::LEFT).direction(), Some(Dir::Up));
        assert_eq!((Buttons::DOWN | Buttons::RIGHT).direction(), Some(Dir::Down));
    }
}
