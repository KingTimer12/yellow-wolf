# Phone Controls Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the game window behave like a phone held sideways, with JoiPlay-style controls that are labeled, translucent and multi-touch.

**Architecture:**
- `overlay.rs` is replaced by `controls.rs`:
  - a `Layout`, giving the canvas geometry in dp;
  - a `Controls` state machine, which turns pointer down/move/up into buttons;
  - drawing.
- `app.rs` feeds winit touch and mouse events as pointers and runs the fast-forward ticks.

**Tech Stack:** tiny-skia, winit 0.30, pixels 0.17.

**Spec:** `docs/superpowers/specs/2026-12-20-phone-controls-design.md`

## Global Constraints

- No subagents. One commit per feature, with no Co-Authored-By trailer. Work on master.
- Logging goes through `tracing`.
- `cargo clippy --workspace --all-targets -- -D warnings` must be clean.
- All dp values come from the spec.

## Review Focus

- **A finger slides off a held button.** The button stays held until the finger lifts.
- **The window loses focus mid-touch.** All pointers are released.
- **A two-finger chord.** Joystick up plus A gives UP|CONFIRM.
- **👁 is tapped while hidden.** It shows the controls again and does not also confirm.
- **A small game (640x480).** The canvas is 1067x480 and dp = 480/412.

---

### Task 1: Layout and Controls state machine

**Files:**
- Create: `crates/wolf-host/src/controls.rs`, with its tests in the same file.
- Delete: `crates/wolf-host/src/overlay.rs`.

**Interfaces:**
- Produces:
  - `Layout::new(game: (u32,u32), enabled: bool) -> Layout`
  - `.canvas_size() -> (u32,u32)`, `.game_origin() -> (u32,u32)`, `.dp() -> f32`
  - `Controls::new(layout: Layout) -> Controls`
  - `.down(id: u64, x: f32, y: f32)`, `.moved(id, x, y)`, `.up(id)`, `.release_all()`
  - `.buttons() -> Buttons`, `.fast() -> bool`, `.visible() -> bool`
  - `.draw(&self, canvas: &mut Pixmap)`
  - `.layout() -> &Layout`

- [ ] **Step 1: Write the failing tests.**
  - `canvas_is_20_by_9_with_game_centered`: (1280,720) → canvas (1600,720), origin (160,0); (640,480) → (1067,480), origin (213,0).
  - `disabled_layout_is_just_the_game`
  - `joystick_drag_gives_eight_directions`: down at the joystick center, then move up 60 dp → UP; up-right → UP|RIGHT.
  - `joystick_dead_zone_gives_nothing`
  - `joystick_keeps_finger_outside_base`
  - `buttons_hold_until_lifted_even_when_slid_off`
  - `chord_of_two_pointers_combines`
  - `eye_hides_and_tap_then_confirms`: while hidden, a touch holds CONFIRM; tapping 👁 shows the controls without CONFIRM.
  - `fast_forward_while_held`
  - `release_all_clears`
  - `pressed_button_draws_brighter`
- [ ] **Step 2:** Run `cargo test -p wolf-host controls`. Expected: FAIL (the module does not exist).
- [ ] **Step 3:** Implement per the spec. The joystick direction comes from `atan2` in 45° sectors.
- [ ] **Step 4:** Run `cargo test -p wolf-host`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(host): phone-style controls with joystick, labels and multi-touch`. Task 2 does the app wiring in the same commit if the old overlay cannot be removed separately.

### Task 2: App wiring, phone window, fast forward, snapshot with controls

**Files:**
- Modify: `crates/wolf-host/src/app.rs` and `crates/wolf-host/src/main.rs`.

**Interfaces:**
- Consumes: Task 1.
- Changes:
  - `App::new(title, runtime, controls, audio)`.
  - The initial window is `LogicalSize(915, 412)` when controls are enabled; otherwise the game size fit into 1600x900.
  - The mouse is pointer id `u64::MAX`.
  - `Focused(false)` calls `release_all`.
  - While `fast()`, the app runs 3 ticks per tick, and the max ticks per frame is scaled by 3.
  - `--snapshot-controls` draws the controls over the snapshot, showing the canvas layout.

- [ ] **Step 1: Write the failing test.**
  - `ticks_for(pending, fast)` is a pure helper. It returns how many updates to run and the remaining time.
  - Test `fast_forward_triples_ticks`.
- [ ] **Step 2:** Run the test. Expected: FAIL.
- [ ] **Step 3:** Implement the helper and wire it into the app.
- [ ] **Step 4:** Run `cargo test -p wolf-host`, then run headless: `--snapshot x.png --snapshot-controls --press 600`. Look at the PNG.
- [ ] **Step 5:** Commit `feat(host): phone-shaped window and fast forward`.
