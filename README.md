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

## Tests

`cargo test --workspace`. Tests against a real game run only when `WOLF_TEST_GAME`
points to a game folder (the one containing `Data/`); otherwise they are skipped.
No game content is part of this repository.
