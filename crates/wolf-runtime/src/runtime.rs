use tiny_skia::{Color, IntRect, Paint, Pixmap, PixmapPaint, Rect, Transform};
use wolf_data::{DataError, Map, Project, StartPos, TileSet};

use crate::camera;
use crate::charachip::CharSheet;
use crate::files::Files;
use crate::images::Images;
use crate::input::{Buttons, Dir};
use crate::player::Player;
use crate::tilemap::TileMap;

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("map {0} is not set in the system database")]
    MapNotSet(u32),
    #[error("map file not found: {0}")]
    MapMissing(String),
    #[error("map uses tileset {0}, which does not exist")]
    TilesetMissing(u32),
    #[error(transparent)]
    Data(#[from] DataError),
}

/// How a session starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOptions {
    pub start: StartPos,
    /// Hero chip path under `Data/`; `None` draws a marker.
    pub hero: Option<String>,
    /// Game resolution in pixels.
    pub screen: (u32, u32),
}

/// Hero frames cut from its sheet, `dir * 3 + column`.
struct HeroGfx {
    frames: Vec<Pixmap>,
}

/// A running game: the current map and the hero walking on it.
pub struct Runtime {
    tiles: TileMap,
    player: Player,
    hero: Option<HeroGfx>,
    screen: (u32, u32),
    tick: u64,
}

impl Runtime {
    /// Starts on `opts.start` of `project`, reading files through `files`.
    pub fn new(files: Box<dyn Files>, project: &Project, opts: &RuntimeOptions) -> Result<Runtime, RuntimeError> {
        let id = opts.start.map;
        let path = project.map_file(id).ok_or(RuntimeError::MapNotSet(id))?;
        let bytes = files.read(path).ok_or_else(|| RuntimeError::MapMissing(path.to_string()))?;
        let map = Map::from_bytes(&bytes)?;
        let tileset = project.tilesets.get(map.tileset_id as usize).ok_or(RuntimeError::TilesetMissing(map.tileset_id))?;
        tracing::info!(map = id, path, w = map.width, h = map.height, "map loaded");
        Ok(Runtime::from_map(files, &map, tileset, opts))
    }

    /// Starts on an already loaded map.
    pub fn from_map(files: Box<dyn Files>, map: &Map, tileset: &TileSet, opts: &RuntimeOptions) -> Runtime {
        let mut images = Images::default();
        let tiles = TileMap::new(map, tileset, files.as_ref(), &mut images);
        let hero = opts.hero.as_deref().and_then(|path| images.get(files.as_ref(), path)).and_then(cut_hero);
        let player = Player::new(opts.start.x as i32, opts.start.y as i32, tiles.tile_size());
        Runtime { tiles, player, hero, screen: opts.screen, tick: 0 }
    }

    /// Game resolution in pixels.
    pub fn screen(&self) -> (u32, u32) {
        self.screen
    }

    pub fn hero_tile(&self) -> (i32, i32) {
        self.player.tile()
    }

    /// Advances the game by one tick (1/60 s).
    pub fn update(&mut self, buttons: Buttons) {
        self.tick += 1;
        let tiles = &self.tiles;
        self.player.update(buttons.direction(), |x, y| tiles.blocked(x, y));
    }

    /// Draws the current frame into `target` (expected at [`Runtime::screen`] size).
    pub fn render(&mut self, target: &mut Pixmap) {
        target.fill(Color::BLACK);
        let tile = self.tiles.tile_size() as i32;
        let (hx, hy) = self.player.pixel_pos();
        let (mw, mh) = self.tiles.size();
        let map_px = (mw * tile as u32, mh * tile as u32);
        let screen = (target.width(), target.height());
        let origin = camera::origin((hx + tile / 2, hy + tile / 2), map_px, screen);
        self.tiles.draw(target, origin, self.tick);
        let (sx, sy) = (origin.0 + hx, origin.1 + hy);
        match &self.hero {
            Some(gfx) => {
                let img = &gfx.frames[self.player.dir() as usize * 3 + self.player.frame() as usize];
                let (fw, fh) = (img.width() as i32, img.height() as i32);
                let (x, y) = (sx + tile / 2 - fw / 2, sy + tile - fh);
                target.draw_pixmap(x, y, img.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            }
            None => {
                let mut paint = Paint::default();
                paint.set_color_rgba8(255, 64, 64, 255);
                let inset = tile as f32 / 4.0;
                if let Some(r) = Rect::from_xywh(sx as f32 + inset, sy as f32 + inset, inset * 2.0, inset * 2.0) {
                    target.fill_rect(r, &paint, Transform::identity(), None);
                }
            }
        }
    }
}

fn cut_hero(sheet: &Pixmap) -> Option<HeroGfx> {
    let layout = CharSheet::new(sheet.width(), sheet.height());
    let frames = [Dir::Down, Dir::Left, Dir::Right, Dir::Up]
        .into_iter()
        .flat_map(|d| (0..3).map(move |f| layout.frame_rect(d, f)))
        .map(|(x, y, w, h)| sheet.clone_rect(IntRect::from_xywh(x as i32, y as i32, w, h)?))
        .collect::<Option<Vec<_>>>()?;
    Some(HeroGfx { frames })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tiny_skia::Pixmap;
    use wolf_data::{Map, StartPos, TileSet};

    use super::{Runtime, RuntimeOptions};
    use crate::Buttons;
    use crate::images::tests::png;

    fn runtime(hero: Option<&str>) -> Runtime {
        let files = HashMap::from([
            ("base.png".to_string(), png(256, 32, |_, _| [0, 0, 255, 255])),
            ("hero.png".to_string(), png(96, 128, |_, _| [255, 255, 0, 255])),
        ]);
        let ts = TileSet { name: "t".into(), base_image: "base.png".into(), autotiles: vec![], tags: vec![], flags: vec![] };
        let map = Map { tileset_id: 0, width: 4, height: 4, layers: vec![vec![0; 16]], events: vec![] };
        let opts = RuntimeOptions {
            start: StartPos { map: 0, x: 1, y: 1 },
            hero: hero.map(str::to_string),
            screen: (64, 64),
        };
        Runtime::from_map(Box::new(files), &map, &ts, &opts)
    }

    #[test]
    fn hero_walks_with_buttons() {
        let mut rt = runtime(Some("hero.png"));
        rt.update(Buttons::DOWN);
        for _ in 0..7 {
            rt.update(Buttons::empty());
        }
        assert_eq!(rt.hero_tile(), (1, 2));
    }

    #[test]
    fn renders_map_and_hero() {
        let mut rt = runtime(Some("hero.png"));
        let mut frame = Pixmap::new(64, 64).expect("pixmap");
        rt.render(&mut frame);
        // hero (1,1) is centered: camera clamps, map 128px, screen 64 → origin (-16,-16).
        let px = |x, y| frame.pixel(x, y).map(|c| [c.red(), c.green(), c.blue()]);
        assert_eq!(px(32, 32), Some([255, 255, 0]));
        assert_eq!(px(2, 2), Some([0, 0, 255]));
    }

    #[test]
    fn missing_hero_graphic_still_renders() {
        let mut rt = runtime(Some("nope.png"));
        let mut frame = Pixmap::new(64, 64).expect("pixmap");
        rt.render(&mut frame);
        rt.update(Buttons::RIGHT);
        assert_eq!(rt.hero_tile(), (2, 1));
    }
}
