//! Starting a game: run `wolf-host` from the launcher's folder.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// `wolf-host` (`wolf-host.exe` on Windows) in `exe_dir`, if present.
pub fn host_path(exe_dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "wolf-host.exe" } else { "wolf-host" };
    Some(exe_dir.join(name)).filter(|p| p.is_file())
}

/// The `wolf-host` next to the running launcher.
pub(crate) fn sibling_host() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|exe| exe.parent().and_then(host_path))
}

/// Starts `host` on `game_dir` as a separate process.
pub fn play(host: &Path, game_dir: &Path) -> std::io::Result<Child> {
    Command::new(host).arg(game_dir).spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_path_finds_sibling() {
        let dir = tempfile::tempdir().expect("tempdir");
        let name = if cfg!(windows) { "wolf-host.exe" } else { "wolf-host" };
        std::fs::write(dir.path().join(name), b"").expect("write");
        assert_eq!(host_path(dir.path()), Some(dir.path().join(name)));
    }

    #[test]
    fn host_path_none_when_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(host_path(dir.path()), None);
    }
}
