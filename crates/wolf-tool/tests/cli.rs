use std::process::Command;

fn tool() -> Command {
    Command::new(env!("CARGO_BIN_EXE_wolf-tool"))
}

#[test]
fn list_missing_archive_fails_with_path() {
    let out = tool().args(["list", "definitely-missing.wolf"]).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("definitely-missing.wolf"));
}

#[test]
fn extract_non_game_folder_fails() {
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let out = tool()
        .arg("extract")
        .arg(src.path())
        .arg(dst.path().join("g"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a Wolf RPG game folder"));
}

#[test]
fn help_lists_subcommands() {
    let out = tool().arg("--help").output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    for cmd in ["extract", "list", "info"] {
        assert!(s.contains(cmd), "{s}");
    }
}

#[test]
fn info_shows_extracted_project() {
    let Some(game) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let out = tool().arg("info").arg(game).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(s.contains("title: Monmusu Dice Board"), "{s}");
    assert!(s.contains("common events: 684"), "{s}");
    assert!(s.contains("maps: 31"), "{s}");
}

#[test]
fn info_on_non_game_fails() {
    let dir = tempfile::tempdir().unwrap();
    let out = tool().arg("info").arg(dir.path()).output().unwrap();
    assert!(!out.status.success());
}

#[test]
fn render_on_non_game_fails() {
    let dir = tempfile::tempdir().unwrap();
    let out = tool().args(["render", "--map", "1", "--out"]).arg(dir.path().join("m.png")).arg(dir.path()).output().unwrap();
    assert!(!out.status.success());
}

#[test]
fn render_writes_map_png() {
    let Some(game) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("map.png");
    let out = tool().args(["render", "--map", "1", "--out"]).arg(&png).arg(game).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let bytes = std::fs::read(&png).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));
}

#[test]
fn render_rejects_unknown_map() {
    let Some(game) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let dir = tempfile::tempdir().unwrap();
    let out = tool().args(["render", "--map", "9999", "--out"]).arg(dir.path().join("m.png")).arg(game).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("map 9999"));
}

#[test]
fn events_on_non_game_fails() {
    let dir = tempfile::tempdir().unwrap();
    let out = tool().args(["events", "--common", "1"]).arg(dir.path()).output().unwrap();
    assert!(!out.status.success());
}

#[test]
fn events_dumps_common_event() {
    let Some(game) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let out = tool().args(["events", "--common", "551"]).arg(game).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(s.contains("タイトル画面"), "{s}");
    assert!(s.contains("[121] [1600010, 36000, 0, 0]"), "{s}");
}

#[test]
fn events_dumps_map_pages() {
    let Some(game) = std::env::var_os("WOLF_TEST_EXTRACTED") else { return };
    let out = tool().args(["events", "--map", "17"]).arg(game).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(s.contains("trigger Auto"), "{s}");
    assert!(s.contains("[210] [500551, 1, 1]"), "{s}");
}
