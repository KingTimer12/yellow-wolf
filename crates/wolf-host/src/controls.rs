//! Phone-style controls drawn over the game: a joystick, labeled action
//! buttons and a top bar, all translucent. Pointers (fingers, or the mouse on
//! the desktop) are tracked by id so chords and slides behave like on a phone.

use std::collections::HashMap;

use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};
use wolf_runtime::Buttons;

/// Height of a landscape phone screen, in dp; one dp is `canvas height / PHONE_DP_HEIGHT`.
pub const PHONE_DP_HEIGHT: f32 = 412.0;
/// Width over height of a phone screen held sideways.
const PHONE_ASPECT: (u32, u32) = (20, 9);

const STICK_CENTER: (f32, f32) = (88.0, -88.0);
const STICK_RADIUS: f32 = 64.0;
const KNOB_RADIUS: f32 = 28.0;
const DEAD_ZONE: f32 = 0.3;
/// The joystick takes fingers that land in this share of the canvas width, below the top bar.
const STICK_ZONE: f32 = 0.4;
const TOP_BAR: f32 = 64.0;
/// Fingers count as on a button within this many radii of its center.
const HIT_SLOP: f32 = 1.2;

/// What a round button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Press(Buttons),
    Eye,
    Fast,
}

/// Round buttons: role, center in dp (negative = from the right/bottom edge), radius in dp.
const ROUND: [(Role, f32, f32, f32); 6] = [
    (Role::Press(Buttons::CONFIRM), -64.0, -104.0, 34.0),
    (Role::Press(Buttons::CANCEL), -140.0, -56.0, 34.0),
    (Role::Press(Buttons::SHIFT), -140.0, -152.0, 26.0),
    (Role::Press(Buttons::MENU), 36.0, 36.0, 22.0),
    (Role::Eye, -36.0, 36.0, 22.0),
    (Role::Fast, -92.0, 36.0, 22.0),
];

/// Where the game and the controls sit in the canvas the window shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    game: (u32, u32),
    canvas: (u32, u32),
    enabled: bool,
}

impl Layout {
    /// With controls the canvas is the game's height and at least 20:9 wide, the
    /// game centered; without them the canvas is just the game.
    pub fn new(game: (u32, u32), enabled: bool) -> Layout {
        let canvas = if enabled {
            let wide = (game.1 * PHONE_ASPECT.0).div_ceil(PHONE_ASPECT.1);
            (game.0.max(wide), game.1)
        } else {
            game
        };
        Layout { game, canvas, enabled }
    }

    pub fn canvas_size(&self) -> (u32, u32) {
        self.canvas
    }

    /// Where the game frame goes in the canvas.
    pub fn game_origin(&self) -> (u32, u32) {
        ((self.canvas.0 - self.game.0) / 2, (self.canvas.1 - self.game.1) / 2)
    }

    /// Whether controls are drawn over the game.
    pub fn has_controls(&self) -> bool {
        self.enabled
    }

    /// Canvas pixels per dp.
    pub fn dp(&self) -> f32 {
        self.canvas.1 as f32 / PHONE_DP_HEIGHT
    }

    /// Canvas position of a point in dp, negative coordinates counting from the right/bottom.
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let (w, h) = (self.canvas.0 as f32, self.canvas.1 as f32);
        let dp = self.dp();
        (if x < 0.0 { w + x * dp } else { x * dp }, if y < 0.0 { h + y * dp } else { y * dp })
    }

    fn stick(&self) -> (f32, f32, f32) {
        let (x, y) = self.point(STICK_CENTER.0, STICK_CENTER.1);
        (x, y, STICK_RADIUS * self.dp())
    }

    fn round(&self) -> impl Iterator<Item = (Role, f32, f32, f32)> + '_ {
        ROUND.iter().map(|&(role, x, y, r)| {
            let (px, py) = self.point(x, y);
            (role, px, py, r * self.dp())
        })
    }
}

/// What a finger is holding, decided where it landed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grip {
    Stick { x: f32, y: f32 },
    Round(Role),
    /// A touch on the game while the controls are hidden: holds confirm.
    Tap,
    Nothing,
}

/// The on-screen controls and the fingers on them.
#[derive(Debug, Clone)]
pub struct Controls {
    layout: Layout,
    visible: bool,
    pointers: HashMap<u64, Grip>,
    /// The state last drawn, to redraw only on change.
    drawn: Option<(bool, Vec<(u64, Grip)>)>,
}

impl Controls {
    pub fn new(layout: Layout) -> Controls {
        Controls { layout, visible: true, pointers: HashMap::new(), drawn: None }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Whether the controls are shown; when hidden only the eye button is.
    #[cfg(test)]
    pub fn visible(&self) -> bool {
        self.visible
    }

    fn round_at(&self, x: f32, y: f32) -> Option<Role> {
        self.layout
            .round()
            .filter(|&(role, ..)| self.visible || role == Role::Eye)
            .find(|&(_, bx, by, r)| (x - bx).hypot(y - by) <= r * HIT_SLOP)
            .map(|(role, ..)| role)
    }

    /// A finger (or the mouse) went down at canvas position `(x, y)`.
    pub fn down(&mut self, id: u64, x: f32, y: f32) {
        if !self.layout.enabled {
            return;
        }
        let (w, _) = self.layout.canvas;
        let grip = if let Some(role) = self.round_at(x, y) {
            Grip::Round(role)
        } else if !self.visible {
            Grip::Tap
        } else if x < w as f32 * STICK_ZONE && y > TOP_BAR * self.layout.dp() {
            Grip::Stick { x, y }
        } else {
            Grip::Nothing
        };
        self.pointers.insert(id, grip);
    }

    /// A finger moved; only the joystick follows it, buttons stay held.
    pub fn moved(&mut self, id: u64, x: f32, y: f32) {
        if let Some(Grip::Stick { x: sx, y: sy }) = self.pointers.get_mut(&id) {
            (*sx, *sy) = (x, y);
        }
    }

    /// A finger lifted. Lifting off the eye toggles the controls.
    pub fn up(&mut self, id: u64) {
        if self.pointers.remove(&id) == Some(Grip::Round(Role::Eye)) {
            self.visible = !self.visible;
        }
    }

    /// Whether the controls look different since the last call (true the first time).
    pub fn take_changed(&mut self) -> bool {
        let mut grips: Vec<(u64, Grip)> = self.pointers.iter().map(|(&id, &g)| (id, g)).collect();
        grips.sort_by_key(|(id, _)| *id);
        let now = Some((self.visible, grips));
        let changed = self.drawn != now;
        self.drawn = now;
        changed
    }

    /// Lifts every finger, e.g. when the window loses focus.
    pub fn release_all(&mut self) {
        self.pointers.clear();
    }

    /// Buttons held by all fingers together.
    pub fn buttons(&self) -> Buttons {
        self.pointers.values().fold(Buttons::empty(), |acc, grip| {
            acc | match *grip {
                Grip::Stick { x, y } => self.stick_direction(x, y),
                Grip::Round(Role::Press(b)) => b,
                Grip::Tap => Buttons::CONFIRM,
                _ => Buttons::empty(),
            }
        })
    }

    /// Whether fast forward is held.
    pub fn fast(&self) -> bool {
        self.pointers.values().any(|g| *g == Grip::Round(Role::Fast))
    }

    /// Directions for a joystick finger at `(x, y)`: eight 45° sectors outside the dead zone.
    fn stick_direction(&self, x: f32, y: f32) -> Buttons {
        let (cx, cy, r) = self.layout.stick();
        let (dx, dy) = (x - cx, cy - y);
        if dx.hypot(dy) < r * DEAD_ZONE {
            return Buttons::empty();
        }
        let sector = ((dy.atan2(dx).to_degrees() / 45.0).round() as i32).rem_euclid(8);
        const DIRS: [Buttons; 8] = [
            Buttons::RIGHT,
            Buttons::UP.union(Buttons::RIGHT),
            Buttons::UP,
            Buttons::UP.union(Buttons::LEFT),
            Buttons::LEFT,
            Buttons::DOWN.union(Buttons::LEFT),
            Buttons::DOWN,
            Buttons::DOWN.union(Buttons::RIGHT),
        ];
        DIRS[sector as usize]
    }

    /// Knob center: the joystick finger, clamped to the base, or the base center.
    fn knob(&self) -> (f32, f32, bool) {
        let (cx, cy, r) = self.layout.stick();
        let finger = self.pointers.values().find_map(|g| match *g {
            Grip::Stick { x, y } => Some((x, y)),
            _ => None,
        });
        match finger {
            Some((x, y)) => {
                let (dx, dy) = (x - cx, y - cy);
                let k = (r / dx.hypot(dy).max(f32::EPSILON)).min(1.0);
                (cx + dx * k, cy + dy * k, true)
            }
            None => (cx, cy, false),
        }
    }

    /// Draws the controls over the canvas (which already holds the game).
    pub fn draw(&self, canvas: &mut Pixmap) {
        if !self.layout.enabled {
            return;
        }
        let dp = self.layout.dp();
        let held = |role: Role| self.pointers.values().any(|g| *g == Grip::Round(role));
        if self.visible {
            let (cx, cy, r) = self.layout.stick();
            let (kx, ky, active) = self.knob();
            fill(canvas, PathBuilder::from_circle(cx, cy, r), white(0.12));
            ring(canvas, PathBuilder::from_circle(cx, cy, r), white(0.45), 2.0 * dp);
            fill(canvas, PathBuilder::from_circle(kx, ky, KNOB_RADIUS * dp), white(if active { 0.55 } else { 0.35 }));
        }
        for (role, x, y, r) in self.layout.round() {
            if !self.visible && role != Role::Eye {
                continue;
            }
            let pressed = held(role);
            let dim = if self.visible { 1.0 } else { 0.5 };
            fill(canvas, PathBuilder::from_circle(x, y, r), white(if pressed { 0.5 } else { 0.22 } * dim));
            ring(canvas, PathBuilder::from_circle(x, y, r), white(0.6 * dim), 2.0 * dp);
            icon(canvas, role, x, y, r / 30.0, white(0.9 * dim), self.visible);
        }
    }
}

fn white(alpha: f32) -> Color {
    Color::from_rgba(1.0, 1.0, 1.0, alpha.clamp(0.0, 1.0)).unwrap_or(Color::WHITE)
}

fn paint(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    paint
}

fn fill(canvas: &mut Pixmap, path: Option<Path>, color: Color) {
    if let Some(path) = path {
        canvas.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None);
    }
}

fn ring(canvas: &mut Pixmap, path: Option<Path>, color: Color, width: f32) {
    if let Some(path) = path {
        let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        canvas.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
    }
}

/// The button's label as vector strokes, in units of `u` around `(x, y)`.
fn icon(canvas: &mut Pixmap, role: Role, x: f32, y: f32, u: f32, color: Color, visible: bool) {
    let p = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let mut pb = PathBuilder::new();
    let mut solid = PathBuilder::new();
    let move_to = |pb: &mut PathBuilder, dx, dy| {
        let (a, b) = p(dx, dy);
        pb.move_to(a, b);
    };
    let line = |pb: &mut PathBuilder, dx, dy| {
        let (a, b) = p(dx, dy);
        pb.line_to(a, b);
    };
    let cubic = |pb: &mut PathBuilder, c: [(f32, f32); 3]| {
        let [(x1, y1), (x2, y2), (x3, y3)] = c.map(|(dx, dy)| p(dx, dy));
        pb.cubic_to(x1, y1, x2, y2, x3, y3);
    };
    match role {
        Role::Press(b) if b == Buttons::CONFIRM => {
            move_to(&mut pb, -9.0, 12.0);
            line(&mut pb, 0.0, -12.0);
            line(&mut pb, 9.0, 12.0);
            move_to(&mut pb, -5.5, 3.0);
            line(&mut pb, 5.5, 3.0);
        }
        Role::Press(b) if b == Buttons::CANCEL => {
            move_to(&mut pb, -7.0, -12.0);
            line(&mut pb, 1.0, -12.0);
            cubic(&mut pb, [(8.5, -12.0), (8.5, 0.0), (1.0, 0.0)]);
            line(&mut pb, -7.0, 0.0);
            move_to(&mut pb, 2.0, 0.0);
            cubic(&mut pb, [(10.5, 0.0), (10.5, 12.0), (2.0, 12.0)]);
            line(&mut pb, -7.0, 12.0);
            line(&mut pb, -7.0, -12.0);
        }
        Role::Press(b) if b == Buttons::SHIFT => {
            move_to(&mut pb, 0.0, -12.0);
            line(&mut pb, 11.0, 0.0);
            line(&mut pb, 5.0, 0.0);
            line(&mut pb, 5.0, 11.0);
            line(&mut pb, -5.0, 11.0);
            line(&mut pb, -5.0, 0.0);
            line(&mut pb, -11.0, 0.0);
            pb.close();
        }
        Role::Press(_) => {
            for dy in [-7.0, 0.0, 7.0] {
                move_to(&mut pb, -9.0, dy);
                line(&mut pb, 9.0, dy);
            }
        }
        Role::Eye => {
            move_to(&mut pb, -12.0, 0.0);
            cubic(&mut pb, [(-6.0, -10.0), (6.0, -10.0), (12.0, 0.0)]);
            cubic(&mut pb, [(6.0, 10.0), (-6.0, 10.0), (-12.0, 0.0)]);
            if let Some(c) = PathBuilder::from_circle(x, y, 3.5 * u) {
                solid.push_path(&c);
            }
            if !visible {
                move_to(&mut pb, -11.0, -11.0);
                line(&mut pb, 11.0, 11.0);
            }
        }
        Role::Fast => {
            for ox in [-10.0, 0.0] {
                move_to(&mut solid, ox, -8.0);
                line(&mut solid, ox + 10.0, 0.0);
                line(&mut solid, ox, 8.0);
                solid.close();
            }
        }
    }
    ring(canvas, pb.finish(), color, 3.0 * u);
    fill(canvas, solid.finish(), color);
}

#[cfg(test)]
mod tests {
    use tiny_skia::Pixmap;
    use wolf_runtime::Buttons;

    use super::{Controls, Layout};

    fn hd() -> Controls {
        Controls::new(Layout::new((1280, 720), true))
    }

    /// Canvas position of a point given in dp from the left/top (or, when
    /// negative, from the right/bottom) edge.
    fn at(c: &Controls, x: f32, y: f32) -> (f32, f32) {
        let (w, h) = c.layout().canvas_size();
        let dp = c.layout().dp();
        let px = if x < 0.0 { w as f32 + x * dp } else { x * dp };
        let py = if y < 0.0 { h as f32 + y * dp } else { y * dp };
        (px, py)
    }

    #[test]
    fn canvas_is_20_by_9_with_game_centered() {
        let l = Layout::new((1280, 720), true);
        assert_eq!(l.canvas_size(), (1600, 720));
        assert_eq!(l.game_origin(), (160, 0));
        let small = Layout::new((640, 480), true);
        assert_eq!(small.canvas_size(), (1067, 480));
        assert_eq!(small.game_origin(), (213, 0));
        assert!((small.dp() - 480.0 / 412.0).abs() < 1e-4);
    }

    #[test]
    fn disabled_layout_is_just_the_game() {
        let l = Layout::new((640, 480), false);
        assert_eq!(l.canvas_size(), (640, 480));
        assert_eq!(l.game_origin(), (0, 0));
        let mut c = Controls::new(l);
        c.down(1, 10.0, 400.0);
        assert_eq!(c.buttons(), Buttons::empty());
    }

    #[test]
    fn joystick_drag_gives_eight_directions() {
        let mut c = hd();
        let dp = c.layout().dp();
        let (x, y) = at(&c, 88.0, -88.0);
        c.down(1, x, y);
        assert_eq!(c.buttons(), Buttons::empty());
        c.moved(1, x, y - 60.0 * dp);
        assert_eq!(c.buttons(), Buttons::UP);
        c.moved(1, x + 40.0 * dp, y - 40.0 * dp);
        assert_eq!(c.buttons(), Buttons::UP | Buttons::RIGHT);
        c.moved(1, x - 60.0 * dp, y);
        assert_eq!(c.buttons(), Buttons::LEFT);
        c.moved(1, x, y + 60.0 * dp);
        assert_eq!(c.buttons(), Buttons::DOWN);
        c.up(1);
        assert_eq!(c.buttons(), Buttons::empty());
    }

    #[test]
    fn joystick_dead_zone_gives_nothing() {
        let mut c = hd();
        let dp = c.layout().dp();
        let (x, y) = at(&c, 88.0, -88.0);
        c.down(1, x, y);
        c.moved(1, x + 10.0 * dp, y);
        assert_eq!(c.buttons(), Buttons::empty());
    }

    #[test]
    fn joystick_keeps_finger_outside_base() {
        let mut c = hd();
        let (x, y) = at(&c, 88.0, -88.0);
        c.down(1, x, y);
        // Far right, over the action buttons: still the joystick, pointing right.
        let (ax, _) = at(&c, -64.0, -104.0);
        c.moved(1, ax, y);
        assert_eq!(c.buttons(), Buttons::RIGHT);
    }

    #[test]
    fn action_buttons_press() {
        let mut c = hd();
        for (id, (x, y), b) in [
            (1, (-64.0, -104.0), Buttons::CONFIRM),
            (2, (-140.0, -56.0), Buttons::CANCEL),
            (3, (-140.0, -152.0), Buttons::SHIFT),
            (4, (36.0, 36.0), Buttons::MENU),
        ] {
            let (px, py) = at(&c, x, y);
            c.down(id, px, py);
            assert_eq!(c.buttons(), b, "button at {x},{y}");
            c.up(id);
        }
    }

    #[test]
    fn buttons_hold_until_lifted_even_when_slid_off() {
        let mut c = hd();
        let (x, y) = at(&c, -64.0, -104.0);
        c.down(7, x, y);
        c.moved(7, x - 300.0, y - 300.0);
        assert_eq!(c.buttons(), Buttons::CONFIRM);
        c.up(7);
        assert_eq!(c.buttons(), Buttons::empty());
    }

    #[test]
    fn chord_of_two_pointers_combines() {
        let mut c = hd();
        let dp = c.layout().dp();
        let (jx, jy) = at(&c, 88.0, -88.0);
        c.down(1, jx, jy);
        c.moved(1, jx, jy - 60.0 * dp);
        let (ax, ay) = at(&c, -64.0, -104.0);
        c.down(2, ax, ay);
        assert_eq!(c.buttons(), Buttons::UP | Buttons::CONFIRM);
        c.up(1);
        assert_eq!(c.buttons(), Buttons::CONFIRM);
    }

    #[test]
    fn touching_the_game_does_nothing_while_visible() {
        let mut c = hd();
        c.down(1, 800.0, 300.0);
        assert_eq!(c.buttons(), Buttons::empty());
    }

    #[test]
    fn eye_hides_and_tap_then_confirms() {
        let mut c = hd();
        let (ex, ey) = at(&c, -36.0, 36.0);
        c.down(1, ex, ey);
        c.up(1);
        assert!(!c.visible());
        // Hidden: the joystick spot is just a tap on the game.
        let (jx, jy) = at(&c, 88.0, -88.0);
        c.down(2, jx, jy);
        assert_eq!(c.buttons(), Buttons::CONFIRM);
        c.up(2);
        // The eye shows them again without confirming.
        c.down(3, ex, ey);
        assert_eq!(c.buttons(), Buttons::empty());
        c.up(3);
        assert!(c.visible());
    }

    #[test]
    fn fast_forward_while_held() {
        let mut c = hd();
        let (x, y) = at(&c, -92.0, 36.0);
        c.down(1, x, y);
        assert!(c.fast());
        assert_eq!(c.buttons(), Buttons::empty());
        c.up(1);
        assert!(!c.fast());
    }

    #[test]
    fn controls_report_changes_once() {
        let mut c = hd();
        assert!(c.take_changed());
        assert!(!c.take_changed());
        let (x, y) = at(&c, -64.0, -104.0);
        c.down(1, x, y);
        assert!(c.take_changed());
        assert!(!c.take_changed());
    }

    #[test]
    fn release_all_clears() {
        let mut c = hd();
        let (x, y) = at(&c, -64.0, -104.0);
        c.down(1, x, y);
        let (fx, fy) = at(&c, -92.0, 36.0);
        c.down(2, fx, fy);
        c.release_all();
        assert_eq!(c.buttons(), Buttons::empty());
        assert!(!c.fast());
    }

    #[test]
    fn pressed_button_draws_brighter() {
        let mut c = hd();
        let (w, h) = c.layout().canvas_size();
        let (x, y) = at(&c, -64.0, -104.0);
        // Sample off the label, inside the circle.
        let dp = c.layout().dp();
        let (sx, sy) = ((x + 24.0 * dp) as u32, y as u32);
        let luma = |c: &Controls| {
            let mut canvas = Pixmap::new(w, h).expect("pixmap");
            c.draw(&mut canvas);
            let p = canvas.pixel(sx, sy).expect("in canvas");
            u32::from(p.red()) + u32::from(p.green()) + u32::from(p.blue())
        };
        let idle = luma(&c);
        c.down(1, x, y);
        assert!(luma(&c) > idle);
        assert!(idle > 0, "idle buttons are drawn");
    }
}
