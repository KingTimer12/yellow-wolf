use crate::Dir;

/// Ticks each walking frame is shown.
const WALK_FRAME_TICKS: u32 = 8;
/// Sheet columns while walking: left foot, standing, right foot, standing.
const WALK_CYCLE: [u32; 4] = [0, 1, 2, 1];
/// Tiles are crossed in this many ticks.
const STEP_TICKS: u32 = 8;

/// The hero: grid position, facing and the step in progress.
#[derive(Debug, Clone)]
pub struct Player {
    x: i32,
    y: i32,
    dir: Dir,
    tile: i32,
    /// Pixels still to cover toward `(x, y)`; 0 when standing.
    remaining: i32,
    walk_ticks: u32,
}

impl Player {
    pub fn new(x: i32, y: i32, tile: u32) -> Player {
        Player { x, y, dir: Dir::Down, tile: tile as i32, remaining: 0, walk_ticks: 0 }
    }

    /// Advances one tick. A new step starts only when standing; `blocked(x, y)` says
    /// whether a tile can be entered.
    pub fn update(&mut self, input: Option<Dir>, blocked: impl Fn(i32, i32) -> bool) {
        if self.remaining == 0
            && let Some(dir) = input
        {
            self.dir = dir;
            let (dx, dy) = dir.delta();
            if !blocked(self.x + dx, self.y + dy) {
                self.x += dx;
                self.y += dy;
                self.remaining = self.tile;
            }
        }
        if self.remaining > 0 {
            self.remaining = (self.remaining - self.speed()).max(0);
            self.walk_ticks += 1;
        } else if input.is_none() {
            self.walk_ticks = 0;
        }
    }

    fn speed(&self) -> i32 {
        (self.tile / STEP_TICKS as i32).max(1)
    }

    /// The tile the hero stands on, or is stepping into.
    pub fn tile(&self) -> (i32, i32) {
        (self.x, self.y)
    }

    pub fn dir(&self) -> Dir {
        self.dir
    }

    #[cfg(test)]
    pub fn moving(&self) -> bool {
        self.remaining > 0
    }

    /// Top-left of the hero's tile in map pixels, including the step in progress.
    pub fn pixel_pos(&self) -> (i32, i32) {
        let (dx, dy) = self.dir.delta();
        (self.x * self.tile - dx * self.remaining, self.y * self.tile - dy * self.remaining)
    }

    /// Sheet column to draw.
    pub fn frame(&self) -> u32 {
        if self.walk_ticks == 0 {
            return 1;
        }
        WALK_CYCLE[(self.walk_ticks / WALK_FRAME_TICKS) as usize % WALK_CYCLE.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::Player;
    use crate::Dir;

    /// 3x1 open map with tile 32; blocked cells listed.
    fn open(blocked: &'static [(i32, i32)]) -> impl Fn(i32, i32) -> bool {
        move |x, y| !(0..3).contains(&x) || y != 0 || blocked.contains(&(x, y))
    }

    #[test]
    fn steps_one_tile_in_eight_ticks() {
        let mut p = Player::new(0, 0, 32);
        p.update(Some(Dir::Right), open(&[]));
        assert_eq!(p.tile(), (1, 0));
        assert!(p.moving());
        for _ in 0..7 {
            p.update(None, open(&[]));
        }
        assert!(!p.moving());
        assert_eq!(p.pixel_pos(), (32, 0));
    }

    #[test]
    fn mid_step_position_is_between_tiles() {
        let mut p = Player::new(0, 0, 32);
        p.update(Some(Dir::Right), open(&[]));
        assert_eq!(p.pixel_pos(), (4, 0));
    }

    #[test]
    fn blocked_turns_without_moving() {
        let mut p = Player::new(0, 0, 32);
        p.update(Some(Dir::Left), open(&[]));
        assert_eq!((p.tile(), p.dir(), p.moving()), ((0, 0), Dir::Left, false));
        p.update(Some(Dir::Right), open(&[(1, 0)]));
        assert_eq!((p.tile(), p.dir(), p.moving()), ((0, 0), Dir::Right, false));
    }

    #[test]
    fn standing_uses_middle_frame() {
        let p = Player::new(0, 0, 32);
        assert_eq!(p.frame(), 1);
    }
}
