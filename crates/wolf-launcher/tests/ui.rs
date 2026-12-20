//! UI integration tests: the real launcher view in a headless window.

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, px, size};
use std::fs;
use std::path::Path;
use wolf_launcher::{Launcher, Page};
use wolf_sources::Places;

/// Writes `library.json` with `(id, title, installed_at)` games and their folders.
fn write_library(root: &Path, games: &[(&str, &str, u64)]) {
    let entries: Vec<String> = games
        .iter()
        .map(|(id, title, at)| {
            fs::create_dir_all(root.join(id).join("Data")).expect("game dir");
            format!(r#"{{"id":"{id}","title":"{title}","source":"local:test","version":null,"installed_at":{at}}}"#)
        })
        .collect();
    fs::write(root.join("library.json"), format!(r#"{{"games":[{}]}}"#, entries.join(","))).expect("registry");
}

fn open(cx: &mut TestAppContext, root: &Path) -> (AnyWindowHandle, Entity<Launcher>) {
    cx.update(gpui_kit::init);
    let places = Places { library: Some(root.to_path_buf()), plugins: vec![root.join("no-plugins")] };
    let mut content = None;
    let window = cx.open_window(size(px(1100.), px(720.)), |window, cx| {
        let view = cx.new(|cx| Launcher::new(places, window, cx));
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    (window.into(), content.expect("built"))
}

#[gpui_kit::test]
fn lists_installed_games(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    write_library(dir.path(), &[("a", "Game A", 1), ("b", "Game B", 2)]);
    let (handle, _) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let a = window.find("game-a");
        let b = window.find("game-b");
        assert_eq!(a.label(), Some("Game A"));
        assert_eq!(b.label(), Some("Game B"));
        assert!(b.bounds().left() < a.bounds().left(), "newest first");
        assert!(window.try_find("library-empty").is_none());
    })
    .expect("window");
}

#[gpui_kit::test]
fn shows_empty_state(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (handle, _) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("library-empty").visible());
    })
    .expect("window");
}

#[gpui_kit::test]
fn navigates_to_explore(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (handle, view) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-explore", cx);
        assert!(window.find("explore-page").visible());
    })
    .expect("window");
    cx.update(|cx| assert_eq!(view.read(cx).page(), Page::Explore));
}
