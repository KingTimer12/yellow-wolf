//! Test helpers: a fake source and a local server for a minimal game zip.

use crate::GameSource;
use std::io::Write;
use wolf_plugin::{Download, File, Game};

/// A minimal game (`G/Data/BasicData/Game.dat`) as zip bytes.
pub fn game_zip() -> Vec<u8> {
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    zw.start_file("G/Data/BasicData/Game.dat", opts).expect("zip entry");
    zw.write_all(b"dat").expect("zip write");
    zw.finish().expect("zip finish").into_inner()
}

/// Serves `game_zip()` at every path on 127.0.0.1; returns `http://.../game.zip`.
pub fn serve_game_zip() -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").expect("bind");
    let addr = server.server_addr().to_ip().expect("ip addr");
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let ct = tiny_http::Header::from_bytes("Content-Type", "application/zip").expect("header");
            let _ = req.respond(tiny_http::Response::from_data(game_zip()).with_header(ct));
        }
    });
    format!("http://{addr}/game.zip")
}

/// A source with two games on page 0, one on page 1; game files from `files`; resolves to `url`.
pub struct FakeSource {
    pub id: String,
    pub url: String,
    pub files: Vec<File>,
}

impl FakeSource {
    pub fn new(id: &str, url: String) -> Self {
        let files = vec![File { id: "f1".into(), name: "game.zip".into(), size: Some(1024), platforms: vec!["windows".into()] }];
        Self { id: id.into(), url, files }
    }
}

fn game(id: &str, title: &str) -> Game {
    Game {
        id: id.into(),
        title: title.into(),
        author: "Someone".into(),
        cover: None,
        page: format!("https://example.test/{id}"),
        version: None,
        platforms: vec!["windows".into()],
    }
}

impl GameSource for FakeSource {
    fn id(&self) -> &str {
        &self.id
    }
    fn name(&self) -> &str {
        "Fake"
    }
    fn catalog(&mut self, page: u32) -> Result<Vec<Game>, String> {
        Ok(match page {
            0 => vec![game("g1", "First Game"), game("g3", "Third Game")],
            1 => vec![game("g2", "Second Game")],
            _ => vec![],
        })
    }
    fn files(&mut self, _game: &str) -> Result<Vec<File>, String> {
        Ok(self.files.clone())
    }
    fn resolve(&mut self, _game: &str, file: &str) -> Result<Download, String> {
        Ok(Download { url: self.url.clone(), file_name: format!("{file}.zip"), headers: vec![] })
    }
}
