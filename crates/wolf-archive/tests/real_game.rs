//! Integration tests against a real game. Set `WOLF_TEST_GAME` to the game
//! folder (the one containing `Data/`); otherwise these tests are skipped.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use wolf_archive::{Archive, KeySpec};

fn game_dir() -> Option<PathBuf> {
    let g = std::env::var_os("WOLF_TEST_GAME").map(PathBuf::from);
    if g.is_none() {
        eprintln!("WOLF_TEST_GAME not set; skipping");
    }
    g
}

fn wolf_files(g: &std::path::Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(g.join("Data"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wolf")))
        .collect();
    v.sort();
    v
}

#[test]
fn basicdata_opens_with_auto_key() {
    let Some(g) = game_dir() else { return };
    let ar = Archive::open(std::fs::read(g.join("Data/BasicData.wolf")).unwrap(), &KeySpec::Auto).unwrap();
    assert_eq!(ar.crypt_version(), 0x14B);
    let names: Vec<_> = ar.entries().iter().map(|e| e.path().to_ascii_lowercase()).collect();
    for want in ["game.dat", "commonevent.dat", "database.dat", "database.project", "tilesetdata.dat"] {
        assert!(names.iter().any(|n| n.ends_with(want)), "missing {want}: {names:?}");
    }
    for e in ar.entries() {
        assert_eq!(ar.read(e).unwrap().len() as u64, e.size(), "{}", e.path());
    }
}

#[test]
fn every_archive_reads_fully() {
    let Some(g) = game_dir() else { return };
    for p in wolf_files(&g) {
        let ar = Archive::open(std::fs::read(&p).unwrap(), &KeySpec::Auto)
            .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(!ar.entries().is_empty(), "{}", p.display());
        for e in ar.entries() {
            let d = ar.read(e).unwrap_or_else(|err| panic!("{} / {}: {err}", p.display(), e.path()));
            assert_eq!(d.len() as u64, e.size());
        }
    }
}

#[test]
fn picture_entries_are_valid_images() {
    let Some(g) = game_dir() else { return };
    let ar = Archive::open(std::fs::read(g.join("Data/Picture.wolf")).unwrap(), &KeySpec::Auto).unwrap();
    let png = ar.entries().iter().find(|e| e.path().to_ascii_lowercase().ends_with(".png")).unwrap();
    assert!(ar.read(png).unwrap().starts_with(b"\x89PNG"), "{}", png.path());
}

#[test]
fn smallest_archive_reads() {
    let Some(g) = game_dir() else { return };
    let p = wolf_files(&g).into_iter().min_by_key(|p| std::fs::metadata(p).unwrap().len()).unwrap();
    let ar = Archive::open(std::fs::read(&p).unwrap(), &KeySpec::Auto).unwrap();
    for e in ar.entries() {
        ar.read(e).unwrap();
    }
}

#[test]
fn extract_reference_game() {
    let Some(g) = game_dir() else { return };
    let out = tempfile::tempdir().unwrap();
    let dest = out.path().join("game");
    let report = wolf_archive::extract_game(&g, &dest, &KeySpec::Auto, &mut |_| {}).unwrap();
    assert_eq!(report.archives(), wolf_files(&g).len());
    assert!(report.files() > 1000, "files: {}", report.files());
    assert_eq!(report.encrypted_inner_files(), 0);
    let game_dat = std::fs::read(dest.join("Data/BasicData/Game.dat")).unwrap();
    assert_eq!(&game_dat[..10], &[0x00, 0x57, 0x00, 0x00, 0x4F, 0x4C, 0x00, 0x46, 0x4D, 0x55]);
    assert!(dest.join("Game.ini").exists());
    assert!(dest.join("Save/System.sav").exists());
    assert!(!dest.join("GamePro.exe").exists());
}
