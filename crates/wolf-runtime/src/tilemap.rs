use std::sync::Arc;

use tiny_skia::Pixmap;
use wolf_data::{Map, TileSet};

use crate::files::Files;
use crate::images::Images;
use crate::scene::{Region, Scene, rasterize};
use crate::tile::Tile;

/// Chips per row of a tileset's base image.
const BASE_COLUMNS: u32 = 8;
/// Vertical blocks of an autotile image.
const AUTO_BLOCKS: u32 = 5;
/// Ticks each autotile animation frame stays on screen.
const AUTO_FRAME_TICKS: u64 = 15;
/// Tile flag bits that block movement (one per direction).
const BLOCK_MASK: u32 = 0xF;
const FALLBACK_TILE: u32 = 32;

/// Quarter pieces of one autotile, `(frame * 5 + block) * 4 + quadrant`.
struct AutoGfx {
    frames: u32,
    quarters: Vec<Region>,
}

/// A map ready to draw: tiles decoded, tileset graphics cut into chips.
pub struct TileMap {
    width: u32,
    height: u32,
    tile: u32,
    /// Per layer, `width * height` tiles indexed `y * width + x`.
    layers: Vec<Vec<Tile>>,
    base: Vec<Region>,
    autos: Vec<Option<AutoGfx>>,
    blocked: Vec<bool>,
}

impl TileMap {
    pub fn new(map: &Map, tileset: &TileSet, files: &dyn Files, images: &mut Images) -> TileMap {
        let base_image = images.get(files, &tileset.base_image);
        let tile = base_image.map(|img| img.width() / BASE_COLUMNS).filter(|&t| t > 0).unwrap_or_else(|| {
            tracing::warn!(tileset = %tileset.name, "no base image; assuming {FALLBACK_TILE}px tiles");
            FALLBACK_TILE
        });
        let base = base_image.map(|img| cut_grid(img, tile)).unwrap_or_default();
        let autos = tileset
            .autotiles
            .iter()
            .map(|path| images.get(files, path).and_then(|img| cut_autotile(img, tile)))
            .collect();
        let count = tileset.autotiles.len();
        let layers: Vec<Vec<Tile>> = map
            .layers
            .iter()
            .map(|layer| {
                (0..map.height)
                    .flat_map(|y| (0..map.width).map(move |x| (x, y)))
                    .map(|(x, y)| layer.get(file_index(map, x, y)).map_or(Tile::Empty, |&v| Tile::decode(v, count)))
                    .collect()
            })
            .collect();
        let flag = |t: &Tile| match *t {
            Tile::Empty => 0,
            Tile::Auto { slot, .. } => tileset.flags.get(slot as usize).copied().unwrap_or(0),
            Tile::Base(chip) => tileset.flags.get(count + 1 + chip as usize).copied().unwrap_or(0),
        };
        let cells = (map.width * map.height) as usize;
        let blocked = (0..cells).map(|i| layers.iter().any(|l| flag(&l[i]) & BLOCK_MASK != 0)).collect();
        TileMap { width: map.width, height: map.height, tile, layers, base, autos, blocked }
    }

    pub fn tile_size(&self) -> u32 {
        self.tile
    }

    /// Map size in tiles.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether the hero may not stand on tile `(x, y)`; outside the map is blocked.
    pub fn blocked(&self, x: i32, y: i32) -> bool {
        let (Ok(ux), Ok(uy)) = (u32::try_from(x), u32::try_from(y)) else { return true };
        if ux >= self.width || uy >= self.height {
            return true;
        }
        self.blocked[(uy * self.width + ux) as usize]
    }

    /// Adds the tiles on screen, all layers, with the map's top-left corner at `origin`.
    pub fn draw(&self, scene: &mut Scene, origin: (i32, i32), anim_tick: u64) {
        for layer in 0..self.layers.len() {
            self.draw_layer(scene, origin, layer, anim_tick);
        }
    }

    /// The whole map as one image (first animation frame), `None` if it is empty.
    pub fn render_all(&self) -> Option<Pixmap> {
        let size = (self.width * self.tile, self.height * self.tile);
        let mut img = Pixmap::new(size.0, size.1)?;
        let mut scene = Scene::new(size);
        self.draw(&mut scene, (0, 0), 0);
        rasterize(&scene, &mut img);
        Some(img)
    }

    fn draw_layer(&self, scene: &mut Scene, origin: (i32, i32), layer: usize, anim_tick: u64) {
        let t = self.tile as i32;
        let range = |o: i32, extent: u32, cells: u32| {
            let first = (-o).div_euclid(t).max(0);
            let last = (extent as i32 - o).div_euclid(t).min(cells as i32 - 1);
            first..=last
        };
        for y in range(origin.1, scene.size.1, self.height) {
            for x in range(origin.0, scene.size.0, self.width) {
                let (px, py) = (origin.0 + x * t, origin.1 + y * t);
                match self.layers[layer][(y as u32 * self.width + x as u32) as usize] {
                    Tile::Empty => {}
                    Tile::Base(chip) => {
                        if let Some(region) = self.base.get(chip as usize) {
                            scene.image(region.clone(), px, py);
                        }
                    }
                    Tile::Auto { slot, quarters } => {
                        let Some(Some(gfx)) = self.autos.get(slot as usize - 1) else { continue };
                        let frame = (anim_tick / AUTO_FRAME_TICKS % u64::from(gfx.frames)) as u32;
                        let half = t / 2;
                        for (q, block) in quarters.iter().enumerate() {
                            let i = ((frame * AUTO_BLOCKS + u32::from(*block)) * 4) as usize + q;
                            let (qx, qy) = (px + (q as i32 % 2) * half, py + (q as i32 / 2) * half);
                            scene.image(gfx.quarters[i].clone(), qx, qy);
                        }
                    }
                }
            }
        }
    }
}

/// Position of tile `(x, y)` in a layer as stored in the `.mps` file: column by column.
fn file_index(map: &Map, x: u32, y: u32) -> usize {
    (x * map.height + y) as usize
}

fn cut(img: &Arc<Pixmap>, x: u32, y: u32, w: u32, h: u32) -> Option<Region> {
    (w > 0 && h > 0 && x + w <= img.width() && y + h <= img.height()).then(|| Region { image: Arc::clone(img), x, y, w, h })
}

/// Cuts `img` into `size` squares, row by row.
fn cut_grid(img: &Arc<Pixmap>, size: u32) -> Vec<Region> {
    let (cols, rows) = (img.width() / size, img.height() / size);
    (0..rows).flat_map(|r| (0..cols).map(move |c| (c, r))).filter_map(|(c, r)| cut(img, c * size, r * size, size, size)).collect()
}

fn cut_autotile(img: &Arc<Pixmap>, tile: u32) -> Option<AutoGfx> {
    let half = tile / 2;
    let frames = img.width() / tile;
    if frames == 0 || half == 0 || img.height() < tile * AUTO_BLOCKS {
        tracing::warn!("autotile image {}x{} does not fit {tile}px tiles", img.width(), img.height());
        return None;
    }
    let mut quarters = Vec::with_capacity((frames * AUTO_BLOCKS * 4) as usize);
    for frame in 0..frames {
        for block in 0..AUTO_BLOCKS {
            for q in 0..4 {
                quarters.push(cut(img, frame * tile + q % 2 * half, block * tile + q / 2 * half, half, half)?);
            }
        }
    }
    Some(AutoGfx { frames, quarters })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tiny_skia::Pixmap;
    use wolf_data::{Map, TileSet};

    use super::TileMap;
    use crate::images::Images;
    use crate::images::tests::png;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLOCK_COLORS: [[u8; 4]; 5] =
        [[10, 0, 0, 255], [20, 0, 0, 255], [30, 0, 0, 255], [40, 0, 0, 255], [50, 0, 0, 255]];

    /// Tileset with 4px chips: base image 8x2 chips (chip n is red if even, green if odd);
    /// autotile 1 is 4x20 with one color per block.
    fn fixture(flags_blocked_chip: Option<usize>) -> (HashMap<String, Vec<u8>>, TileSet) {
        let files = HashMap::from([
            ("base.png".to_string(), png(32, 8, |x, y| if (x / 4 + y / 4 * 8) % 2 == 0 { RED } else { GREEN })),
            ("auto.png".to_string(), png(4, 20, |_, y| BLOCK_COLORS[(y / 4) as usize])),
        ]);
        let mut flags = vec![0; 2 + 16];
        if let Some(chip) = flags_blocked_chip {
            flags[2 + chip] = 0xF;
        }
        let tileset = TileSet {
            name: "t".into(),
            base_image: "base.png".into(),
            autotiles: vec!["auto.png".into()],
            tags: vec![0; 18],
            flags,
        };
        (files, tileset)
    }

    fn map(width: u32, height: u32, layer0: Vec<u32>) -> Map {
        let empty = vec![100_000; (width * height) as usize];
        Map { tileset_id: 0, width, height, layers: vec![layer0, empty.clone(), empty], events: vec![] }
    }

    /// `tm` drawn at `origin` into a fresh `w x h` pixmap.
    fn paint(tm: &TileMap, w: u32, h: u32, origin: (i32, i32)) -> Pixmap {
        let mut scene = crate::Scene::new((w, h));
        tm.draw(&mut scene, origin, 0);
        let mut target = Pixmap::new(w, h).expect("pixmap");
        crate::rasterize(&scene, &mut target);
        target
    }

    fn color(p: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let c = p.pixel(x, y).expect("in bounds");
        [c.red(), c.green(), c.blue(), c.alpha()]
    }

    #[test]
    fn draws_base_chips() {
        let (files, ts) = fixture(None);
        let tm = TileMap::new(&map(2, 1, vec![0, 1]), &ts, &files, &mut Images::default());
        assert_eq!(tm.tile_size(), 4);
        let target = paint(&tm, 8, 4, (0, 0));
        assert_eq!(color(&target, 1, 1), RED);
        assert_eq!(color(&target, 5, 1), GREEN);
    }

    #[test]
    fn layers_are_stored_column_by_column() {
        let (files, ts) = fixture(None);
        // file order (0,0) (0,1) (1,0) (1,1): chip 1 (green) lands at x=0,y=1.
        let tm = TileMap::new(&map(2, 2, vec![0, 1, 2, 4]), &ts, &files, &mut Images::default());
        let target = paint(&tm, 8, 8, (0, 0));
        assert_eq!(color(&target, 1, 5), GREEN);
        assert_eq!(color(&target, 5, 1), RED);
    }

    #[test]
    fn draws_autotile_quarters() {
        let (files, ts) = fixture(None);
        // slot 1 → value 200000 + pattern TL=0 TR=1 BL=2 BR=4
        let tm = TileMap::new(&map(1, 1, vec![200_124]), &ts, &files, &mut Images::default());
        let target = paint(&tm, 4, 4, (0, 0));
        assert_eq!(color(&target, 0, 0), BLOCK_COLORS[0]);
        assert_eq!(color(&target, 3, 0), BLOCK_COLORS[1]);
        assert_eq!(color(&target, 0, 3), BLOCK_COLORS[2]);
        assert_eq!(color(&target, 3, 3), BLOCK_COLORS[4]);
    }

    #[test]
    fn origin_offsets_drawing() {
        let (files, ts) = fixture(None);
        let tm = TileMap::new(&map(2, 1, vec![0, 1]), &ts, &files, &mut Images::default());
        let target = paint(&tm, 4, 4, (-4, 0));
        assert_eq!(color(&target, 1, 1), GREEN);
    }

    #[test]
    fn missing_images_draw_nothing() {
        let (_, ts) = fixture(None);
        let files: HashMap<String, Vec<u8>> = HashMap::new();
        let tm = TileMap::new(&map(2, 1, vec![0, 200_124]), &ts, &files, &mut Images::default());
        let target = paint(&tm, 8, 4, (0, 0));
        assert_eq!(color(&target, 1, 1), [0, 0, 0, 0]);
    }

    #[test]
    fn blocked_follows_flags_and_bounds() {
        let (files, ts) = fixture(Some(1));
        let tm = TileMap::new(&map(2, 1, vec![0, 1]), &ts, &files, &mut Images::default());
        assert!(!tm.blocked(0, 0));
        assert!(tm.blocked(1, 0));
        assert!(tm.blocked(-1, 0));
        assert!(tm.blocked(0, 1));
    }
}

#[cfg(test)]
mod render_all_tests {
    use std::collections::HashMap;

    use wolf_data::{Map, TileSet};

    use super::TileMap;
    use crate::images::Images;

    #[test]
    fn render_all_covers_whole_map() {
        let files: HashMap<String, Vec<u8>> = HashMap::new();
        let ts = TileSet { name: String::new(), base_image: String::new(), autotiles: vec![], tags: vec![], flags: vec![] };
        let map = Map { tileset_id: 0, width: 3, height: 2, layers: vec![vec![0; 6]], events: vec![] };
        let tm = TileMap::new(&map, &ts, &files, &mut Images::default());
        let img = tm.render_all().expect("pixmap");
        assert_eq!((img.width(), img.height()), (96, 64));
    }
}
