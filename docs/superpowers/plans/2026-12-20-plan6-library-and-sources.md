# Plan 6 — Game Library and WebAssembly Source Plugins Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Install Wolf games from a folder, a `.zip`/`.7z`, a URL, or a catalog served by a WebAssembly source plugin, with an itch.io plugin that works end to end, all driven from `wolf-tool`.

**Architecture:** New crate `wolf-library` installs games, using `wolf_archive::extract_game` for decryption, and keeps a JSON registry. New crate `wolf-plugin` hosts component-model plugins on wasmtime. It gives each plugin a sandboxed `http` import that is limited to the hosts in its manifest. Plugins live in a separate `plugins/` cargo workspace built for `wasm32-wasip2`: `itch` is the real one, and `testsrc` exists only for host tests. `wolf-tool` connects the two crates: a plugin resolves a URL, then the library installs from that URL.

**Tech Stack:**
- Host: wasmtime 51 and wasmtime-wasi 51 (component model)
- Plugins: wit-bindgen 0.64
- Network and files: ureq 3, zip 9, sevenz-rust2 0.28
- Supporting crates: dirs 7, serde + serde_json, toml 1, wildmatch 2
- Inside the itch plugin: quick-xml 0.42 and scraper 0.29
- Test-only: tiny_http, as a local file server

**Spec:** `docs/superpowers/specs/2026-12-20-library-and-sources-design.md` (main spec `2026-12-19-wolf-player-design.md`)

## Global Constraints

- Code:
  - Edition 2024, `unsafe_code = forbid` (workspace lints), clippy `unwrap_used = warn`.
  - Gate: `cargo clippy --workspace --all-targets -- -D warnings`, checking `${PIPESTATUS[0]}` when piping.
  - No `cargo fmt`.
- Logging through `tracing` only.
- Prefer existing crates over hand-rolled code.
- Commits:
  - One commit per feature, on `master`, with **no Co-Authored-By trailer**.
  - Do not touch git config.
- Gated tests:
  - Real-game tests are gated by `WOLF_TEST_EXTRACTED`.
  - Network tests are gated by `WOLF_TEST_NETWORK=1`.
- The plugin sandbox:
  - The only way out of a plugin is the `http` import: `https` only, host in `allowed_hosts`, no automatic redirects.
  - The WASI context is empty: no preopened dirs, no sockets, no env.
  - Fuel limit per call.
  - Response body capped at 16 MiB.
- The app never executes downloaded files. It only extracts them. `.exe` and `.dll` files are skipped by `extract_game` already.
- `.rar` and unknown archive types fail with a clear error.

## Review Focus

1. **Archive entries with `..` or absolute paths (zip slip).** Expected: the entry is rejected and nothing is written outside the temp dir. Tests `zip_slip_is_rejected` and `sevenz_slip_is_rejected` in Task 1.
2. **A plugin fetch that redirects to a host outside its allowlist.** Expected: the redirect is not followed and the 3xx response goes back to the plugin. Test `fetch_does_not_follow_redirects` in Task 3.
3. **An install that fails midway (bad archive, no game inside, download error).** Expected: no registry entry, no leftover dir in the library, and the temp dir is cleaned. Test `failed_install_leaves_library_unchanged` in Task 1.
4. **Archive with the game inside nested folders, or with stray files at the top.** Expected: the shallowest dir that looks like a Wolf game becomes the root. Test `finds_nested_game_root` in Task 1.
5. **An itch CDN link that expires after 60 s.** Expected: the CLI downloads right after `resolve` with no interaction in between, and an expired link gives a readable HTTP error. Covered by the order of calls in Task 5. Error text test `download_http_error_is_readable` in Task 2.

---

### Task 1: `wolf-library` — install from a folder or archive, registry, list, remove

**Files:**
- Create:
  - `crates/wolf-library/Cargo.toml`
  - `crates/wolf-library/src/lib.rs`
  - `src/library.rs`
  - `src/unpack.rs` (zip/7z to a dir, plus game-root detection)
  - `src/error.rs`
- Modify: root `Cargo.toml` (workspace deps: zip, sevenz-rust2, dirs, serde, serde_json, ureq, tiny_http, wolf-library path).

**Interfaces:**
- Produces:
  - `pub struct Library` with `Library::open(root: &Path) -> Result<Library, LibraryError>`.
    - Creates `root` and reads `root/library.json`. A missing file means an empty library.
  - `pub fn default_root() -> Option<PathBuf>`, which returns `dirs::data_dir()/yellow-wolf/games`.
  - `pub struct Installed { pub id: String, pub title: String, pub source: String, pub version: Option<String>, #[serde(default)] pub cover: Option<String>, pub installed_at: u64 }` (serde). `installed_at` is unix seconds. `cover` is a path relative to the library root (`covers/<id>.<ext>`); Task 1 always leaves it `None`, Task 2 fills it.
  - `pub struct Origin { pub source: String, pub version: Option<String>, pub id_hint: Option<String>, pub cover: Option<String> }` (`cover` = image URL, used by Task 2).
    - `source` is a free text such as `"local:<path>"`, `"url:<url>"` or `"itch:<game id>"`.
  - `Library::install_path(&mut self, path: &Path, origin: Origin, key: &KeySpec, progress: &mut dyn FnMut(&str)) -> Result<Installed, LibraryError>`.
    - Takes a dir, `.zip` or `.7z`.
  - `Library::games(&self) -> &[Installed]`, `Library::game_dir(&self, id: &str) -> PathBuf`, `Library::remove(&mut self, id: &str) -> Result<(), LibraryError>`.
  - `pub enum LibraryError`, a thiserror type with these variants:
    - `Io`, `Archive(ArchiveError)`, `UnsupportedArchive(String)`, `UnsafePath(String)`
    - `NoGame` (with the hint "no Data folder or Data.wolf found")
    - `NotFound(String)`, `Registry(serde_json::Error)`, `Http(String)`
- Rules for ids, titles and failures:
  - The id is a slug (lowercase ASCII alphanumerics and `-`) of `id_hint`, or of the archive or folder stem.
    - If the id is taken, append `-2`, `-3`, and so on.
  - The title comes from `GameInfo::from_bytes(Data/BasicData/Game.dat)` of the installed dir.
    - When parsing fails, fall back to the stem and log `tracing::warn`.
  - Install order:
    1. Unpack into `tempfile::tempdir_in(root)`.
    2. Find the root.
    3. Run `extract_game(found_root, root/<id>, key, progress)`.
    4. Check that `root/<id>/Data/BasicData/Game.dat` exists. If not, remove the dir and return `NoGame`.
    5. Write the registry atomically: a temp file, then rename.

- [ ] **Step 1: Write the failing tests** (`crates/wolf-library/src/library.rs` tests module).
  - Use a helper `fake_game(dir)` that writes `Data/BasicData/Game.dat` (arbitrary bytes), `Data/MapData/a.mps` and `Game.ini`.
  - Use zip fixtures built in-test with the `zip` writer.

```rust
#[test] fn installs_from_folder() {
    // lib.install_path(game_dir, origin(id_hint "My Game")) → id "my-game", files under root/my-game/Data/BasicData/Game.dat,
    // games().len()==1, title falls back to "My Game" stem-derived text (fake Game.dat does not parse)
}
#[test] fn installs_from_zip_with_nested_root() { /* zip: "pack/readme.txt", "pack/Game v1/Data/BasicData/Game.dat" → installed */ }
#[test] fn finds_nested_game_root() { /* unpack::find_game_root picks shallowest dir having Data/ (with BasicData or *.wolf) or Data.wolf */ }
#[test] fn zip_slip_is_rejected() { /* entry "../evil.txt" → Err(UnsafePath), no file outside temp */ }
#[test] fn sevenz_slip_is_rejected() { /* same with a .7z built via sevenz_rust2 writer */ }
#[test] fn rar_is_unsupported() { /* file "x.rar" → Err(UnsupportedArchive) */ }
#[test] fn failed_install_leaves_library_unchanged() { /* zip without a game → Err(NoGame); games() empty; root has only library.json (or nothing) */ }
#[test] fn registry_survives_reopen() { /* install, drop, Library::open again → same games */ }
#[test] fn duplicate_ids_get_suffix() { /* install same folder twice → "my-game", "my-game-2" */ }
#[test] fn remove_deletes_dir_and_entry() { /* remove("my-game") → dir gone, games() empty; remove unknown → Err(NotFound) */ }
```

- [ ] **Step 2: Run** `cargo test -p wolf-library`. Expected: compile failure (crate missing), then failures.
- [ ] **Step 3: Implement.**
  - Zip: use `ZipArchive` with `enclosed_name()`. `None` means `UnsafePath`.
  - 7z: use `sevenz_rust2::decompress_with_extract_fn`. Reject entry names with `..` components or absolute paths before writing.
  - Detect the archive type by extension (case-insensitive), with magic bytes as a fallback (`PK\x03\x04`, `7z\xBC\xAF\x27\x1C`).
- [ ] **Step 4: Add a gated real-game test** `installs_reference_game`, gated by `WOLF_TEST_EXTRACTED`. It installs from the extracted folder into a tempdir. Expected title: the reference game's title, not the stem.
- [ ] **Step 5: Run** `cargo test -p wolf-library`, the same with `WOLF_TEST_EXTRACTED=D:/app/games/mgdb-extracted`, then clippy. Expected: all pass, clippy exit 0.
- [ ] **Step 6: Commit** `feat(library): install games from folders and archives`.

### Task 2: `wolf-library` — install from URL

**Files:**
- Create: `crates/wolf-library/src/download.rs`
- Modify: `src/library.rs`

**Interfaces:**
- Consumes: Task 1 `install_path`.
- Produces:
  - `pub struct Fetch { pub url: String, pub file_name: Option<String>, pub headers: Vec<(String, String)> }`
  - `Library::install_url(&mut self, fetch: &Fetch, origin: Origin, key: &KeySpec, progress: &mut dyn FnMut(&str)) -> Result<Installed, LibraryError>`
  - `Library::cover_path(&self, id: &str) -> Option<PathBuf>`: absolute path of the stored cover, if any.
- Rules:
  - `https` and `http` are allowed. Here the user chose the URL, or a plugin resolved it.
  - Redirects are followed (ureq default) and the given headers are sent.
  - The body is streamed into a temp file in `root`.
  - The file name comes from `file_name`, else from the last URL path segment, else `download.zip`.
  - Then `install_path` runs on that file.
  - Progress reports every 1 MiB.
  - A non-2xx status gives `Http(format!("HTTP {status} for {url}"))`.
- Cover rules (apply to both `install_path` and `install_url`, after the game is installed and before the registry write):
  - When `origin.cover` is `Some(url)`: GET it (only `https`; tests use a test-only flag/agent hook that allows `http://127.0.0.1`), read at most 5 MiB.
  - `Content-Type` must be `image/png`, `image/jpeg`, `image/gif` or `image/webp`; the extension comes from it (`png`, `jpg`, `gif`, `webp`).
  - Write to `root/covers/<id>.<ext>` and set `Installed.cover = Some("covers/<id>.<ext>")`.
  - Any cover failure logs `tracing::warn` and leaves `cover = None`; the install still succeeds.
  - `remove` also deletes the cover file.

- [ ] **Step 1: Write the failing tests.** `tiny_http` serves on `127.0.0.1:0` from a thread.

```rust
#[test] fn installs_from_url() { /* server returns the fake-game zip at /g.zip → installed, source kept as given */ }
#[test] fn download_http_error_is_readable() { /* server 403 → Err(Http(s)) with s containing "403" and the URL; library unchanged */ }
#[test] fn sends_given_headers() { /* server asserts header "X-Test: 1" received */ }
#[test] fn installs_cover_from_origin() { /* origin.cover = server /c.png (image/png) → root/covers/<id>.png exists, Installed.cover == Some("covers/<id>.png"), cover_path is Some */ }
#[test] fn cover_failure_keeps_game() { /* cover URL 404 → install Ok, cover None */ }
#[test] fn non_image_cover_is_skipped() { /* cover served as text/html → install Ok, cover None, no file in covers/ */ }
#[test] fn remove_deletes_cover() { /* install with cover, remove → covers/<id>.png gone */ }
```

- [ ] **Step 2: Run** `cargo test -p wolf-library`. Expected: FAIL (`install_url` and the cover handling are missing).
- [ ] **Step 3: Implement.** Use `ureq::Agent` with default config and `http_status_as_error(false)`, so the status can be mapped to the error itself.
- [ ] **Step 4: Run** the crate tests and clippy. Expected: pass.
- [ ] **Step 5: Commit** `feat(library): install games from a URL and fetch covers`.

### Task 3: WIT interface and `wolf-plugin` host

**Files:**
- Create:
  - `plugins/wit/source.wit` (exactly the spec's sketch, package `wolf:source@0.1.0`)
  - `plugins/Cargo.toml` (`[workspace] members = ["itch", "testsrc"]`, resolver 3)
  - `plugins/testsrc/{Cargo.toml, src/lib.rs}` (cdylib)
  - `plugins/.gitignore` (`target/`)
  - `crates/wolf-plugin/{Cargo.toml, src/lib.rs, src/host.rs, src/manifest.rs, src/transport.rs}`
- Modify: root `Cargo.toml`.
  - Add workspace deps: wasmtime, wasmtime-wasi, toml, wildmatch, serde.
  - Add `exclude = ["plugins"]` to `[workspace]`.

**Interfaces:**
- Produces:
  - `pub struct Manifest { pub id: String, pub name: String, pub version: String, pub allowed_hosts: Vec<String> }`, parsed by `Manifest::parse(&str)`.
  - `pub trait Transport: Send { fn send(&mut self, req: HttpRequest) -> Result<HttpResponse, String>; }`
    - `HttpRequest` has `method`, `url`, `headers` and `body`. `HttpResponse` has `status`, `headers` and `body`. These are the crate's own plain types.
  - `pub struct UreqTransport`: a per-instance `ureq::Agent` with its cookie jar and `max_redirects(0)`, statuses not treated as errors, and a 16 MiB read limit.
  - `pub struct Source`:
    - `Source::load(wasm: &[u8], manifest: Manifest, transport: Box<dyn Transport>) -> Result<Source, PluginError>`
    - `Source::catalog(&mut self, page: u32) -> Result<Vec<Game>, PluginError>`
    - `Source::files(&mut self, game_id: &str) -> Result<Vec<File>, PluginError>`
    - `Source::resolve(&mut self, game_id: &str, file_id: &str) -> Result<Download, PluginError>`
    - `Game`, `File` and `Download` are re-exported from the bindgen types or mirrored as plain structs (implementer's choice; keep them `pub` with readers).
  - `pub fn discover(dirs: &[PathBuf]) -> Vec<(PathBuf, Manifest)>`: finds `*.toml` next to a same-stem `*.wasm`.
  - `pub enum PluginError`: `Load(String)`, `Plugin(String)` (the plugin's own `Err`), `Trap(String)` (including fuel exhaustion).
- Rules for the `http` import:
  1. Parse the URL. Anything but `https` gives `Err("only https is allowed")`.
  2. A host that matches no `allowed_hosts` pattern (wildmatch, case-insensitive) gives `Err("host <h> not allowed")`.
  3. Otherwise the request goes to the transport.
- Execution limits: refill fuel to `1_000_000_000` before each export call. The WASI context is built with no preopens, no env and no network.
- `testsrc` plugin behavior, controlled by arguments:
  - `catalog(0)` fetches `https://allowed.test/list` and returns one game whose title is the response body.
  - `catalog(1)` fetches `https://other.test/` and returns the error from `fetch`.
  - `catalog(2)` loops forever.
  - `catalog(3)` fetches `http://allowed.test/` (not https).
  - `files` returns `Ok(vec![])`. `resolve` returns `Err("nope")`.

- [ ] **Step 1: Write the failing tests** (`crates/wolf-plugin/tests/host.rs`).
  - A helper `testsrc_wasm()` runs `cargo build --release --target wasm32-wasip2 --manifest-path plugins/testsrc/Cargo.toml` once (`OnceLock`) and reads `plugins/target/wasm32-wasip2/release/testsrc.wasm`.
  - A `FakeTransport` records requests and returns a canned body.

```rust
#[test] fn catalog_uses_allowed_fetch() { /* manifest allowed_hosts ["allowed.test"]; catalog(0) → title == canned body; FakeTransport saw GET https://allowed.test/list */ }
#[test] fn disallowed_host_is_refused() { /* catalog(1) → Err(Plugin(msg)) with msg containing "not allowed"; transport saw nothing */ }
#[test] fn http_scheme_is_refused() { /* catalog(3) → msg contains "only https" */ }
#[test] fn runaway_plugin_is_stopped() { /* catalog(2) → Err(Trap(_)) */ }
#[test] fn plugin_error_is_returned() { /* resolve("a","b") → Err(Plugin("nope")) */ }
#[test] fn wildcard_hosts_match_subdomains() { /* unit test on the matcher: "*.itch.io" matches "kobato-games.itch.io", not "itch.io.evil.com" */ }
#[test] fn discover_pairs_manifest_and_wasm() { /* tempdir with a.toml + a.wasm, b.toml alone → only a */ }
#[test] fn fetch_does_not_follow_redirects() { /* UreqTransport against tiny_http (plain http, transport-level test bypassing the scheme check): 302 Location elsewhere → HttpResponse.status == 302 */ }
```

- [ ] **Step 2: Run** `cargo test -p wolf-plugin`. Expected: FAIL (crate missing).
- [ ] **Step 3: Implement.**
  - Host side:
    - `wasmtime::component::bindgen!({ path: "../../plugins/wit", world: "source" })`.
    - Store state holds `WasiCtx`, `ResourceTable`, the manifest and the transport. Implement the generated `http` Host trait on the state.
    - Link WASI with `wasmtime_wasi::p2::add_to_linker_sync`. Check the exact module path and the view trait against wasmtime 51 docs.
    - `Config::consume_fuel(true)`.
  - Plugin side: `wit_bindgen::generate!({ path: "../wit", world: "source" })` plus `export!`.
- [ ] **Step 4: Run** the tests and clippy (workspace). Then run `cargo build --release --target wasm32-wasip2` in `plugins/`. Expected: pass, clippy exit 0.
- [ ] **Step 5: Commit** `feat(plugin): host wasm source plugins with a sandboxed http import`.

### Task 4: itch.io plugin

**Files:**
- Create:
  - `plugins/itch/{Cargo.toml, src/lib.rs, src/parse.rs}`
  - `plugins/itch/itch.toml` (manifest)
  - `plugins/itch/tests/fixtures/{feed.xml, game.html, download.html}`, trimmed from real responses
  - `plugins/build.sh`: builds release and copies `itch.wasm` + `itch.toml` to `plugins/dist/`, which is committed so the CLI works without the wasm target

**Interfaces:**
- Consumes: the Task 3 WIT world `source`.
- Produces a plugin with `id = "itch"`, `allowed_hosts = ["itch.io", "*.itch.io", "*.r2.cloudflarestorage.com"]`, and these exports:
  - `catalog(page)`:
    - Fetches `https://itch.io/games/free/tag-wolf-rpg-editor.xml?page={page+1}`.
    - Maps each `<item>` to a `game`:
      - `id` = `link`, the game URL, used as the stable id.
      - `title` = `plainTitle`; `author` = the subdomain of the link; `cover` = `imageurl`; `page` = `link`.
      - `platforms` = the child tag names of `<platforms>` whose text is `yes`.
      - `version` = none.
    - Items whose `price` is not `$0.00` are skipped.
  - `files(game_id)`:
    1. GET the game page and take `csrf_token` (`input[name=csrf_token]` value) and the `Set-Cookie` cookie. The transport jar keeps cookies, so the plugin only reads the csrf token.
    2. POST `<game>/download_url` with form `csrf_token`. The JSON `url` field is the download page. No `url` gives `Err("paid or unavailable game")`.
    3. GET the download page and map each `.upload` to a `file`:
       - `id` = `data-upload_id` of `.download_btn`
       - `name` = `.upload_name .name` title
       - `size` = parsed from `.file_size` text (`29 MB`, `1.2 kB`)
       - `platforms` = the `.download_platforms .icon` titles mapped to `windows`, `osx`, `linux` and `android`
    4. Cache the download page URL and its csrf token per game in the plugin's memory for `resolve`.
  - `resolve(game_id, file_id)`:
    - If the cache is cold, run the `files` flow first.
    - POST `<game>/file/<file_id>` with form `csrf_token`, headers `X-Requested-With: XMLHttpRequest` and `Referer: <download page>`.
    - The JSON `url` field becomes `download { url, file-name = the cached name of that file, headers = [] }`.
- Rule: parsing lives in `parse.rs` as plain functions (`parse_feed`, `parse_csrf`, `parse_uploads`, `parse_size`, `json_url`), so it compiles and is tested natively. Only `lib.rs` uses the bindings (`#[cfg(target_family = "wasm")]`).

- [ ] **Step 1: Write the failing tests** (`plugins/itch/src/parse.rs` tests, run natively with `cargo test` in `plugins/`).

```rust
#[test] fn feed_lists_free_games() { /* fixture feed.xml → >=1 game; first has title, link starting "https://", platforms contains "windows" where <windows>yes</windows> */ }
#[test] fn feed_skips_paid_items() { /* inline item price "$4.99" → not listed */ }
#[test] fn csrf_from_game_page() { /* game.html → Some(token) non-empty */ }
#[test] fn uploads_from_download_page() { /* download.html → [("9013385","dungeon5min.zip",~29 MB,["windows"]), ("9013405","Credits.txt",~1.2 kB,[])] */ }
#[test] fn sizes_parse() { /* "29 MB"→29*1024*1024, "1.2 kB"→1228, "3 GB", garbage→None */ }
#[test] fn json_url_reads_escaped_url() { /* r#"{"url":"https:\/\/a.itch.io\/x"}"# → "https://a.itch.io/x"; r#"{"errors":["x"]}"# → None */ }
```

- [ ] **Step 2: Run** `cargo test --manifest-path plugins/Cargo.toml -p itch`. Expected: FAIL.
- [ ] **Step 3: Implement** `parse.rs` and the `lib.rs` glue. Run `plugins/build.sh` and commit `plugins/dist/itch.{wasm,toml}`.
- [ ] **Step 4: Add the gated network test** `crates/wolf-plugin/tests/itch_live.rs` with `WOLF_TEST_NETWORK=1`:
  - Load `plugins/dist/itch.wasm` with `UreqTransport`.
  - `catalog(0)` is non-empty. `files(id)` of the game whose page ends in `/the-princess-rescues-the-heros` lists `Credits.txt`.
  - `resolve` for it returns a URL. A ureq GET of that URL returns 1–4 kB.
- [ ] **Step 5: Run** the native plugin tests, `cargo test -p wolf-plugin` (plain and with `WOLF_TEST_NETWORK=1`), and clippy (workspace and `plugins/`). Expected: pass.
- [ ] **Step 6: Commit** `feat(plugins): itch.io source plugin`.

### Task 5: `wolf-tool` commands and README

**Files:**
- Modify: `crates/wolf-tool/{Cargo.toml, src/main.rs}`, `README.md`.
- Create: `crates/wolf-tool/src/library_cmd.rs`.

**Interfaces:**
- Consumes: Tasks 1–4.
- Produces these subcommands. All take the global `--library <dir>` (default `wolf_library::default_root()`) and `--plugins <dir>` (repeatable; defaults `<data_dir>/yellow-wolf/plugins` and `<exe dir>/../../plugins/dist`, plus `plugins/dist` relative to the cwd).
  - `sources`: lists the plugins (`id  name  version`).
  - `catalog <source> [--page N]`: prints `id  title  author  platforms  cover`.
  - `files <source> <game-id>`: prints `id  name  size  platforms`.
  - `install <path|url>`:
    - Arguments starting with `http://` or `https://` go to `install_url`, the rest to `install_path`.
    - Takes `--key <string>` and `--cover <url>` (sets `Origin.cover`). Prints the id and title.
  - `install --source <id> --game <game-id> [--file <file-id>]`:
    - Without `--file`, it picks the first file whose platforms include `windows`, else the first `.zip`/`.7z`. Otherwise it errors and lists the files.
    - It then calls `resolve` and **immediately** `install_url`, with origin `source = "<id>:<game-id>"` and `cover` = the game's `cover` (looked up by scanning catalog pages until the id is found, max 5 pages; `--cover` overrides; not found → no cover).
  - `games`: prints `id  title  source  version  cover`.
  - `remove <id>`.

- [ ] **Step 1: Write the failing tests.**
  - A unit test in `library_cmd.rs`, `pick_file_prefers_windows`. It takes a list of files and expects the windows `.zip` to be chosen. With no windows or archive file it returns an error listing the names.
- [ ] **Step 2: Run** `cargo test -p wolf-tool`. Expected: FAIL.
- [ ] **Step 3: Implement the commands** and update the README.
  - The README gets a new section "Installing games": local, URL, sources; how to build plugins (`plugins/build.sh`); the sandbox rules.
- [ ] **Step 4: Run the manual end-to-end check.**
  - Run `cargo run -p wolf-tool -- --library <tmp> install <mgdb zip or extracted dir>`, then `games`.
  - With network, run `catalog itch`, then `install --source itch --game https://kobato-games.itch.io/the-princess-rescues-the-heros`, then `games`. Then run `wolf-host` on the installed dir for a few seconds, or `--snapshot`.
  - Expected: the game is installed, its title comes from Game.dat, the itch install has `covers/<id>.<ext>`, and the host starts it.
- [ ] **Step 5: Run** the full `cargo test --workspace` (plain and both gates) and clippy. Expected: green.
- [ ] **Step 6: Commit** `feat(tool): manage the game library and sources from the CLI`.
