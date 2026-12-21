# GPU Drawing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Draw the game on the GPU with wgpu. The runtime describes each frame as a `Scene`; the CPU rasterizer stays for tests and snapshots.

**Architecture:**
- `wolf-runtime` gains `scene.rs`, which holds `Scene`, `Draw`, `Region`, `Blend` and `rasterize`.
- Every draw site appends to a `Scene` instead of painting.
- `wolf-host` gains `gpu.rs`, with the surface, device, sprite pipeline, texture cache, offscreen game target and controls layer. `pixels` is removed.

**Tech Stack:** wgpu 29, bytemuck, tiny-skia 0.11, winit 0.30, pollster to wait on adapter and device.

**Spec:** `docs/superpowers/specs/2026-12-20-gpu-drawing-design.md`

## Global Constraints

- No subagents. One commit per feature, with no Co-Authored-By trailer. Work on master. Logs go through `tracing`.
- `cargo clippy --workspace --all-targets -- -D warnings` must be clean.
- `unsafe_code = forbid` still holds: use only safe wgpu APIs and `bytemuck` derive.
- wgpu stays at 29.x, the version already in the lockfile.

## Review Focus

- **The same image is used by two pictures.** It is uploaded once, and freed only when both are gone.
- **The window is minimized (size 0).** Skip the surface configure and the frame; do not panic.
- **Surface `Lost` or `Outdated`.** Reconfigure and skip the frame.
- **A picture with opacity 0 or zoom 0.** No draw, no NaN in the vertices.
- **A blend change between pictures that share a texture.** That starts a new batch.

---

### Task 1: Scene types and CPU rasterizer

**Files:**
- Create: `crates/wolf-runtime/src/scene.rs`.
- Modify: `crates/wolf-runtime/src/lib.rs`, to export `Scene`, `Draw`, `Region`, `Blend` and `rasterize`.

**Interfaces:**
- Produces:
  - `pub enum Blend { Normal, Add, Subtract, Multiply }`, with `Blend::from_wolf(u8)`.
  - `pub struct Region { pub image: Arc<Pixmap>, pub x: u32, pub y: u32, pub w: u32, pub h: u32 }`, with `Region::whole(Arc<Pixmap>)`.
  - `pub enum Draw`:
    - `Image { region: Region, transform: Transform, opacity: f32, blend: Blend }`. The transform maps the region's `w×h` box, at the origin, to the screen.
    - `Fill { rect: Rect, color: [u8; 4] }`, where `color` is straight (not premultiplied) RGBA.
  - `pub struct Scene { pub size: (u32, u32), pub draws: Vec<Draw> }`, with `new(size)`, `clear()`, `image(region, x, y)` (integer offset, opacity 1, normal) and `push(Draw)`.
  - `pub fn rasterize(scene: &Scene, target: &mut Pixmap)`.
    - It fills black first, then each draw in order.
    - An `Image` uses a tiny-skia `Pattern` shader over the region rect, with Nearest filtering, so it does not copy the image.

- [ ] **Step 1: Write the failing tests.**
  - `region_draws_only_its_rect`: a 4×1 image with 4 colors; draw the region x=2, w=1 at (0,0) into a 2×1 target. Pixel 0 is color 2; pixel 1 is black.
  - `transform_scales_region`: a 1×1 region with transform scale 2 covers 2×2.
  - `opacity_and_add_blend`
  - `fill_uses_straight_color`
  - `zero_opacity_draws_nothing`
- [ ] **Step 2:** Run `cargo test -p wolf-runtime scene`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test -p wolf-runtime`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(runtime): scene of draws with a CPU rasterizer`.

### Task 2: Runtime builds a scene

**Files:**
- Modify: `images.rs`, so `Images::get` returns `Option<&Arc<Pixmap>>`.
- Modify: `tilemap.rs`, where base chips and autotile quarters become `Region`s, and `draw(&self, scene, origin, tick)`.
- Modify: `picture.rs`, where `Pic.image: Option<Region>` uses `cell` as a region and wraps text and nine-slice output in an `Arc`, and `draw(&self, scene)`.
- Modify: `message.rs`, where `Dialog::draw(&self, scene)` uses `Fill` for panels and the highlight.
- Modify: `runtime.rs`, where the hero frames become `Region`s, events take a region of the sheet, `pub fn scene(&mut self, scene: &mut Scene)` builds the frame, and `render(&mut Pixmap)` is `scene` plus `rasterize`.
- Modify: `crates/wolf-tool` `render`, which still uses `render_all` (returns `Pixmap` via rasterize).

**Interfaces:**
- Consumes: Task 1.
- Produces:
  - `Runtime::scene(&mut self, scene: &mut Scene)`. It clears and fills the scene; `scene.size` is `screen()`.

- [ ] **Step 1: Write the failing tests.**
  - `scene_shares_tileset_image`: build a runtime from a tiny map, then call `scene`. Every tile draw's `region.image` is `Arc::ptr_eq` with one image.
  - `picture_cell_is_a_region`: show a picture with a 2×1 division and pattern 2. Its draw has a region with x = w/2 and the same Arc as the source image.
- [ ] **Step 2:** Run them. Expected: FAIL, because `scene` does not exist.
- [ ] **Step 3:** Port every draw site. The existing render tests in `runtime.rs`, `tilemap.rs` and `picture.rs` must keep passing unchanged, because they are the parity check.
- [ ] **Step 4:** Run `cargo test --workspace`. Expected: PASS. Also run a `--snapshot` of the title at tick 700 with `--press 600` and compare it by eye with `m1.png`.
- [ ] **Step 5:** Commit `refactor(runtime): describe frames as a scene that shares images`.

### Task 3: wgpu renderer in the host

**Files:**
- Create: `crates/wolf-host/src/gpu.rs` and `crates/wolf-host/src/sprite.wgsl`.
- Modify: `app.rs`, `Cargo.toml` (remove pixels; add wgpu 29, bytemuck with derive, pollster), and the root `Cargo.toml` workspace deps.

**Interfaces:**
- Consumes: `Runtime::scene`, `Controls::draw` and `Controls::layout`.
- Produces, all pure and tested:
  - `fn letterbox(canvas: (u32,u32), window: (u32,u32)) -> Viewport { x, y, w, h: f32 }`. Fit, centered.
  - `fn window_to_canvas(v: &Viewport, canvas, pos) -> (f32, f32)`.
  - `fn quad(draw: &Draw, target: (u32,u32)) -> Option<[Vertex; 4]>`. Clip-space positions, UVs from the region over the image size, color = opacity (premultiplied white). `Fill` uses the 1×1 white texture with the color premultiplied. Returns `None` for opacity ≤ 0 or a degenerate transform.
  - `fn batches(draws) -> Vec<Batch { key: (TexKey, Blend), range }>`. Consecutive draws that share a key merge.
  - `Gpu::new(window: Arc<Window>) -> anyhow::Result<Gpu>`, `resize(w, h)`, `frame(&mut self, scene: &Scene, game_rect_in_canvas, controls: Option<&Pixmap>, canvas: (u32,u32))`.
- Controls: `Controls::changed()` dirty tracking. The app redraws the controls pixmap only when the state changed.

- [ ] **Step 1: Write the failing tests.**
  - `letterbox_fits_and_centers`: canvas 1600×720 in window 1000×1000 gives w=1000, h=450, y=275.
  - `window_to_canvas_inverts_letterbox`
  - `quad_maps_region_uvs_and_corners`
  - `quad_skips_invisible`
  - `batches_merge_same_texture_and_blend_only`
  - `controls_report_changes_once`
- [ ] **Step 2:** Run `cargo test -p wolf-host`. Expected: FAIL.
- [ ] **Step 3:** Implement:
  - The pipeline: four pipelines, one per blend.
  - The texture cache, keyed by `Arc::as_ptr`, with a `Weak` check; textures are freed when the `Weak` is dead.
  - The offscreen game texture.
  - A blit pass with a linear sampler.
  - The controls texture.
  - Surface error handling.
  - A `tracing` span `frame` around building and submitting.
- [ ] **Step 4:** Run `cargo test --workspace` and clippy. Expected: PASS and clean.
- [ ] **Step 5:** Commit `feat(host): draw the game on the GPU with wgpu`.

### Task 4: Parity test, timing, docs

**Files:**
- Create: `crates/wolf-host/tests/gpu_parity.rs`, or an in-crate test gated by env.
- Modify: `README.md`.

- [ ] **Step 1:** Write a test gated on `WOLF_TEST_GPU` and `WOLF_TEST_EXTRACTED`. It renders the title frame at tick 700 with `--press 600` headless on an adapter. Use an offscreen texture with no surface, add `Gpu::render_offscreen(scene) -> Pixmap` and a readback. Compare with `rasterize`: the mean absolute difference per channel is under 2, and the max is under 64 (anti-aliasing and filtering).
- [ ] **Step 2:** Run it with the env set. Expected: PASS.
- [ ] **Step 3:** Run the release launch path with `RUST_LOG=wolf_host=debug`, read the `frame` span timings for building and submitting, and record them. Expected: under 4 ms.
- [ ] **Step 4:** Update the README (rendering section; pixels removed from the crate table).
- [ ] **Step 5:** Commit `test(host): GPU output matches the CPU rasterizer`, and include the docs.
