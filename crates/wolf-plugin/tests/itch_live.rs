//! Live check of the built itch plugin against itch.io. Runs only with `WOLF_TEST_NETWORK=1`.

use std::io::Read;
use std::path::Path;
use wolf_plugin::{Manifest, Source, UreqTransport};

const GAME: &str = "https://kobato-games.itch.io/the-princess-rescues-the-heros";

#[test]
fn itch_lists_resolves_and_downloads() {
    if std::env::var("WOLF_TEST_NETWORK").as_deref() != Ok("1") {
        return;
    }
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/dist");
    let manifest = Manifest::parse(&std::fs::read_to_string(dist.join("itch.toml")).expect("itch.toml")).expect("manifest");
    let wasm = std::fs::read(dist.join("itch.wasm")).expect("itch.wasm");
    let mut src = Source::load(&wasm, manifest, Box::new(UreqTransport::new())).expect("loads");

    let games = src.catalog(0).expect("catalog");
    assert!(!games.is_empty());
    assert!(games.iter().all(|g| g.page.starts_with("https://")));

    let files = src.files(GAME).expect("files");
    let credits = files.iter().find(|f| f.name == "Credits.txt").expect("Credits.txt listed");
    let d = src.resolve(GAME, &credits.id).expect("resolve");
    assert_eq!(d.file_name, "Credits.txt");

    let mut resp = ureq::get(&d.url).call().expect("download");
    let mut body = Vec::new();
    resp.body_mut().as_reader().read_to_end(&mut body).expect("body");
    assert!((1024..=4096).contains(&body.len()), "{} bytes", body.len());
}
