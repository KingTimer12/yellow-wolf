# GPU drawing

Status: approved 2026-12-20 (B of the A → B → C order: controls, GPU drawing, phone launcher).

## Why

The game logic takes under 0.2 ms per tick. Drawing the frame on the CPU with tiny-skia takes 20–44 ms on the
Monster Girls Dice Board title and menus, because every full-screen picture layer is composited pixel by
pixel. That is below 30 fps on a desktop, and phones have weaker CPUs. Android is the target.

## Goals

- **Scene instead of pixels.** The runtime stops drawing into a `Pixmap` and describes the frame as a
  `Scene`: an ordered list of draws.
  - A draw is an image region with a transform, an opacity and a blend mode (normal, add,
    subtract, multiply), or a solid rectangle.
- **Images are shared, not copied.** Images are `Arc<Pixmap>`, and the runtime does not copy them per frame.
  - Tile chips, autotile quarters, character frames and picture cells become *regions*
    (source rectangles) of the image they come from.
  - New pixmaps are only made for text, window skins (nine-slice) and the message window text.
- **Two ways to execute a scene:**
  - CPU, with tiny-skia: `scene::rasterize`. It is used by `Runtime::render` (kept for tests and
    `--snapshot`) and gives the same output as today.
  - GPU, with wgpu, in `wolf-host`:
    - Each distinct `Arc<Pixmap>` is uploaded once, keyed by pointer and checked with a `Weak`.
    - Textures whose image was dropped are freed.
    - Consecutive draws with the same texture and blend are batched into one draw call.
- **Game target at native size.** The host draws the game into an offscreen texture at the game's own
  resolution, which gives 1:1 parity with the CPU path. It then scales that texture, with linear filtering, into the letterboxed
  game rect of the window.
- **Controls as one texture.** The controls are drawn with tiny-skia into a canvas-sized pixmap, only when they change
  (pointers or visibility), and composited on top as one texture with alpha.
- **pixels is removed.**
  - The host owns the wgpu surface. It uses wgpu 29, already in the lockfile through pixels, and present
    mode `AutoVsync`.
  - Window-to-canvas mapping (letterbox) becomes a small pure function.
- **Done when:** on the title screen, the CPU time to build and submit a frame is under 4 ms (release, this
  machine), measured with a `tracing` span. A GPU-vs-CPU parity test on a real game frame matches
  within a small tolerance. It is gated by `WOLF_TEST_GPU` plus `WOLF_TEST_EXTRACTED`, because CI may
  have no adapter.

## Non-goals

- Picture rotation and color tone.
- Shaders for screen effects.
- Moving the controls to vector GPU drawing.
- The Android surface lifecycle, which is plan 8. The `resumed` and `suspended` hooks are kept
  correct so the surface can be recreated.

## Approaches

1. **(chosen)** A small sprite batcher written directly on wgpu.
   - Considered and rejected: spright (wgpu 23, no per-draw blend), e2 (wgpu 0.12, unmaintained) and
     game-toolkit-gfx (a whole engine with vello, accesskit and glyphon).
   - A textured-quad batcher is about 300 lines with one shader.
2. Keep pixels and draw through `render_with`. Rejected: pixels' scaling pass and its opaque framebuffer
   get in the way of the letterbox and the alpha controls layer. Its only remaining value is surface
   setup, which is a few lines.
3. A texture atlas. Deferred: sources are already few large sheets, and batching by texture is enough.

## Blend modes (premultiplied alpha)

| Wolf blend | Mode | Color | Alpha | CPU (tiny-skia) |
|---|---|---|---|---|
| 0 | normal | `src + dst·(1−srcα)` | normal | `SourceOver` |
| 1 | add | `src + dst` | `dst` | `Plus` |
| 2 | subtract | `dst − src`, wgpu `ReverseSubtract` | `dst` | `Difference` (closest available, as today) |
| 3 | multiply | `src·dst + dst·(1−srcα)` | `dst` | `Multiply` |

## Left to the builder

- Vertex layout.
- Buffer growth strategy.
- Shader details.
- How to show device-loss and surface errors: log with `tracing` and recreate.
