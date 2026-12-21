# yellow-wolf

Generic player for games made with Wolf RPG Editor, written in Rust. Target: Android
(desktop is used for development and testing, with an on-screen virtual gamepad).

| Crate | Role |
|---|---|
| `wolf-archive` | Read/decrypt `.wolf` archives, extract games |
| `wolf-vfs` | Case-insensitive access to an installed game's files |
| `wolf-data` | Parsers for Wolf data formats |
| `wolf-vm` | Event interpreter |
| `wolf-runtime` | Game state, frame loop; describes each frame as a scene of draws (CPU rasterizer for tests and snapshots) |
| `wolf-audio` | Audio decoding and mixing |
| `wolf-library` | Install games (folder, .zip, .7z, URL), registry, covers |
| `wolf-plugin` | Host for WebAssembly source plugins (wasmtime, sandboxed http) |
| `wolf-sources` | Glue between plugins and the library, shared by the CLI and the launcher |
| `wolf-host` | Runtime window (winit + wgpu + cpal): draws the scene on the GPU, input, phone-style touch controls |
| `wolf-launcher` | GPUI Kit launcher: library with covers, install, browse sources, play |
| `wolf-tool` | CLI: diagnostics, game library and sources |

## Usage

```sh
# unpack a game once (the player only reads loose files)
cargo run -p wolf-tool -- extract "path/to/Game" path/to/extracted
# play it: starts at the game's initial position
cargo run --release -p wolf-host -- path/to/extracted
# start elsewhere, with a hero chip when the game sets none
cargo run --release -p wolf-host -- path/to/extracted --map 10 --at 10,10 --hero CharaChip/c_01.png
# draw a whole map to a PNG
cargo run -p wolf-tool -- render path/to/extracted --map 10 --out map.png
# list the commands of a common event or of a map's events
cargo run -p wolf-tool -- events path/to/extracted --common 551
# run 15 s without a window, pressing confirm at 10 s, and save the frame
cargo run --release -p wolf-host -- path/to/extracted --snapshot shot.png --ticks 900 --press 600
```

### Events

Map and common events run in `wolf-vm`: variables, strings, the three databases,
conditions, loops, labels, waits, common event calls with arguments and return
values, auto/parallel/confirm/touch triggers, pictures (file, text and window;
show, move, erase), key input, messages, choices, transfers and end game. Text is
drawn with the game font (looked up in the game folder, then in the system fonts).
Commands not implemented yet (saves, menus...) are skipped; each one is
logged once at debug level: `RUST_LOG=info,wolf_vm=debug`.

### Audio

`wolf-audio` plays BGM, BGS and SE with [kira](https://crates.io/crates/kira)
(symphonia decodes OGG, MP3 and WAV; cpal drives the output, Android included).
Sounds come from the sound command (by system-DB list row, variable or file name),
the map settings table, and the choice window (system variables 17–19). The volume
correction variables 100–102 apply. MIDI is not supported: such files are logged and
skipped. Without an output device the game runs silent; `--mute` turns sound off.
In a `--snapshot` run sounds are only logged: `RUST_LOG=info,wolf_host=debug`.

Keys: arrows move, Z/Enter/Space confirm, X/Esc cancel, C menu, Shift.

The window opens shaped like a phone held sideways (20:9), with translucent controls over
the game:

- **Joystick** (bottom left): drag it to move.
- **A** confirm, **B** cancel, **⇧** shift (bottom right).
- **≡** menu, **⏩** fast forward while held, **👁** hide or show the controls (top).

With the controls hidden, a tap anywhere confirms. Touch is multi-touch; the mouse acts
as one finger. `--no-touch-overlay` turns the controls off. `--snapshot-controls` draws
them in a snapshot, and `--press TICK[-END][:BUTTON]` holds buttons during one.

Frames are drawn on the GPU (wgpu): each image is uploaded once and draws are batched,
about 0.3 ms per frame on the Monster Girls Dice Board title against 20 ms for the old CPU
path. `--snapshot` still uses the CPU rasterizer. GPU tests: `WOLF_TEST_GPU=1
WOLF_TEST_EXTRACTED=<game> cargo test -p wolf-host` compares both on a real frame.

Logs go through
`tracing`; set `RUST_LOG` (e.g. `RUST_LOG=debug`) to change the level.

## Installing games

`wolf-tool` keeps a game library (default: the user data folder, `yellow-wolf/games`;
change it with `--library DIR`). Installing unpacks, decrypts and checks the game, and
registers it in `library.json`; a failed install leaves the library unchanged.

```sh
# from a game folder, a .zip/.7z, or a URL (--key when the archive key is not detected)
wolf-tool install path/to/game.zip
wolf-tool install https://example.com/game.zip --cover https://example.com/cover.png
# from a source plugin
wolf-tool sources
wolf-tool catalog itch --page 0
wolf-tool files itch https://kobato-games.itch.io/the-princess-rescues-the-heros
wolf-tool install --source itch --game https://kobato-games.itch.io/the-princess-rescues-the-heros
wolf-tool games
wolf-tool remove the-princess-rescues-the-heros
wolf-host <library>/the-princess-rescues-the-heros
```

`.rar` and other archive types are refused. Executables in a game are never copied or run.
A cover (https, png/jpeg/gif/webp, up to 5 MiB) is saved in `covers/<id>.<ext>` when the
source lists one or `--cover` is given; a cover that fails to download only logs a warning.

### Source plugins

A source is a WebAssembly component (`wasm32-wasip2`) implementing the `source` world of
[`plugins/wit/source.wit`](plugins/wit/source.wit): `catalog`, `files` and `resolve`. Next
to `<id>.wasm` sits a manifest `<id>.toml` with `id`, `name`, `version` and
`allowed_hosts`. Plugins are looked up in the user data folder (`yellow-wolf/plugins`) and
in `plugins/dist`, or in the folders given with `--plugins`.

The sandbox: the only way out of a plugin is the `http` import, which allows `https` only,
to hosts matching `allowed_hosts` (`*` wildcards), and never follows redirects. WASI has no
files, sockets or environment. Each call has a fuel limit and responses are capped at
16 MiB. The plugin only finds the download link; the app downloads the game itself.

The `itch` plugin lists the free games tagged `wolf-rpg-editor` on itch.io (paid games are
skipped). Build the plugins with `plugins/build.sh` (needs `rustup target add
wasm32-wasip2`); the built `itch.wasm` is committed in `plugins/dist`.

### Launcher

```sh
cargo build -p wolf-host -p wolf-launcher
cargo run -p wolf-launcher
```

- **Biblioteca**: installed games with their covers, newest first. A card opens a side panel
  with **Jogar** (starts the `wolf-host` next to the launcher executable) and **Remover**.
  **Arquivo…**, **Pasta…** and **URL…** install a `.zip`/`.7z`, a folder or a link. When the
  `.wolf` key is not detected, a dialog asks for it and retries.
- **Explorar**: the catalog of each source plugin, with covers (cached in
  `<library>/cache/covers`), paginated. **Instalar** picks the Windows archive like
  `wolf-tool install --source`; when nothing fits, it lists the files to choose from.

`WOLF_LIBRARY` and `WOLF_PLUGINS` override the library folder and the plugin folder.

## Tests

`cargo test --workspace`. Tests against a real game run only when their variable is set;
otherwise they are skipped:

- `WOLF_TEST_GAME`: the original game folder (with `Data/*.wolf`).
- `WOLF_TEST_EXTRACTED`: the same game after `wolf-tool extract` (loose `Data/`).
- `WOLF_TEST_NETWORK=1`: live itch.io check of the built `itch` plugin.

The plugin host tests build `plugins/testsrc` for `wasm32-wasip2`; the itch parsing
tests run with `cargo test --manifest-path plugins/Cargo.toml`.
No game content is part of this repository.
