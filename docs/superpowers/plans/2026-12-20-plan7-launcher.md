# Launcher GPUI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A GPUI Kit desktop launcher that lists installed games with covers, installs from file/folder/URL or from a source plugin's catalog, starts games in `wolf-host`, and removes them.

**Architecture:** A new `wolf-sources` crate holds the glue shared by `wolf-tool` and the launcher (plugin discovery, `pick_file`, install from a source). `wolf-library` gains a catalog-cover cache and a "needs key" query. `wolf-launcher` becomes a lib + bin: plain state types tested with `#[test]`, GPUI views tested with `#[gpui_kit::test]`. Blocking work (download, unpack, plugin calls) runs in `cx.background_spawn`; progress crosses back over an `async-channel`.

**Tech Stack:** Rust 2024, gpui-kit 1.0.0, wolf-library, wolf-plugin, async-channel 2, tracing.

**Spec:** `docs/superpowers/specs/2026-12-20-launcher-design.md` (plus `2026-12-20-library-and-sources-design.md`, `2026-12-19-wolf-player-design.md`).

## Global Constraints

- gpui-kit `1.0.0` only in `wolf-launcher`; applications depend on `gpui-kit` alone for GPUI (`use gpui_kit::...`).
- Edition 2024, `unsafe_code = forbid`, clippy `unwrap_used = warn`; gate: `cargo clippy --workspace --all-targets -- -D warnings`.
- Logging via `tracing` only. Libraries over hand-written code.
- Commits on `master`, one per feature, **no Co-Authored-By trailer**. No subagents.
- Catalog covers: https only, ≤ 5 MiB, png/jpeg/gif/webp, stored in `<library>/cache/covers/<hash>.<ext>`; failure → placeholder.
- One install at a time; install buttons disabled while one runs.
- `wolf-host` is found next to the launcher executable (`wolf-host` / `wolf-host.exe`).
- Env overrides for manual runs: `WOLF_LIBRARY` (library root), `WOLF_PLUGINS` (plugin dir).

## Review Focus

- Wrong archive key during an install → key dialog, retry with `KeySpec::KeyString`, not a dead-end error.
- Install fails midway (network, bad archive) → install state returns to idle, buttons re-enabled, error notification; no half game in the list.
- `wolf-host` binary missing → clear error notification, launcher keeps running.
- Catalog cover fetch fails or is not an image → placeholder, page still renders.
- Removing the selected game closes its panel; list refreshes from disk.

---

### Task 1: Library cover cache and key query

**Files:** Modify `crates/wolf-library/src/download.rs`, `library.rs`, `error.rs`.

**Interfaces:**
- Produces: `Library::cached_image(&self, url: &str) -> Result<PathBuf, LibraryError>` (absolute path; returns the existing file without network when already cached); `LibraryError::needs_key(&self) -> bool` (true for `Archive(WrongKey | ProKey(_) | UnsupportedCrypt{..})`); id `cache` reserved like `covers`.

- [ ] Step 1: failing tests in `download.rs` tests: `cached_image_downloads_once` (tiny_http serves a PNG, two calls → one request, same path under `cache/covers/`, ext `png`), `cached_image_rejects_non_image` (text/plain → `Err`), and in `library.rs` tests `cache_is_not_a_game_id` (hint "Cache" → id `cache-2`), `needs_key_flags_wrong_key`.
- [ ] Step 2: run `cargo test -p wolf-library`; expect compile failure (missing fns).
- [ ] Step 3: implement: factor the cover download into `fn download_image(&self, url, dir: &Path, stem: &str) -> Result<PathBuf, LibraryError>` shared with `try_fetch_cover`; cache stem = 16-hex FNV-1a 64 of the URL (stable across builds; write it, it is 6 lines); existing-file lookup by `<stem>.*`.
- [ ] Step 4: `cargo test -p wolf-library` passes.
- [ ] Step 5: commit `feat(library): cache catalog cover images and flag key errors`.

### Task 2: `wolf-sources` crate; `wolf-tool` uses it

**Files:** Create `crates/wolf-sources/{Cargo.toml,src/lib.rs}`; modify `crates/wolf-tool/src/library_cmd.rs`, `crates/wolf-tool/Cargo.toml`, root `Cargo.toml` (path dep).

**Interfaces:**
- Produces:
  - `pub trait GameSource: Send { fn id(&self) -> &str; fn name(&self) -> &str; fn catalog(&mut self, page: u32) -> Result<Vec<Game>, String>; fn files(&mut self, game: &str) -> Result<Vec<File>, String>; fn resolve(&mut self, game: &str, file: &str) -> Result<Download, String>; }` implemented for `wolf_plugin::Source`.
  - `pub struct Places { pub library: Option<PathBuf>, pub plugins: Vec<PathBuf> }` with `library_root() -> Result<PathBuf, String>`, `plugin_dirs()`, `plugins() -> Vec<(PathBuf, Manifest)>`, `load(id) -> Result<Box<dyn GameSource>, String>`.
  - `pub fn pick_file(files: &[File]) -> Result<&File, String>` (moved, same rule and message).
  - `pub fn find_listed(src: &mut dyn GameSource, game: &str, pages: u32) -> Option<Game>`.
  - `pub fn install_from_source(lib: &mut Library, src: &mut dyn GameSource, game: &str, file: &str, listed: Option<&Game>, key: &KeySpec, progress: &mut dyn FnMut(&str)) -> Result<Installed, String>` — resolve then download immediately; origin `"<source id>:<game>"`, cover and id_hint from `listed`. Errors keep `LibraryError` reachable: return `Result<Installed, InstallError>` where `pub enum InstallError { Source(String), Library(LibraryError) }` (thiserror) so the launcher can call `needs_key`.
- [ ] Step 1: move the three `pick_file` tests; add `install_from_source_uses_listed_cover_and_title` with a fake `GameSource` whose `resolve` points at a tiny_http server serving a zip built from a minimal game folder (reuse the helper pattern of wolf-library tests), asserting `installed.source == "fake:g1"` and the id from the listed title.
- [ ] Step 2: run, expect failure (crate missing).
- [ ] Step 3: implement; `wolf-tool` `library_cmd` keeps only printing/arg glue over `wolf_sources`.
- [ ] Step 4: `cargo test -p wolf-sources -p wolf-tool` passes; `cargo run -p wolf-tool -- sources` still lists `itch`.
- [ ] Step 5: commit `refactor(sources): share plugin and install glue between tool and launcher`.

### Task 3: Launcher window, navigation and library grid

**Files:** `crates/wolf-launcher/{Cargo.toml,src/main.rs,src/lib.rs,src/app.rs,src/library_page.rs,tests/ui.rs}`.

**Interfaces:**
- Produces: `pub struct Launcher` (root view) with `pub fn new(places: Places, window, cx) -> Self`; `pub enum Page { Library, Explore }`; `Launcher::page()`; card element ids `game-<id>`; nav ids `nav-library`, `nav-explore`; empty state id `library-empty`.
- [ ] Step 1: spike check — `gpui-kit = "1.0.0"` builds and opens a window on this machine (done before plan; record result in ledger).
- [ ] Step 2: UI test `lists_installed_games` (temp library with a hand-written `library.json` of two games, newest first: cards `game-b` then `game-a`), `shows_empty_state`, `navigates_to_explore`.
- [ ] Step 3: run, fail. Step 4: implement (sidebar + grid of cards; cover via `img(path)` else placeholder icon; `main.rs` builds `Places` from env/defaults and opens a 1100×720 window titled "Yellow Wolf").
- [ ] Step 5: `cargo test -p wolf-launcher` passes; commit `feat(launcher): window with library grid and navigation`.

### Task 4: Game panel — play and remove

**Files:** `src/library_page.rs`, `src/play.rs`, `tests/ui.rs`.

**Interfaces:**
- Produces: `pub fn host_path(exe_dir: &Path) -> Option<PathBuf>`; `pub fn play(host: &Path, game_dir: &Path) -> std::io::Result<std::process::Child>`; sheet buttons `play`, `remove`.
- [ ] Step 1: tests `host_path_finds_sibling` (temp dir with `wolf-host(.exe)`), `host_path_none_when_missing`; UI test `remove_asks_then_removes` (click card → sheet → `remove` → alert OK → card gone, folder deleted).
- [ ] Step 2–4: fail, implement (`Sheet` via `window.open_sheet`, `open_alert_dialog` with Danger "Remover"), pass.
- [ ] Step 5: commit `feat(launcher): play and remove games from a side panel`.

### Task 5: Install from file, folder or URL

**Files:** `src/install.rs` (state), `src/library_page.rs`, `tests/ui.rs`.

**Interfaces:**
- Produces: `pub enum Target { Path(PathBuf), Url(String) }`; `pub enum InstallState { Idle, Running(SharedString), }`; `pub fn run_install(root: &Path, target: &Target, key: &KeySpec, progress: &mut dyn FnMut(&str)) -> Result<Installed, LibraryError>` (blocking; opens the library fresh); launcher method `start_install(target, key, window, cx)` used by Explore too.
- Behavior: menu button `install` → items "Arquivo…" (`prompt_for_paths` files), "Pasta…" (directories), "URL…" (dialog with input id `url-input`, confirm `url-ok`). Error with `needs_key()` → dialog with input `key-input`, `key-ok` retries with `KeySpec::KeyString`. Success → notification + list reload; failure → error notification, state back to `Idle`.
- [ ] Step 1: tests `run_install_installs_folder` (synthetic game folder), `run_install_wrong_key_needs_key` (archive v8 with a custom key, KeySpec::Auto → `needs_key()`), UI test `url_install_adds_card` (tiny_http zip; type URL; `cx.run_until_parked()`; card appears; `install` re-enabled).
- [ ] Step 2–4: fail, implement, pass.
- [ ] Step 5: commit `feat(launcher): install games from a file, folder or URL`.

### Task 6: Explore sources

**Files:** `src/explore_page.rs`, `src/app.rs`, `tests/ui.rs`.

**Interfaces:**
- Consumes: `GameSource`, `pick_file`, `find_listed` (not needed: listed game is the clicked card), `install_from_source`, `Library::cached_image`.
- Produces: `Launcher::with_sources(places, sources: Vec<Box<dyn GameSource>>, window, cx)` for tests; ids `source-select`, `catalog-<game id>`, `catalog-install-<game id>`, `page-next`, `page-prev`, file chooser items `file-<file id>`.
- Behavior: shared source behind `Arc<Mutex<Box<dyn GameSource>>>`; catalog loads in background; covers fetched after the page arrives, one by one, each updating the grid; install picks with `pick_file`, else opens a dialog listing files.
- [ ] Step 1: UI tests with a fake source: `explore_lists_catalog`, `explore_install_picks_windows_file` (fake resolve → tiny_http zip; card appears in Library), `explore_asks_for_file_when_no_pick` (dialog shows `file-1`, `file-2`).
- [ ] Step 2–4: fail, implement, pass.
- [ ] Step 5: commit `feat(launcher): browse source catalogs and install from them`.

### Task 7: README and manual end-to-end

- [ ] Update README (crate table: `wolf-sources`, launcher usage, env vars).
- [ ] `cargo build -p wolf-host -p wolf-launcher`; run launcher with a scratch `WOLF_LIBRARY`; install the itch test game from Explore; Play opens wolf-host. Screenshot via PowerShell screen capture for the report.
- [ ] Full gate: `cargo test --workspace`, clippy gate.
- [ ] Commit `docs: launcher usage`.
