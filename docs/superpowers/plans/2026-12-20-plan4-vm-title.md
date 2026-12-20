# Plan 4 — Event VM + Title Screen Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `wolf-host <game>` runs the game's events from the start map: auto/parallel common events and map events, variables, conditions, loops, labels, common-event calls, database reads/writes, pictures (file, text and window), key input, messages and choices. Target: the reference game's title screen appears and reacts to keys.

**Architecture:** `wolf-vm` is a pure interpreter: a variable store (`Vars`), value references (`Ref::decode`), the three databases (mutable copies), and threads with explicit program counters and call stacks (no fibers, no async). It talks to the outside through a `Host` trait (pictures, input, messages, choices, transfer, picture queries); it never renders. `wolf-runtime` implements `Host`: pictures with tweens, text rendered with `fontdue` from a font found through `fontdb`, a message/choice window, map events with pages, and drives the VM once per tick.

**Tech Stack:** fenriir (parsing, already in), fontdue 0.9, fontdb 0.24 (`default-features = false, features = ["std", "fs"]`), tiny-skia, tracing.

**Spec:** `docs/superpowers/specs/2026-12-19-wolf-player-design.md` (milestone 4).

## Global Constraints

- User rules: no subagents; one commit per feature; no Co-Authored-By trailer; work on `master`; prefer libraries; web search when stuck; **all logging via `tracing`**.
- `unsafe_code = forbid`; `cargo clippy --workspace --all-targets -- -D warnings` clean.
- Real-game tests only behind `WOLF_TEST_EXTRACTED` / `WOLF_TEST_GAME`.
- Unknown or unimplemented command → `tracing::debug!` once per code (warn for things that visibly break), never a panic, never a hang.
- `wolf-vm` has no rendering and no file I/O; `wolf-runtime` keeps no winit/pixels.

## Sources for command semantics

No official spec. Argument layouts come from two independent readers, cross-checked against the reference game's data:

- `wolfrpg-map-parser` 0.6 (MIT, crates.io): typed command structs. Not used as a dependency: it panics on unexpected bytes and only reads maps.
- `take-cheeze/rpg-maker-clone` `mruby-wolf/mrblib/{interpreter,vars,data}.rb` (no license file: read for facts only, no code copied).

## Observed formats (reference game)

- **Common event header** = fenriir `unknown1` (4 bytes LE) ++ `unknown2` (7 bytes): `[cond_byte, var:i32, value:i32, num_args:u8, str_args:u8]`. `cond_byte & 0x0F` = trigger (0 call-only, 1 auto, 2 parallel, 3 parallel-always), `cond_byte >> 4` = comparison operator. Return variable (self-var slot) = `extra.unknown12` of the modern tail, when present.
- **Page condition block** (33 bytes): `trigger:u8` (0 confirm, 1 auto, 2 parallel, 3 hero touch, 4 event touch), 4 condition bytes (`bit0` enabled, `>>4` operator), 4 `i32` variables, 4 `i32` values. Movement block (4 bytes): anim speed, move speed, frequency, move type. `flags` = options (0x08 slip-through, 0x10 above hero).
- **Comparison operators:** 0 `>`, 1 `>=`, 2 `==`, 3 `<=`, 4 `<`, 5 `!=`, 6 bit-and ≠ 0.
- **Value references** (raw `u32` read as `i32`): `|v| <= 999_999` literal; `1_000_000 + ev*10 + i` map-event self var; `1_100_000 + i` this map event's self var; `1_600_000 + i` this common event's self var (0..=99; 5..=9 are strings); `2_000_000 + i` normal var; `3_000_000 + i` string var; `8_000_000 + n` random 0..=n; `9_000_000 + i` system var; `9_900_000 + i` system string; `15_000_000 + ce*100 + i` any common event's self var; `1_000_000_000 / 1_100_000_000 / 1_300_000_000 + type*1_000_000 + data*100 + field` user / changeable / system DB.
- **121 SetVariable** `[target, left, right, ops]`: `ops & 0xFF` flags (0x04 left literal, 0x08 right literal, 0x10/0x20/0x40 target/left/right indirect), `(ops >> 8) & 0xF` assign (`= += -= *= /= %= max-bound min-bound abs`), `(ops >> 12) & 0xF` calc (`+ - * / % & random(left..=right)`, 0xF = right only). 5 args: arg 4 = range end (apply to every var from target to end).
- **111 condition** `[count | else<<4, (var, value, op)…]`, branches `401` per case, `420` else, `499` end. **112 string condition** `[count | else<<4, (op<<28|flag<<24|var)…, value refs…]` + literal strings.
- **122 SetString** `[target, flags, (source)]` + strings: `flags & 0xF` content (0 literal, 1 string var, 2 number var as text, 3 user input), `(flags >> 8) & 0xF` operation (0 `=`, 1 `+=`, others logged).
- **124 SetVariable+** `[target, header, a, b]`: `(header >> 12) & 0xF` kind; kind 4 = picture `a` field `b` (0 x, 1 y, 2 width, 3 height, 4 pattern, 5 opacity, 6 angle, 9 in use).
- **123 InputKey** `[target, opts]`: `opts & 0xF` directions (0 none, 1 4-way, 7 up/down, 8 left/right), 0x10 confirm, 0x20 cancel, 0x40 sub, 0x80 wait. Codes: down 2, left 4, right 6, up 8, confirm 10, cancel 11, sub 12.
- **150 Picture** `[opts, num, time, div_w|width, div_h|height, pattern, opacity, x, y, zoom, angle, (string var)…]`: `opts & 0xF` op (0 show, 1 move, 2 erase, 3 delay reset), `opts & 0xF0` type (0 file, 0x10 file from string var, 0x20 text, 0x30 window file, 0x40 window from string var), `(opts >> 8) & 0xF` blend, `(opts >> 12) & 0xF` anchor (0 TL, 1 center, 2 BL, 3 TR, 4 BR), `(opts >> 24) & 1` range (last arg = range end). Erase `[opts, num, time, …]`.
- **210 call** `[500000 + ce | map event id, status, numbers…, (string refs…), (return target)]`: `status & 0xF` numbers, `(status >> 4) & 0xF` strings, `status & 0x0100_0000` return. String arg from `cmd.strings` when present, else the arg is a string reference. Numbers land in self vars 0..=4, strings in 5..=9. **300** same, by name (`strings[0]`).
- **250 DB** `[type, data, field, packed, (value/target)]`: `packed & 0xFF` assignment (`>>4` assign op, bit0 name lookup), `(packed >> 8) & 0xF` DB (0 changeable, 1 system, 2 user), `(packed >> 12) & 0xF` op (0 write, 1 read).
- Loops: `170` loop, `179` loop N times, `498` loop end, `171` break, `176` continue; labels `212`/`213`; `172` break event; `180` wait N frames; `0`, `99`, `103` no-ops; `106` debug text → tracing.

## Review Focus

1. Loop without a wait (or a label jump cycle) → the thread yields after a per-tick command budget (100 000) with a warning; the game keeps rendering.
2. Call depth explosion (recursive common events) → depth capped (256) with a warning, call skipped.
3. Out-of-range references (DB type/row/field missing, self var ≥ 100, negative ids) → read 0 / "", write ignored, debug log; never a panic.
4. Text escapes with nesting (`\f[\cself[19]]`) and unknown escapes → nested expanded inside-out; unknown kept literally.
5. Picture file missing / text picture with empty string → picture entry kept (queries still work), nothing drawn.

---

### Task 1: Event triggers and conditions in wolf-data, `wolf-tool events`

**Files:** `crates/wolf-data/src/{common_event.rs,map.rs,lib.rs}`, `crates/wolf-data/tests/real_game.rs`, `crates/wolf-tool/src/main.rs`, `crates/wolf-tool/tests/cli.rs`.

**Produces:**
- `pub enum CeTrigger { Call, Auto, Parallel, ParallelAlways }`, `pub struct Condition { pub op: u8, pub var: u32, pub value: u32 }`.
- `CommonEvent { …, trigger: CeTrigger, condition: Condition, num_args: u8, str_args: u8, return_var: Option<u32> }`.
- `pub enum PageTrigger { Confirm, Auto, Parallel, HeroTouch, EventTouch, Other(u8) }`; `EventPage { …, trigger: PageTrigger, conditions: Vec<Condition> /* enabled only */, move_type: u8, move_speed: u8, anim_speed: u8, move_freq: u8 }` (raw `conditions`/`movement` byte fields removed).
- `fn decode_header(bytes: &[u8; 11]) -> (CeTrigger, Condition, u8, u8)`, `fn decode_page_conditions(&[u8]) -> (PageTrigger, Vec<Condition>)` unit-testable.

- [ ] Unit tests: header `[0x21, 5,0,0,0, 1,0,0,0, 2, 1]` → `(Auto, Condition{op:2,var:5,value:1}, 2, 1)`; page block with trigger 1 and only condition 0 enabled (`0x21`) → `(Auto, [one])`; disabled slots (`0x20`) dropped.
- [ ] Gated test: CE 551 is `Call`, name `タイトル画面`; map 17 event 0 page 0 is `Auto` with no conditions and its first command is `210` with arg 0 = 500551.
- [ ] Implement; `cargo test -p wolf-data` green; commit `feat(data): decode event triggers and conditions`.
- [ ] `wolf-tool events <game> (--common ID | --map ID)` prints events, pages (trigger, conditions) and commands indented as `[code] args strings`. CLI test on a non-game dir fails cleanly; gated test `--common 551` prints `タイトル画面`. Commit `feat(tool): add events dump command`.

### Task 2: VM values — references, variable store, text expansion

**Files:** `crates/wolf-vm/{Cargo.toml,src/lib.rs,src/value.rs,src/vars.rs,src/text.rs}`.

**Produces:**
- `pub enum Ref { Literal(i32), MapSelf{event:u32,slot:u32}, ThisMapSelf(u32), ThisCeSelf(u32), CeSelf{ce:u32,slot:u32}, Var(u32), Str(u32), Random(u32), SysVar(u32), SysStr(u32), Db{db:DbKind,ty:u32,row:u32,field:u32}, Unknown(i32) }` with `Ref::decode(raw: u32) -> Ref`; `pub enum DbKind { User, Changeable, System }`.
- `pub struct Ctx { pub ce: Option<u32>, pub map: u32, pub event: Option<u32> }` (who "this" is).
- `pub struct Vars` (`new(Dbs)`): `num(&mut self, ctx, raw) -> i32`, `set_num(ctx, raw, i32)`, `text(ctx, raw) -> String`, `set_text(ctx, raw, String)`, `is_text_ref(ctx, raw) -> bool`, `ce_self_mut(ce) -> &mut SelfBank`; random via `fastrand` seeded RNG (`Vars::with_seed`).
- `pub struct Dbs { user, changeable, system: wolf_data::Database }` with `get/set` (number and string) by `(kind, ty, row, field)`.
- `pub fn expand(text: &str, vars: &mut Vars, ctx: &Ctx) -> String`: replaces `\v[n] \s[n] \self[n] \cself[n] \sys[n] \udb[t:d:f] \cdb[…] \sdb[…]` (args may themselves be escapes, expanded inside-out); leaves formatting escapes (`\f[] \c[] \E \n` …) for the renderer.

- [ ] Tests (value.rs): every range boundary above (`999_999` literal, `1_000_000` map self 0/0, `1_600_005`, `2_000_000`, `3_000_007`, `9_000_074`, `15_000_123`, `1_000_000_000 + 38_000_000 + 4_100 + 5` → user DB 38/41/5, `u32::MAX` → `Literal(-1)`).
- [ ] Tests (vars.rs): normal var round trip; CE self string slots 5..=9 hold text, others numbers; `ThisCeSelf` without `ctx.ce` → 0 and ignored write; DB read of missing row → 0; random in range with fixed seed.
- [ ] Tests (text.rs): `"\\f[\\cself[19]]\\cself[5]"` with cself19 = 24, cself5 = "Hi" → `"\\f[24]Hi"`; `\v[3]`; unknown `\zz` kept.
- [ ] Implement; commit `feat(vm): add value references, variable store and text expansion`.

### Task 3: VM interpreter — threads and control flow

**Files:** `crates/wolf-vm/src/{thread.rs,interp.rs,host.rs,lib.rs}`.

**Produces:**
- `pub trait Host` (later tasks add methods with default no-op bodies): `fn buttons(&self) -> Keys`, `fn picture(&mut self, cmd: PictureCmd)`, `fn picture_info(&self, num: i32, field: u32) -> i32`, `fn message(&mut self, text: String)`, `fn message_open(&self) -> bool`, `fn choices(&mut self, items: Vec<String>, cancel: Option<usize>)`, `fn choice_result(&mut self) -> Option<ChoiceResult>`, `fn transfer(&mut self, t: Transfer)`, `fn quit(&mut self)`.
- `pub struct Script = Arc<[wolf_data::Command]>`; `pub struct Thread` (call stack of `Frame { script, pc, loops, ctx }`, wait state); `pub enum Step { Running, Waiting, Done }`.
- `pub struct Vm { vars: Vars, common: Vec<Arc<CommonEvent>> by id, … }`: `Vm::new(&Project)`, `vm.spawn(script, ctx) -> ThreadId`, `vm.call_common(id, args) -> Thread`, `vm.run(&mut Thread, &mut dyn Host) -> Step` (runs until wait/end, budget-capped), `vm.tick_common(&mut dyn Host)` (auto/parallel common events: start when condition holds, step running ones).
- Commands: 0, 99, 103, 106, 111, 112, 121, 122, 124 (picture kind + logged others), 170/171/176/179/498, 172, 180, 210/211/300, 212/213, 250, 401/420/421/499.

- [ ] Tests (one script per behavior, built from `Command` literals): if/else picks the right branch; nested if inside loop; `179` runs N times and `171` breaks; `176` restarts; `213` jumps to label; `180 [3]` waits exactly 3 `run` calls; `172` ends; `121` all assign ops and calc ops incl. `/0 → 0`; range form; `122` literal/+=/number-to-text; `250` read user DB string into cself5 and write changeable DB number; `210` passes numbers + string ref + return value; recursion depth cap; infinite loop yields with budget.
- [ ] Implement; commit `feat(vm): interpret control flow, variables and common event calls`.

### Task 4: VM effect commands

**Files:** `crates/wolf-vm/src/{effects.rs,host.rs,interp.rs}`.

**Produces:** `pub struct PictureCmd { op: PicOp, num: i32, time: u32, kind: PicKind, source: String, div: (i32, i32), pattern: i32, opacity: i32, pos: (i32, i32), zoom: i32, angle: i32, anchor: Anchor, blend: u8, range_end: Option<i32> }` (`PicOp { Show, Move, Erase }`, `PicKind { File, Text, Window }`, `Anchor { TopLeft, Center, BottomLeft, TopRight, BottomRight }`); `pub struct Keys` bitflags (UP, DOWN, LEFT, RIGHT, CONFIRM, CANCEL, SUB) ; `pub struct Transfer { target: i32, map: i32, x: i32, y: i32 }`; `ChoiceResult { Picked(usize), Cancel }`.
- Commands: 150 (text source expanded with `text::expand`), 123 (wait flag → waits for a key, edge-triggered), 101 (expanded text; thread waits while `message_open`), 102 (waits for result, jumps to `401 [n]` / `421`), 130, 140 (debug log), 151/160/161/162/290 (debug log), 174/175 (→ `quit`), 220/221/222 (no saves yet: 221 loads 0 / "", others logged).

- [ ] Tests with a recording `Host`: show text picture carries expanded text and anchor TR from `0x3020`; erase with range; `124` picture width comes from `picture_info`; `123` with wait 0x80 waits until `Keys::CONFIRM` then stores 10; message blocks until closed; choices branch 2 and cancel branch; `175` calls `quit`.
- [ ] Implement; commit `feat(vm): emit picture, input, message and transfer effects`.

### Task 5: Text rendering

**Files:** `crates/wolf-runtime/src/text.rs`, `Cargo.toml` (fontdue, fontdb).

**Produces:** `pub struct Fonts` — `Fonts::load(files: &dyn Files, extra_dirs: &[&Path], family: &str) -> Fonts` (game root/`Data` font files first, then system fonts; falls back to any CJK-capable system face; `Fonts::empty()` draws nothing); `fn render(&self, text: &str, style: TextStyle) -> Option<Pixmap>` handling `\f[n]` size, `\c[n]` color (Wolf palette 0..=19, unknown → white), `\E` outline, `\n` / real newlines; `pub struct TextStyle { size: f32, color: [u8; 4], outline: bool }`.

- [ ] Tests (system font, skipped with a log line when none is found): `render("AB")` wider than `render("A")`; `\f[40]` taller than default 24; newline doubles height; `Fonts::empty().render(..)` is `None`.
- [ ] Gated test: reference game loads family `黒薔薇シンデレラ` from `kurobara-cinderella.ttf`.
- [ ] Implement; commit `feat(runtime): render text with game or system fonts`.

### Task 6: Pictures

**Files:** `crates/wolf-runtime/src/picture.rs`.

**Produces:** `pub struct Pictures` — `apply(&mut self, cmd: &PictureCmd, files, images, fonts)`, `update()` (one tick of tweens), `info(num, field) -> i32`, `draw(&self, target: &mut Pixmap)` (ascending number, anchor, opacity, zoom; angle ignored; blend add/sub via tiny-skia blend modes), window pictures drawn as 9-slice (equal thirds of the image) stretched to `div` size, file pictures with `div` split and `pattern` (1-based) cell.

- [ ] Tests: show then `update` ×N reaches target opacity when `time > 0` (fade in from 0); move tweens x linearly over `time`; erase with time fades then removes; anchor center places a 10×10 image at (x−5, y−5); `info(num, 2)` = drawn width (zoom applied); window 9-slice output size = requested size.
- [ ] Implement; commit `feat(runtime): show, move and erase pictures`.

### Task 7: Runtime runs events

**Files:** `crates/wolf-runtime/src/{runtime.rs,events.rs,message.rs,lib.rs}`.

**Produces:** `Runtime` owns `Vm`, `Pictures`, `Fonts`, map events state. Per tick: input edges → VM `Keys`; `vm.tick_common`; map event pages chosen (last page whose conditions hold); auto/parallel page threads; confirm (facing tile / same tile) and hero-touch threads; hero movement frozen while a non-parallel thread runs; teleport via `Transfer` (target −1 = hero, `map` −1 = same map); event sprites drawn from page graphic (same charachip rules as the hero); message window (bottom, `SystemFile` not used: dark translucent box) and choices list; `Runtime::quit_requested()`.

- [ ] Tests (synthetic map + project fixtures): auto page runs once and sets a var; page switch when its condition var changes; confirm on facing event starts its page; hero frozen during message; transfer moves hero; `175` → `quit_requested`.
- [ ] Gated test: reference game from start for 600 ticks pressing nothing → at least one picture shown, no panic.
- [ ] Implement; commit `feat(runtime): run map and common events`.

### Task 8: Host + verification

**Files:** `crates/wolf-host/src/{app.rs,main.rs}`, `README.md`.

- [ ] Host exits on `quit_requested`; window title = game title; font family from Game.dat, extra font dirs = game root.
- [ ] Manual: run reference game, screenshot the title screen after ~10 s and after pressing confirm; logs show unimplemented codes.
- [ ] README: events support and `RUST_LOG=wolf_vm=debug`; commit `feat(host): run game events from the title`.
