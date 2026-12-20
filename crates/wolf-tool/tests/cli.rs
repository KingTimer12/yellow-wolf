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
