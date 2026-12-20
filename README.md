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

`cargo test --workspace`. Tests against a real game run only when their variable is set;
otherwise they are skipped:

- `WOLF_TEST_GAME`: the original game folder (with `Data/*.wolf`).
- `WOLF_TEST_EXTRACTED`: the same game after `wolf-tool extract` (loose `Data/`).
No game content is part of this repository.
