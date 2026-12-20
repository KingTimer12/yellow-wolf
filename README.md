# yellow-wolf

Generic player for games made with Wolf RPG Editor, written in Rust. Target: Android
(desktop is used for development and testing, with an on-screen virtual gamepad).

| Crate | Role |
|---|---|
| `wolf-archive` | Read/decrypt `.wolf` archives, extract games |
| `wolf-vfs` | Case-insensitive access to an installed game's files |
| `wolf-data` | Parsers for Wolf data formats |
| `wolf-vm` | Event interpreter |
| `wolf-runtime` | Game state, frame loop, software renderer |
| `wolf-audio` | Audio decoding and mixing |
| `wolf-host` | Runtime window (winit + wgpu/pixels + cpal), input, virtual gamepad |
| `wolf-launcher` | GPUI Kit launcher: install and start games |
| `wolf-tool` | Diagnostic CLI |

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
```

Keys: arrows move, Z/Enter/Space confirm, X/Esc cancel, C menu, Shift. The on-screen
gamepad works with mouse or touch; `--no-touch-overlay` hides it. Logs go through
`tracing`; set `RUST_LOG` (e.g. `RUST_LOG=debug`) to change the level.

## Tests

`cargo test --workspace`. Tests against a real game run only when their variable is set;
otherwise they are skipped:

- `WOLF_TEST_GAME`: the original game folder (with `Data/*.wolf`).
- `WOLF_TEST_EXTRACTED`: the same game after `wolf-tool extract` (loose `Data/`).
No game content is part of this repository.
