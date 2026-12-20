# Plan 3 — Host + Map Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `wolf-host <game>` opens a window showing the start map (tiles + autotiles), a hero that walks with keyboard or the on-screen virtual gamepad, scaled to the window.

**Architecture:** `wolf-runtime` holds the pure game state and a software renderer that draws into a `tiny_skia::Pixmap` at the game's resolution. `wolf-host` owns winit + `pixels`: fixed 60 ticks, keyboard/mouse/touch → `Buttons`, draws the virtual gamepad in side panels of the same canvas. `wolf-tool render` dumps a whole map to PNG, which is how map rendering is checked by eye.

**Tech Stack:** winit 0.30, pixels 0.17, tiny-skia, image (png/bmp/jpeg), bitflags, clap, tracing + tracing-subscriber.

**Spec:** `docs/superpowers/specs/2026-12-19-wolf-player-design.md` (milestone 3).

## Global Constraints

- User rules: no subagents; one commit per feature; no Co-Authored-By trailer; work on `master`.
- Prefer existing crates over hand-written code; search the web when stuck.
- **All logging/debug output goes through `tracing`** (user, 2026-12-20). This replaces the spec's `log` + `env_logger`; `tracing-subscriber` in binaries (Android later: `tracing-android` or similar).
- `unsafe_code = forbid`; `cargo clippy --workspace --all-targets -- -D warnings` clean.
- Real-game tests only behind `WOLF_TEST_EXTRACTED` / `WOLF_TEST_GAME`.

## Observed formats (reference game, Wolf 3.31)

- Map tile value `v < 100000`: base chip `v` of the tileset base image (8 chips per row, chip = image width / 8).
- `v >= 100000`: autotile. `slot = v / 100000 - 1`; slot 0 is the empty tile, slot `k >= 1` is `TileSet::autotiles[k-1]`. The low 4 decimal digits are pre-resolved quarter patterns `TL TR BL BR`, each 0..=4, picking one of 5 vertical blocks of the autotile image (block height = tile size); a quarter is taken from the same quadrant of that block. Image width / tile = animation frames. Slots past the list (seen: `2231xxxxx`) are garbage → not drawn.
- Tile flags: index `slot` for autotiles, `autotile_slots + chip` for base chips, where `autotile_slots = autotiles.len() + 1`. Seen values only `0` and `0xF`; low 4 bits set = blocked.
- Game.dat `unknown_word_data` u16 LE words 16 and 17 = screen width, height (1280, 720 here).
- `GameDat::default_pc_graphic` = hero chip (empty here → `--hero` flag).
- SysDatabase type 0 rows = maps (field 0 = `MapData/x.mps`); type 7 row 0 = start position (map id, x, y).
- CharaChip: 3×4 frames (4 directions: down, left, right, up) or 6×4 (8 directions; right half rows: down-left, down-right, up-left, up-right). Rule: if a 3×4 split gives frames wider than tall, the sheet is 6×4.

## Review Focus

1. Missing/undecodable image file (chip, autotile, hero) → warn once, draw nothing, no crash.
2. Map smaller than the screen → map centered, no out-of-bounds camera.
3. Hero at map edge / blocked tile → stays put, faces the direction.
4. Window resize/minimize to 0×0 → no panic from `pixels` resize.
5. Garbage tile ids (`2231xxxxx`) and maps with fewer than 3 layers → skipped silently.

---

### Task 1: Logging on tracing

**Files:** workspace `Cargo.toml`, `crates/wolf-archive/{Cargo.toml,src/extract.rs}`, `crates/wolf-tool/{Cargo.toml,src/main.rs}`.

- [ ] Replace `log`/`env_logger` workspace deps by `tracing = "0.1"`, `tracing-subscriber = { version = "0.3", features = ["env-filter"] }`.
- [ ] `log::warn!` → `tracing::warn!`; wolf-tool inits `tracing_subscriber::fmt().with_env_filter(EnvFilter::from_default_env())` writing to stderr.
- [ ] `cargo test --workspace` green; commit `chore: switch logging to tracing`.

### Task 2: Screen size, hero graphic, start position

**Files:** `crates/wolf-data/src/{game_info.rs,project.rs}`, `tests/real_game.rs`.

**Produces:** `GameInfo { …, screen: (u32, u32), hero_graphic: String }`; `Project::map_file(&self, id: u32) -> Option<&str>`; `Project::start(&self) -> Option<StartPos>`; `pub struct StartPos { map: u32, x: u32, y: u32 }`.

- [ ] Test (unit): `screen_from_words` on a 36-byte word block with 1280/720 at words 16/17 → `(1280, 720)`; short block or values outside 160..=4096 → default `(640, 480)`.
- [ ] Test (gated): reference game screen `(1280, 720)`, `map_file(17)` ends with `.mps`, `start()` = `StartPos { map: 17, x: 0, y: 0 }`.
- [ ] Implement; commit `feat(data): expose screen size, hero graphic and start position`.

### Task 3: Runtime basics — buttons, tile ids, chip layout

**Files:** `crates/wolf-runtime/src/{lib.rs,input.rs,tile.rs,charachip.rs}`.

**Produces:** `bitflags Buttons { UP, DOWN, LEFT, RIGHT, CONFIRM, CANCEL, MENU, SHIFT }`; `Buttons::direction(self) -> Option<Dir>`; `enum Dir { Down, Left, Right, Up }`; `enum Tile { Empty, Base(u32), Auto { slot: u32, quarters: [u8; 4] } }` with `Tile::decode(u32, autotile_count: usize) -> Tile`; `CharSheet::new(w, h) -> CharSheet`, `CharSheet::frame_rect(dir, frame) -> (x, y, w, h)`.

- [ ] Tests: `decode(100000)` = Empty; `decode(104444)` = Empty (slot 0); `decode(203120)` = `Auto { slot: 1, quarters: [3,1,2,0] }`; `decode(223_104_444)` = Empty; `decode(5)` = Base(5); `CharSheet::new(288, 256)` is 8-dir 48×64 and `frame_rect(Right, 2)` = `(96, 128, 48, 64)`; `CharSheet::new(96, 128)` 4-dir 32×32; `Buttons::UP|LEFT` direction = last-priority rule: vertical wins.
- [ ] Commit `feat(runtime): add input, tile id and charachip primitives`.

### Task 4: Map renderer + `wolf-tool render`

**Files:** `crates/wolf-runtime/src/{files.rs,images.rs,tilemap.rs}`, `crates/wolf-tool/src/main.rs`, `crates/wolf-tool/tests/cli.rs`.

**Produces:** `trait Files { fn read(&self, path: &str) -> Option<Vec<u8>> }` (impl for `wolf_vfs::GameFs` with `Data/` prefix, and `HashMap<String, Vec<u8>>`); `Images::get(&mut self, files, path) -> Option<&Pixmap>` (decode once, warn once on failure); `TileMap::new(map: &Map, tileset: &TileSet, images) -> TileMap`; `TileMap::draw(&self, target: &mut Pixmap, origin: (i32, i32), anim_tick: u64)`; `TileMap::blocked(x, y) -> bool`; `TileMap::tile_size()`.

- [ ] Test: synthetic 2×1 map, base image 8 chips of solid colors (built with `image`, encoded PNG in a `HashMap` file source) → pixel at chip centers equals expected colors; autotile quarter test: 5-block autotile with distinct block colors, value `slot 1, [0,1,2,4]` → each quadrant has its block color; missing image → draws nothing, no panic; `blocked` honors flags 0xF.
- [ ] `wolf-tool render <game> --map <id> --out <png>` renders the whole map; CLI test on non-game fails cleanly; manual check on reference maps settles row- vs column-major tile order (record ruling).
- [ ] Commit `feat(runtime): render tile maps` and `feat(tool): add render command`.

### Task 5: Hero, camera, Runtime

**Files:** `crates/wolf-runtime/src/{player.rs,camera.rs,runtime.rs}`.

**Produces:** `Runtime::new(files: Box<dyn Files>, project: &Project, opts: RuntimeOptions) -> Result<Runtime, RuntimeError>`; `RuntimeOptions { start: StartPos, hero: Option<String>, screen: (u32, u32) }`; `Runtime::update(&mut self, Buttons)`; `Runtime::render(&mut self, &mut Pixmap)`; `Runtime::screen()`.

- [ ] Tests: hero steps one tile in `tile/speed` ticks (speed 4 px/tick at 32 px); blocked tile/edge → no move, direction changes; camera clamps to map; map smaller than screen → centered origin.
- [ ] Commit `feat(runtime): walk hero on map with camera`.

### Task 6: Virtual gamepad + key map

**Files:** `crates/wolf-host/src/{overlay.rs,keymap.rs}`.

**Produces:** `Overlay::new(game: (u32, u32)) -> Overlay`; `Overlay::canvas_size()`; `Overlay::game_origin()`; `Overlay::hit(x: f32, y: f32) -> Buttons`; `Overlay::draw(&self, canvas: &mut Pixmap, pressed: Buttons)`; `keymap::buttons_for(KeyCode) -> Buttons`.

- [ ] Tests: panel width = game height / 2; hit in D-pad up → `UP`; hit on game area → empty; confirm circle → `CONFIRM`; arrows/Z/Enter/X/Esc/Shift mapping.
- [ ] Commit `feat(host): add virtual gamepad overlay and key map`.

### Task 7: Window loop

**Files:** `crates/wolf-host/src/{main.rs,app.rs}`.

- [ ] clap args: `<game>`, `--map <id>`, `--at <x,y>`, `--hero <path>`, `--no-touch-overlay`. winit `ApplicationHandler`, `pixels` created on `resumed`, fixed 60 Hz accumulator, mouse + touch (per finger id) + keyboard into `Buttons`, zero-size resize ignored.
- [ ] Manual run on the reference game with `--hero CharaChip/c_01.png`; screenshot shows map + hero + gamepad.
- [ ] README usage; commit `feat(host): run maps in a window`.
