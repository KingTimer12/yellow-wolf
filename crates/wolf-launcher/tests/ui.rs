//! UI integration tests: the real launcher view in a headless window.

use gpui_kit::base::Root;
use gpui_kit::test::{TestAppContextExt as _, TestWindowExt};
use std::time::Duration;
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

#[gpui_kit::test]
async fn remove_asks_then_removes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    write_library(dir.path(), &[("a", "Game A", 1), ("b", "Game B", 2)]);
    let (handle, _) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("game-a", cx);
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(1), |window, _| window.try_find("remove").is_some()).await;
    cx.update_window(handle, |_, window, cx| {
        assert!(window.find("play").visible());
        window.click("remove", cx);
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(1), |window, _| window.try_find("dialog").is_some()).await;
    assert!(dir.path().join("a").exists(), "removed before confirming");
    cx.update_window(handle, |_, window, cx| window.within("dialog").click("ok", cx)).expect("window");
    cx.wait_for(handle, Duration::from_secs(1), |window, _| window.try_find("game-a").is_none()).await;
    assert!(!dir.path().join("a").exists());
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("game-b").is_some());
    })
    .expect("window");
}

#[gpui_kit::test]
async fn url_install_adds_card(cx: &mut TestAppContext) {
    let url = wolf_sources::testing::serve_game_zip();
    let dir = tempfile::tempdir().expect("tempdir");
    let (handle, _) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("install-url", cx);
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(1), |window, _| window.try_find("url-input").is_some()).await;
    cx.update_window(handle, |_, window, cx| {
        window.click("url-input", cx);
        window.input(&url, cx);
        window.click("url-ok", cx);
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(5), |window, _| window.try_find("game-game").is_some()).await;
    assert!(dir.path().join("game/Data/BasicData/Game.dat").is_file());
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("install-progress").is_none());
        assert_ne!(window.find("install-url").disabled(), Some(true));
    })
    .expect("window");
}

#[gpui_kit::test]
async fn wrong_key_asks_for_key_and_retries(cx: &mut TestAppContext) {
    use fenriir::dxa::builder::Builder;
    use fenriir::dxa::header::Generation;
    let src = tempfile::tempdir().expect("tempdir");
    let game = src.path().join("Keyed");
    fs::create_dir_all(&game).expect("dir");
    let mut b = Builder::new(Generation::V8).key(b"MyOwnKey");
    b.insert(b"BasicData/Game.dat", b"secret".to_vec()).expect("insert");
    fs::write(game.join("Data.wolf"), b.finish().expect("archive")).expect("write");
    let dir = tempfile::tempdir().expect("tempdir");
    let (handle, view) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |this, cx| this.install_target(wolf_launcher::Target::Path(game.clone()), window, cx));
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(5), |window, _| window.try_find("key-input").is_some()).await;
    assert!(!dir.path().join("keyed").exists());
    cx.update_window(handle, |_, window, cx| {
        window.click("key-input", cx);
        window.input("MyOwnKey", cx);
        window.click("key-ok", cx);
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(5), |window, _| window.try_find("game-keyed").is_some()).await;
}
