//! Tests against a real game, enabled by `WOLF_TEST_GAME=<game folder with loose Data/>`.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

fn basic_data(name: &str) -> Option<Vec<u8>> {
    let root = PathBuf::from(std::env::var_os("WOLF_TEST_GAME")?);
    let path = root.join("Data").join("BasicData").join(name);
    Some(std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

#[test]
fn game_info_reads_title() {
    let Some(bytes) = basic_data("Game.dat") else { return };
    let info = wolf_data::GameInfo::from_bytes(&bytes).unwrap();
    assert_eq!(info.title, "Monmusu Dice Board");
    assert!(info.utf8);
}
