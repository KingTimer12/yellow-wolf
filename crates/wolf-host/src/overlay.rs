use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};
use wolf_runtime::Buttons;

/// Round buttons: which, center as fractions of the right panel (x of panel width,
/// y of height), radius as a fraction of panel width, and color.
const ROUND: [(Buttons, f32, f32, f32, [u8; 3]); 4] = [
    (Buttons::CONFIRM, 0.70, 0.58, 0.14, [70, 170, 90]),
    (Buttons::CANCEL, 0.36, 0.74, 0.14, [190, 70, 70]),
    (Buttons::MENU, 0.30, 0.18, 0.09, [70, 110, 190]),
    (Buttons::SHIFT, 0.70, 0.18, 0.09, [190, 160, 60]),
];
/// D-pad center (fractions of the left panel) and arm length (fraction of panel width).
const DPAD: (f32, f32, f32) = (0.5, 0.62, 0.26);
const PANEL_BG: [u8; 3] = [24, 24, 28];

/// The virtual gamepad: a D-pad panel left of the game and a button panel right of it,
/// drawn into the same canvas the game is presented in. Coordinates are canvas pixels.
#[derive(Debug, Clone)]
pub struct Overlay {
    game: (u32, u32),
    panel: u32,
}

impl Overlay {
    /// `enabled = false` gives a canvas that is just the game, with no buttons.
    pub fn new(game: (u32, u32), enabled: bool) -> Overlay {
        Overlay { game, panel: if enabled { game.1 / 2 } else { 0 } }
    }

    pub fn canvas_size(&self) -> (u32, u32) {
        (self.game.0 + 2 * self.panel, self.game.1)
    }

    /// Where the game frame goes in the canvas.
    pub fn game_origin(&self) -> (u32, u32) {
        (self.panel, 0)
    }

    /// D-pad center and arm length.
    pub fn dpad(&self) -> (f32, f32, f32) {
        let p = self.panel as f32;
        (DPAD.0 * p, DPAD.1 * self.game.1 as f32, DPAD.2 * p)
    }

    /// Center and radius of a round button.
    pub fn button(&self, which: Buttons) -> Option<(f32, f32, f32)> {
        if self.panel == 0 {
            return None;
        }
        let p = self.panel as f32;
        let x0 = (self.panel + self.game.0) as f32;
        ROUND.iter().find(|r| r.0 == which).map(|&(_, fx, fy, fr, _)| (x0 + fx * p, fy * self.game.1 as f32, fr * p))
    }

    /// Buttons pressed by a touch at `(x, y)`.
    pub fn hit(&self, x: f32, y: f32) -> Buttons {
        if self.panel == 0 {
            return Buttons::empty();
        }
        let (cx, cy, arm) = self.dpad();
        let (dx, dy) = (x - cx, y - cy);
        let dist = dx.hypot(dy);
        if dist > arm * 0.25 && dist <= arm * 1.6 {
            let mut b = Buttons::empty();
            b.set(Buttons::RIGHT, dx > 0.4 * dist);
            b.set(Buttons::LEFT, dx < -0.4 * dist);
            b.set(Buttons::DOWN, dy > 0.4 * dist);
            b.set(Buttons::UP, dy < -0.4 * dist);
            return b;
        }
        ROUND
            .iter()
            .filter_map(|r| self.button(r.0).map(|c| (r.0, c)))
            .find(|(_, (bx, by, br))| (x - bx).hypot(y - by) <= br * 1.2)
            .map_or(Buttons::empty(), |(b, _)| b)
    }

    /// Draws both panels; `pressed` buttons are lit.
    pub fn draw(&self, canvas: &mut Pixmap, pressed: Buttons) {
        if self.panel == 0 {
            return;
        }
        let (p, h) = (self.panel as f32, self.game.1 as f32);
        let mut bg = Paint::default();
        bg.set_color_rgba8(PANEL_BG[0], PANEL_BG[1], PANEL_BG[2], 255);
        for x in [0.0, (self.panel + self.game.0) as f32] {
            if let Some(r) = Rect::from_xywh(x, 0.0, p, h) {
                canvas.fill_rect(r, &bg, Transform::identity(), None);
            }
        }
        let (cx, cy, arm) = self.dpad();
        let half = arm * 0.45;
        for (b, dx, dy) in [(Buttons::UP, 0.0, -1.0), (Buttons::DOWN, 0.0, 1.0), (Buttons::LEFT, -1.0, 0.0), (Buttons::RIGHT, 1.0, 0.0)] {
            let (x, y) = (cx + dx * arm, cy + dy * arm);
            fill_path(canvas, square(x, y, half), shade([90, 90, 100], pressed.contains(b)));
            // arrow pointing outward
            let mut pb = PathBuilder::new();
            let t = half * 0.55;
            pb.move_to(x + dx * t, y + dy * t);
            pb.line_to(x - dx * t * 0.6 + dy * t, y - dy * t * 0.6 + dx * t);
            pb.line_to(x - dx * t * 0.6 - dy * t, y - dy * t * 0.6 - dx * t);
            pb.close();
            fill_path(canvas, pb.finish(), shade([200, 200, 210], pressed.contains(b)));
        }
        fill_path(canvas, square(cx, cy, half), shade([90, 90, 100], false));
        for &(b, _, _, _, rgb) in &ROUND {
            if let Some((x, y, r)) = self.button(b) {
                fill_path(canvas, PathBuilder::from_circle(x, y, r), shade(rgb, pressed.contains(b)));
            }
        }
    }
}

fn square(x: f32, y: f32, half: f32) -> Option<tiny_skia::Path> {
    Rect::from_xywh(x - half, y - half, half * 2.0, half * 2.0).map(PathBuilder::from_rect)
}

/// Idle color is dimmed; pressed is the full color.
fn shade([r, g, b]: [u8; 3], pressed: bool) -> Color {
    let k = if pressed { 1.0 } else { 0.55 };
    Color::from_rgba8((f32::from(r) * k) as u8, (f32::from(g) * k) as u8, (f32::from(b) * k) as u8, 255)
}

fn fill_path(canvas: &mut Pixmap, path: Option<tiny_skia::Path>, color: Color) {
    let Some(path) = path else { return };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    canvas.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use tiny_skia::Pixmap;
    use wolf_runtime::Buttons;

    use super::Overlay;

    fn pad() -> Overlay {
        Overlay::new((640, 480), true)
    }

    #[test]
    fn panels_flank_the_game() {
        let o = pad();
        assert_eq!(o.canvas_size(), (640 + 2 * 240, 480));
        assert_eq!(o.game_origin(), (240, 0));
    }

    #[test]
    fn dpad_arms_press_directions() {
        let o = pad();
        let (cx, cy, b) = o.dpad();
        assert_eq!(o.hit(cx, cy - b), Buttons::UP);
        assert_eq!(o.hit(cx + b, cy), Buttons::RIGHT);
        assert_eq!(o.hit(cx - b, cy + b), Buttons::LEFT | Buttons::DOWN);
        assert_eq!(o.hit(cx, cy), Buttons::empty());
    }

    #[test]
    fn round_buttons_press() {
        let o = pad();
        for b in [Buttons::CONFIRM, Buttons::CANCEL, Buttons::MENU, Buttons::SHIFT] {
            let (x, y, _) = o.button(b).expect("button laid out");
            assert_eq!(o.hit(x, y), b);
        }
    }

    #[test]
    fn game_area_presses_nothing() {
        assert_eq!(pad().hit(240.0 + 320.0, 240.0), Buttons::empty());
    }

    #[test]
    fn disabled_overlay_is_just_the_game() {
        let o = Overlay::new((640, 480), false);
        assert_eq!(o.canvas_size(), (640, 480));
        assert_eq!(o.game_origin(), (0, 0));
        assert_eq!(o.hit(10.0, 10.0), Buttons::empty());
    }

    #[test]
    fn pressed_button_draws_brighter() {
        let o = pad();
        let (w, h) = o.canvas_size();
        let (x, y, _) = o.button(Buttons::CONFIRM).expect("confirm");
        let luma = |pressed| {
            let mut c = Pixmap::new(w, h).expect("pixmap");
            o.draw(&mut c, pressed);
            let p = c.pixel(x as u32, y as u32).expect("in canvas");
            u32::from(p.red()) + u32::from(p.green()) + u32::from(p.blue())
        };
        assert!(luma(Buttons::CONFIRM) > luma(Buttons::empty()));
    }
}
