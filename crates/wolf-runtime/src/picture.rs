//! Pictures shown by events: image files, text and window skins, with fades,
//! moves and erases tweened one tick at a time.

use std::collections::BTreeMap;
use std::sync::Arc;

use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
use wolf_vm::{Anchor, PicKind, PicOp, PictureCmd};

use crate::files::Files;
use crate::images::Images;
use crate::scene::{Blend, Draw, Region, Scene};
use crate::text::{Fonts, TextStyle};

/// Position, opacity (0..=255) and zoom (percent) of a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    x: f32,
    y: f32,
    opacity: f32,
    zoom: f32,
}

struct Pic {
    /// What gets drawn; `None` when the file is missing or the text is empty.
    image: Option<Region>,
    pattern: i32,
    anchor: Anchor,
    blend: u8,
    now: Look,
    target: Look,
    frames_left: u32,
    erase_when_done: bool,
}

/// Every picture on screen, by number; drawn in ascending number order.
#[derive(Default)]
pub struct Pictures {
    pics: BTreeMap<i32, Pic>,
}

impl Pictures {
    /// Applies a picture command from the event VM.
    pub fn apply(&mut self, cmd: &PictureCmd, files: &dyn Files, images: &mut Images, fonts: &Fonts) {
        let target = Look { x: cmd.pos.0 as f32, y: cmd.pos.1 as f32, opacity: cmd.opacity.clamp(0, 255) as f32, zoom: cmd.zoom as f32 };
        match cmd.op {
            PicOp::Show => {
                let image = match cmd.kind {
                    PicKind::File => images.get(files, &cmd.source).and_then(|img| cell(img, cmd.size, cmd.pattern)),
                    PicKind::Text => fonts.render(&cmd.source, TextStyle::default()).map(|p| Region::whole(Arc::new(p))),
                    PicKind::Window => images.get(files, &cmd.source).and_then(|img| nine_slice(img, cmd.size)).map(|p| Region::whole(Arc::new(p))),
                };
                let now = if cmd.time > 0 { Look { opacity: 0.0, ..target } } else { target };
                let pic = Pic {
                    image,
                    pattern: cmd.pattern,
                    anchor: cmd.anchor,
                    blend: cmd.blend,
                    now,
                    target,
                    frames_left: cmd.time,
                    erase_when_done: false,
                };
                self.pics.insert(cmd.num, pic);
            }
            PicOp::Move => match self.pics.get_mut(&cmd.num) {
                Some(pic) => {
                    pic.target = target;
                    pic.frames_left = cmd.time;
                    if cmd.time == 0 {
                        pic.now = target;
                    }
                }
                None => tracing::debug!(num = cmd.num, "move of a picture that is not shown"),
            },
            PicOp::Erase => {
                let last = cmd.range_end.unwrap_or(cmd.num).max(cmd.num);
                if cmd.time == 0 {
                    let gone: Vec<i32> = self.pics.range(cmd.num..=last).map(|(&n, _)| n).collect();
                    for n in gone {
                        self.pics.remove(&n);
                    }
                }
                for pic in self.pics.range_mut(cmd.num..=last).map(|(_, p)| p) {
                    pic.target = Look { opacity: 0.0, ..pic.now };
                    pic.frames_left = cmd.time;
                    pic.erase_when_done = true;
                }
            }
        }
    }

    /// Number of pictures shown.
    pub fn len(&self) -> usize {
        self.pics.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pics.is_empty()
    }

    /// Advances every running fade, move and erase by one frame.
    pub fn update(&mut self) {
        let mut gone = Vec::new();
        for (&num, pic) in &mut self.pics {
            if pic.frames_left == 0 {
                continue;
            }
            let step = |now: f32, target: f32| now + (target - now) / pic.frames_left as f32;
            pic.now = Look {
                x: step(pic.now.x, pic.target.x),
                y: step(pic.now.y, pic.target.y),
                opacity: step(pic.now.opacity, pic.target.opacity),
                zoom: step(pic.now.zoom, pic.target.zoom),
            };
            pic.frames_left -= 1;
            if pic.frames_left == 0 && pic.erase_when_done {
                gone.push(num);
            }
        }
        for num in gone {
            self.pics.remove(&num);
        }
    }

    /// Picture info for the VM: 0 x, 1 y, 2 width, 3 height (zoom applied),
    /// 4 pattern, 5 opacity, 6 angle, 9 1 when the picture exists. 0 otherwise.
    pub fn info(&self, num: i32, field: u32) -> i32 {
        let Some(pic) = self.pics.get(&num) else { return 0 };
        let (w, h) = pic.size();
        match field {
            0 => pic.now.x.round() as i32,
            1 => pic.now.y.round() as i32,
            2 => w.round() as i32,
            3 => h.round() as i32,
            4 => pic.pattern,
            5 => pic.now.opacity.round() as i32,
            9 => 1,
            _ => 0,
        }
    }

    /// Draws every picture onto `target`.
    /// Adds every picture, in ascending number order.
    pub fn draw(&self, scene: &mut Scene) {
        for pic in self.pics.values() {
            let Some(region) = &pic.image else { continue };
            let (w, h) = pic.size();
            let (ox, oy) = match pic.anchor {
                Anchor::TopLeft => (0.0, 0.0),
                Anchor::Center => (w / 2.0, h / 2.0),
                Anchor::BottomLeft => (0.0, h),
                Anchor::TopRight => (w, 0.0),
                Anchor::BottomRight => (w, h),
            };
            let scale = pic.now.zoom / 100.0;
            let opacity = (pic.now.opacity / 255.0).clamp(0.0, 1.0);
            if opacity <= 0.0 || scale <= 0.0 || !scale.is_finite() {
                continue;
            }
            let transform = Transform::from_row(scale, 0.0, 0.0, scale, (pic.now.x - ox).round(), (pic.now.y - oy).round());
            scene.push(Draw::Image { region: region.clone(), transform, opacity, blend: Blend::from_wolf(pic.blend) });
        }
    }
}

impl Pic {
    /// Drawn size with zoom applied; 0 x 0 without an image.
    fn size(&self) -> (f32, f32) {
        let scale = self.now.zoom / 100.0;
        self.image.as_ref().map_or((0.0, 0.0), |r| (r.w as f32 * scale, r.h as f32 * scale))
    }
}

/// Cell `pattern` (1-based, row-major) of `image` split into `div.0` x `div.1` cells.
fn cell(image: &Arc<Pixmap>, div: (i32, i32), pattern: i32) -> Option<Region> {
    let cols = div.0.max(1) as u32;
    let rows = div.1.max(1) as u32;
    let (w, h) = (image.width() / cols, image.height() / rows);
    if w == 0 || h == 0 {
        return None;
    }
    let index = (pattern - 1).max(0) as u32 % (cols * rows);
    Some(Region { image: Arc::clone(image), x: (index % cols) * w, y: (index / cols) * h, w, h })
}

/// A window skin cut in equal thirds and stretched to `size` (its own size when not positive):
/// corners keep their size, edges and center stretch.
fn nine_slice(skin: &Pixmap, size: (i32, i32)) -> Option<Pixmap> {
    let (w, h) = if size.0 > 0 && size.1 > 0 { (size.0 as u32, size.1 as u32) } else { (skin.width(), skin.height()) };
    let mut out = Pixmap::new(w, h)?;
    let (sw, sh) = (skin.width() / 3, skin.height() / 3);
    let paint = PixmapPaint { quality: FilterQuality::Nearest, ..PixmapPaint::default() };
    if sw == 0 || sh == 0 {
        let transform = Transform::from_scale(w as f32 / skin.width() as f32, h as f32 / skin.height() as f32);
        out.draw_pixmap(0, 0, skin.as_ref(), &paint, transform, None);
        return Some(out);
    }
    let src_x = [0, sw, skin.width() - sw];
    let src_w = [sw, skin.width() - 2 * sw, sw];
    let src_y = [0, sh, skin.height() - sh];
    let src_h = [sh, skin.height() - 2 * sh, sh];
    let (cw, ch) = (sw.min(w / 2), sh.min(h / 2));
    let dst_x = [0, cw, w - cw];
    let dst_w = [cw, w - 2 * cw, cw];
    let dst_y = [0, ch, h - ch];
    let dst_h = [ch, h - 2 * ch, ch];
    for row in 0..3 {
        for col in 0..3 {
            if dst_w[col] == 0 || dst_h[row] == 0 {
                continue;
            }
            let rect = tiny_skia::IntRect::from_xywh(src_x[col] as i32, src_y[row] as i32, src_w[col], src_h[row]);
            let Some(piece) = rect.and_then(|r| skin.clone_rect(r)) else { continue };
            let transform = Transform::from_row(
                dst_w[col] as f32 / src_w[col] as f32,
                0.0,
                0.0,
                dst_h[row] as f32 / src_h[row] as f32,
                dst_x[col] as f32,
                dst_y[row] as f32,
            );
            out.draw_pixmap(0, 0, piece.as_ref(), &paint, transform, None);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::images::tests::png;

    fn files() -> HashMap<String, Vec<u8>> {
        HashMap::from([
            ("picture/red.png".to_string(), png(10, 10, |_, _| [255, 0, 0, 255])),
            ("picture/cells.png".to_string(), png(40, 10, |x, _| [(x / 10 * 60) as u8, 0, 0, 255])),
            ("picture/win.png".to_string(), png(9, 9, |_, _| [0, 0, 255, 255])),
        ])
    }

    fn cmd(op: PicOp, num: i32, time: u32) -> PictureCmd {
        PictureCmd {
            op,
            num,
            range_end: None,
            time,
            kind: PicKind::File,
            source: "Picture/red.png".into(),
            size: (0, 0),
            pattern: 0,
            opacity: 255,
            pos: (0, 0),
            zoom: 100,
            anchor: Anchor::TopLeft,
            blend: 0,
        }
    }

    fn paint(pics: &Pictures, w: u32, h: u32) -> Pixmap {
        let mut scene = Scene::new((w, h));
        pics.draw(&mut scene);
        let mut target = Pixmap::new(w, h).expect("pixmap");
        crate::rasterize(&scene, &mut target);
        target
    }

    fn apply(pics: &mut Pictures, c: &PictureCmd) {
        pics.apply(c, &files(), &mut Images::default(), &Fonts::empty());
    }

    #[test]
    fn show_with_time_fades_in() {
        let mut pics = Pictures::default();
        apply(&mut pics, &cmd(PicOp::Show, 1, 10));
        assert_eq!(pics.info(1, 9), 1);
        assert_eq!(pics.info(1, 5), 0);
        for _ in 0..5 {
            pics.update();
        }
        assert!((120..=135).contains(&pics.info(1, 5)), "{}", pics.info(1, 5));
        for _ in 0..5 {
            pics.update();
        }
        assert_eq!(pics.info(1, 5), 255);
    }

    #[test]
    fn move_tweens_linearly() {
        let mut pics = Pictures::default();
        apply(&mut pics, &cmd(PicOp::Show, 1, 0));
        apply(&mut pics, &PictureCmd { pos: (100, 40), ..cmd(PicOp::Move, 1, 10) });
        for _ in 0..5 {
            pics.update();
        }
        assert_eq!((pics.info(1, 0), pics.info(1, 1)), (50, 20));
        for _ in 0..5 {
            pics.update();
        }
        assert_eq!((pics.info(1, 0), pics.info(1, 1)), (100, 40));
    }

    #[test]
    fn erase_fades_then_removes() {
        let mut pics = Pictures::default();
        apply(&mut pics, &cmd(PicOp::Show, 1, 0));
        apply(&mut pics, &cmd(PicOp::Show, 2, 0));
        apply(&mut pics, &cmd(PicOp::Erase, 1, 4));
        pics.update();
        assert_eq!(pics.info(1, 9), 1);
        assert!(pics.info(1, 5) < 255);
        for _ in 0..3 {
            pics.update();
        }
        assert_eq!(pics.info(1, 9), 0);
        apply(&mut pics, &PictureCmd { range_end: Some(5), ..cmd(PicOp::Erase, 0, 0) });
        assert_eq!(pics.info(2, 9), 0);
    }

    #[test]
    fn center_anchor_draws_around_position() {
        let mut pics = Pictures::default();
        apply(&mut pics, &PictureCmd { pos: (20, 20), anchor: Anchor::Center, ..cmd(PicOp::Show, 1, 0) });
        let target = paint(&pics, 40, 40);
        let alpha = |x, y| target.pixel(x, y).map_or(0, |p| p.alpha());
        assert_eq!((alpha(15, 15), alpha(24, 24)), (255, 255));
        assert_eq!((alpha(14, 14), alpha(25, 25)), (0, 0));
    }

    #[test]
    fn zoom_scales_reported_size() {
        let mut pics = Pictures::default();
        apply(&mut pics, &PictureCmd { zoom: 200, ..cmd(PicOp::Show, 3, 0) });
        assert_eq!((pics.info(3, 2), pics.info(3, 3)), (20, 20));
    }

    #[test]
    fn file_cells_pick_the_pattern() {
        let mut pics = Pictures::default();
        let c = PictureCmd { source: "Picture/cells.png".into(), size: (4, 1), pattern: 3, ..cmd(PicOp::Show, 1, 0) };
        apply(&mut pics, &c);
        assert_eq!((pics.info(1, 2), pics.info(1, 3)), (10, 10));
        let target = paint(&pics, 10, 10);
        assert_eq!(target.pixel(0, 0).map(|p| p.red()), Some(120));
    }

    #[test]
    fn picture_cell_is_a_region() {
        let mut pics = Pictures::default();
        let c = PictureCmd { source: "Picture/cells.png".into(), size: (4, 1), pattern: 3, ..cmd(PicOp::Show, 1, 0) };
        apply(&mut pics, &c);
        let mut scene = crate::Scene::default();
        pics.draw(&mut scene);
        match scene.draws.as_slice() {
            [crate::Draw::Image { region, .. }] => {
                assert_eq!((region.x, region.y, region.w, region.h), (20, 0, 10, 10));
                assert_eq!(region.image.width(), 40, "the region points into the whole sheet");
            }
            other => panic!("expected one image draw, got {other:?}"),
        }
    }

    #[test]
    fn window_is_stretched_to_requested_size() {
        let mut pics = Pictures::default();
        let c = PictureCmd { kind: PicKind::Window, source: "Picture/win.png".into(), size: (50, 30), ..cmd(PicOp::Show, 1, 0) };
        apply(&mut pics, &c);
        assert_eq!((pics.info(1, 2), pics.info(1, 3)), (50, 30));
    }

    #[test]
    fn missing_file_keeps_the_entry() {
        let mut pics = Pictures::default();
        apply(&mut pics, &PictureCmd { source: "Picture/none.png".into(), pos: (7, 0), ..cmd(PicOp::Show, 1, 0) });
        apply(&mut pics, &PictureCmd { kind: PicKind::Text, source: String::new(), ..cmd(PicOp::Show, 2, 0) });
        assert_eq!((pics.info(1, 9), pics.info(1, 0), pics.info(2, 9)), (1, 7, 1));
        paint(&pics, 4, 4);
    }
}
