//! UI integration tests: the real launcher view in a headless window.

use gpui_kit::base::Root;
use gpui_kit::test::{TestAppContextExt as _, TestWindowExt};
use std::time::Duration;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, px, size};
use std::fs;
use std::path::Path;
use wolf_launcher::{Launcher, Page};
use wolf_plugin::File;
use wolf_sources::Places;
use wolf_sources::testing::FakeSource;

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

fn open_with(cx: &mut TestAppContext, root: &Path, source: FakeSource) -> (AnyWindowHandle, Entity<Launcher>) {
    cx.update(gpui_kit::init);
    let places = Places { library: Some(root.to_path_buf()), plugins: vec![root.join("no-plugins")] };
    let mut content = None;
    let window = cx.open_window(size(px(1100.), px(720.)), |window, cx| {
        let view = cx.new(|cx| Launcher::with_sources(places, vec![Box::new(source)], window, cx));
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    (window.into(), content.expect("built"))
}

fn go_explore(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-explore", cx);
    })
    .expect("window");
}

#[gpui_kit::test]
async fn explore_lists_catalog_and_pages(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (handle, _) = open_with(cx, dir.path(), FakeSource::new("fake", String::new()));
    go_explore(cx, handle);
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("catalog-g1").is_some()).await;
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(window.find("catalog-g1").label(), Some("First Game"));
        assert!(window.try_find("catalog-g3").is_some());
        assert_eq!(window.find("page-prev").disabled(), Some(true));
        window.click("page-next", cx);
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("catalog-g2").is_some()).await;
    cx.update_window(handle, |_, window, _| assert!(window.try_find("catalog-g1").is_none())).expect("window");
}

#[gpui_kit::test]
async fn explore_install_picks_windows_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = FakeSource::new("fake", wolf_sources::testing::serve_game_zip());
    let (handle, _) = open_with(cx, dir.path(), source);
    go_explore(cx, handle);
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("catalog-install-g1").is_some()).await;
    cx.update_window(handle, |_, window, cx| window.click("catalog-install-g1", cx)).expect("window");
    let installed = dir.path().join("first-game/Data/BasicData/Game.dat");
    cx.wait_for(handle, Duration::from_secs(5), |_, _| installed.is_file()).await;
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("install-progress").is_none()).await;
    cx.update_window(handle, |_, window, cx| {
        window.click("nav-library", cx);
        assert_eq!(window.find("game-first-game").label(), Some("First Game"));
    })
    .expect("window");
}

#[gpui_kit::test]
async fn explore_asks_for_file_when_no_pick(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut source = FakeSource::new("fake", wolf_sources::testing::serve_game_zip());
    source.files = vec![
        File { id: "1".into(), name: "Credits.txt".into(), size: None, platforms: vec![] },
        File { id: "2".into(), name: "manual.pdf".into(), size: None, platforms: vec![] },
    ];
    let (handle, _) = open_with(cx, dir.path(), source);
    go_explore(cx, handle);
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("catalog-install-g1").is_some()).await;
    cx.update_window(handle, |_, window, cx| window.click("catalog-install-g1", cx)).expect("window");
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("file-2").is_some()).await;
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("file-1").is_some());
        window.click("file-1", cx);
    })
    .expect("window");
    let installed = dir.path().join("first-game");
    cx.wait_for(handle, Duration::from_secs(5), |_, _| installed.is_dir()).await;
}

/// Fails the first catalog call, then lists one game.
struct Flaky(u32);

impl wolf_sources::GameSource for Flaky {
    fn id(&self) -> &str {
        "flaky"
    }
    fn name(&self) -> &str {
        "Flaky"
    }
    fn catalog(&mut self, _page: u32) -> Result<Vec<wolf_plugin::Game>, String> {
        self.0 += 1;
        if self.0 == 1 {
            return Err("network down".into());
        }
        FakeSource::new("x", String::new()).catalog(0)
    }
    fn files(&mut self, _game: &str) -> Result<Vec<File>, String> {
        Ok(vec![])
    }
    fn resolve(&mut self, _game: &str, _file: &str) -> Result<wolf_plugin::Download, String> {
        Err("no".into())
    }
}

#[gpui_kit::test]
async fn failed_catalog_retries_on_next_visit(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("tempdir");
    cx.update(gpui_kit::init);
    let places = Places { library: Some(dir.path().to_path_buf()), plugins: vec![] };
    let mut content = None;
    let window = cx.open_window(size(px(1100.), px(720.)), |window, cx| {
        let view = cx.new(|cx| Launcher::with_sources(places, vec![Box::new(Flaky(0))], window, cx));
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    let handle: AnyWindowHandle = window.into();
    go_explore(cx, handle);
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("catalog-error").is_some()).await;
    cx.update_window(handle, |_, window, cx| {
        window.click("nav-library", cx);
        window.click("nav-explore", cx);
    })
    .expect("window");
    cx.wait_for(handle, Duration::from_secs(2), |window, _| window.try_find("catalog-g1").is_some()).await;
}
