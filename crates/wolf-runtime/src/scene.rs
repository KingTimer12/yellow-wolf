//! A frame described as an ordered list of draws, so it can be executed on the
//! GPU by the host or on the CPU here (tests, snapshots). Images are shared
//! `Arc<Pixmap>`s; a draw names a region of one instead of copying it.

use std::sync::Arc;

use tiny_skia::{BlendMode, Color, FilterQuality, Paint, Pattern, Pixmap, Rect, Shader, SpreadMode, Transform};

/// How a draw combines with what is under it (Wolf's picture blend numbers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Blend {
    #[default]
    Normal,
    Add,
    Subtract,
    Multiply,
}

impl Blend {
    /// Wolf's numbering: 0 normal, 1 add, 2 subtract, 3 multiply; others are normal.
    pub fn from_wolf(n: u8) -> Blend {
        match n {
            1 => Blend::Add,
            2 => Blend::Subtract,
            3 => Blend::Multiply,
            _ => Blend::Normal,
        }
    }

    /// The closest tiny-skia mode; it has no subtract, so difference stands in.
    fn cpu(self) -> BlendMode {
        match self {
            Blend::Normal => BlendMode::SourceOver,
            Blend::Add => BlendMode::Plus,
            Blend::Subtract => BlendMode::Difference,
            Blend::Multiply => BlendMode::Multiply,
        }
    }
}

/// A rectangle of a shared image, in its pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub image: Arc<Pixmap>,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Region {
    /// All of `image`.
    pub fn whole(image: Arc<Pixmap>) -> Region {
        let (w, h) = (image.width(), image.height());
        Region { image, x: 0, y: 0, w, h }
    }
}

/// One thing to draw.
#[derive(Debug, Clone, PartialEq)]
pub enum Draw {
    /// `region`, its `w x h` box at the origin mapped to the screen by `transform`.
    Image { region: Region, transform: Transform, opacity: f32, blend: Blend },
    /// A solid rectangle; `color` is straight (not premultiplied) RGBA.
    Fill { rect: Rect, color: [u8; 4] },
}

/// A frame: what to draw, in order, on a `size` screen (the runtime starts with black).
#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub size: (u32, u32),
    pub draws: Vec<Draw>,
}

impl Scene {
    pub fn new(size: (u32, u32)) -> Scene {
        Scene { size, draws: Vec::new() }
    }

    /// Empties the scene for the next frame, keeping its storage.
    pub fn clear(&mut self) {
        self.draws.clear();
    }

    pub fn push(&mut self, draw: Draw) {
        self.draws.push(draw);
    }

    /// `region` at whole-pixel `(x, y)`, opaque, normal blend.
    pub fn image(&mut self, region: Region, x: i32, y: i32) {
        let transform = Transform::from_translate(x as f32, y as f32);
        self.push(Draw::Image { region, transform, opacity: 1.0, blend: Blend::Normal });
    }
}

/// Draws `scene` over what `target` holds, on the CPU, every draw in order.
pub fn rasterize(scene: &Scene, target: &mut Pixmap) {
    for draw in &scene.draws {
        match draw {
            Draw::Image { region, transform, opacity, blend } => {
                if *opacity <= 0.0 || region.w == 0 || region.h == 0 {
                    continue;
                }
                let Some(rect) = Rect::from_xywh(0.0, 0.0, region.w as f32, region.h as f32) else { continue };
                let shader = Pattern::new(
                    region.image.as_ref().as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Nearest,
                    opacity.min(1.0),
                    Transform::from_translate(-(region.x as f32), -(region.y as f32)),
                );
                let paint = Paint { shader, blend_mode: blend.cpu(), anti_alias: false, ..Paint::default() };
                target.fill_rect(rect, &paint, *transform, None);
            }
            Draw::Fill { rect, color: [r, g, b, a] } => {
                let paint = Paint { shader: Shader::SolidColor(Color::from_rgba8(*r, *g, *b, *a)), anti_alias: false, ..Paint::default() };
                target.fill_rect(*rect, &paint, Transform::identity(), None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tiny_skia::{Pixmap, Rect, Transform};

    use super::{Blend, Draw, Region, Scene, rasterize};

    fn strip(colors: &[[u8; 4]]) -> Arc<Pixmap> {
        let mut p = Pixmap::new(colors.len() as u32, 1).expect("pixmap");
        for (px, c) in p.pixels_mut().iter_mut().zip(colors) {
            *px = tiny_skia::ColorU8::from_rgba(c[0], c[1], c[2], c[3]).premultiply();
        }
        Arc::new(p)
    }

    fn rgba(t: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let p = t.pixel(x, y).expect("in target").demultiply();
        [p.red(), p.green(), p.blue(), p.alpha()]
    }

    #[test]
    fn region_draws_only_its_rect() {
        let img = strip(&[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 0, 255]]);
        let mut scene = Scene::new((2, 1));
        scene.image(Region { image: img, x: 2, y: 0, w: 1, h: 1 }, 0, 0);
        let mut t = Pixmap::new(2, 1).expect("pixmap");
        rasterize(&scene, &mut t);
        assert_eq!(rgba(&t, 0, 0), [0, 0, 255, 255]);
        assert_eq!(rgba(&t, 1, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn transform_scales_region() {
        let img = strip(&[[10, 20, 30, 255], [200, 0, 0, 255]]);
        let mut scene = Scene::new((3, 3));
        let region = Region { image: img, x: 1, y: 0, w: 1, h: 1 };
        scene.push(Draw::Image { region, transform: Transform::from_scale(2.0, 2.0), opacity: 1.0, blend: Blend::Normal });
        let mut t = Pixmap::new(3, 3).expect("pixmap");
        rasterize(&scene, &mut t);
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            assert_eq!(rgba(&t, x, y), [200, 0, 0, 255], "at {x},{y}");
        }
        assert_eq!(rgba(&t, 2, 2), [0, 0, 0, 0]);
    }

    #[test]
    fn opacity_and_add_blend() {
        let img = strip(&[[100, 100, 100, 255]]);
        let mut scene = Scene::new((1, 1));
        scene.push(Draw::Fill { rect: Rect::from_xywh(0.0, 0.0, 1.0, 1.0).expect("rect"), color: [50, 0, 0, 255] });
        let region = Region::whole(img);
        scene.push(Draw::Image { region, transform: Transform::identity(), opacity: 0.5, blend: Blend::Add });
        let mut t = Pixmap::new(1, 1).expect("pixmap");
        rasterize(&scene, &mut t);
        let [r, g, _, _] = rgba(&t, 0, 0);
        assert!((99..=101).contains(&r), "red {r}");
        assert!((49..=51).contains(&g), "green {g}");
    }

    #[test]
    fn fill_uses_straight_color() {
        let mut scene = Scene::new((1, 1));
        scene.push(Draw::Fill { rect: Rect::from_xywh(0.0, 0.0, 1.0, 1.0).expect("rect"), color: [255, 255, 255, 128] });
        let mut t = Pixmap::new(1, 1).expect("pixmap");
        t.fill(tiny_skia::Color::BLACK);
        rasterize(&scene, &mut t);
        let [r, ..] = rgba(&t, 0, 0);
        assert!((127..=129).contains(&r), "half white over black: {r}");
    }

    #[test]
    fn zero_opacity_draws_nothing() {
        let mut scene = Scene::new((1, 1));
        let region = Region::whole(strip(&[[255, 255, 255, 255]]));
        scene.push(Draw::Image { region, transform: Transform::identity(), opacity: 0.0, blend: Blend::Normal });
        let mut t = Pixmap::new(1, 1).expect("pixmap");
        rasterize(&scene, &mut t);
        assert_eq!(rgba(&t, 0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn wolf_blend_numbers() {
        assert_eq!(Blend::from_wolf(0), Blend::Normal);
        assert_eq!(Blend::from_wolf(1), Blend::Add);
        assert_eq!(Blend::from_wolf(2), Blend::Subtract);
        assert_eq!(Blend::from_wolf(3), Blend::Multiply);
        assert_eq!(Blend::from_wolf(9), Blend::Normal);
    }
}
