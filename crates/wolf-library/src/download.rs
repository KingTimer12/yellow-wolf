//! Installing from a URL and fetching cover images.

use crate::library::{CACHE, COVERS};
use crate::{Installed, Library, LibraryError, Origin};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use wolf_archive::KeySpec;

const MIB: u64 = 1024 * 1024;
const COVER_LIMIT: u64 = 5 * MIB;

/// A file to download: the URL plus headers to send (from the user or a source plugin).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetch {
    pub url: String,
    /// File name to save as; taken from the URL when absent.
    pub file_name: Option<String>,
    pub headers: Vec<(String, String)>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

fn get(url: &str, headers: &[(String, String)]) -> Result<ureq::http::Response<ureq::Body>, LibraryError> {
    let mut req = agent().get(url);
    for (k, v) in headers {
        req = req.header(k, v);
    }
    let resp = req.call().map_err(|e| LibraryError::Http(format!("{e} for {url}")))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(LibraryError::Http(format!("HTTP {status} for {url}")));
    }
    Ok(resp)
}

/// Last URL path segment, without query or fragment.
fn url_file_name(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let after_host = path.split_once("://").map_or(path, |(_, rest)| rest);
    let (_, segments) = after_host.split_once('/')?;
    segments.rsplit('/').next().filter(|s| !s.is_empty()).map(str::to_string)
}

/// Only the final component of a name, so a hostile name cannot leave the temp dir.
fn safe_file_name(name: &str) -> Option<String> {
    Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| n != "..")
}

fn cover_extension(content_type: &str) -> Option<&'static str> {
    let mime = content_type.split(';').next()?.trim().to_ascii_lowercase();
    match mime.as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

impl Library {
    /// Downloads `fetch` into a temp folder of the library, then installs it like `install_path`.
    pub fn install_url(
        &mut self,
        fetch: &Fetch,
        origin: Origin,
        key: &KeySpec,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Installed, LibraryError> {
        let name = fetch
            .file_name
            .as_deref()
            .and_then(safe_file_name)
            .or_else(|| url_file_name(&fetch.url).as_deref().and_then(safe_file_name))
            .unwrap_or_else(|| "download.zip".into());
        let temp = tempfile::tempdir_in(self.root())?;
        let file = temp.path().join(&name);
        progress(&format!("downloading {name}"));
        let resp = get(&fetch.url, &fetch.headers)?;
        let mut reader = resp.into_body().into_reader();
        let mut out = fs::File::create(&file)?;
        let mut buf = vec![0u8; 64 * 1024];
        let (mut total, mut next_report) = (0u64, MIB);
        loop {
            let n = reader.read(&mut buf).map_err(|e| LibraryError::Http(format!("{e} for {}", fetch.url)))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            total += n as u64;
            if total >= next_report {
                progress(&format!("downloaded {} MiB", total / MIB));
                next_report += MIB;
            }
        }
        drop(out);
        self.install_path(&file, origin, key, progress)
    }

    /// Downloads the cover at `url` to `covers/<id>.<ext>`; any failure is logged and gives `None`.
    pub(crate) fn fetch_cover(&self, id: &str, url: &str, progress: &mut dyn FnMut(&str)) -> Option<String> {
        match self.try_fetch_cover(id, url, progress) {
            Ok(rel) => Some(rel),
            Err(e) => {
                tracing::warn!("cover for {id} not saved: {e}");
                None
            }
        }
    }

    fn try_fetch_cover(&self, id: &str, url: &str, progress: &mut dyn FnMut(&str)) -> Result<String, LibraryError> {
        progress("downloading cover");
        let path = self.download_image(url, &self.root().join(COVERS), id)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(format!("{COVERS}/{name}"))
    }

    /// The image at `url`, downloaded once into `cache/covers/` (for catalog covers).
    pub fn cached_image(&self, url: &str) -> Result<PathBuf, LibraryError> {
        let dir = self.root().join(CACHE).join(COVERS);
        let stem = format!("{:016x}", fnv1a(url.as_bytes()));
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.file_stem().is_some_and(|s| s.to_string_lossy() == stem) {
                    return Ok(path);
                }
            }
        }
        self.download_image(url, &dir, &stem)
    }

    /// Downloads the https image at `url` to `<dir>/<stem>.<ext>`, `ext` from its content type.
    fn download_image(&self, url: &str, dir: &Path, stem: &str) -> Result<PathBuf, LibraryError> {
        let secure = url.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"));
        if !secure && !self.insecure_covers {
            return Err(LibraryError::Http(format!("image must use https: {url}")));
        }
        let mut resp = get(url, &[])?;
        let content_type = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("");
        let ext = cover_extension(content_type)
            .ok_or_else(|| LibraryError::Http(format!("not an image ({content_type:?}) at {url}")))?;
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(COVER_LIMIT)
            .read_to_vec()
            .map_err(|e| LibraryError::Http(format!("{e} for {url}")))?;
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("{stem}.{ext}"));
        fs::write(&path, bytes)?;
        Ok(path)
    }
}

/// FNV-1a 64: a stable file name for a URL across builds.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

#[test]
fn url_file_names() {
    assert_eq!(url_file_name("https://a.b/x/game.zip?sig=1").as_deref(), Some("game.zip"));
    assert_eq!(url_file_name("https://a.b/"), None);
    assert_eq!(url_file_name("https://a.b"), None);
    assert_eq!(safe_file_name("../../evil.zip").as_deref(), Some("evil.zip"));
}

#[cfg(test)]
mod tests {
    use crate::{Fetch, Library, LibraryError, Origin};
    use std::fs;
    use std::io::Write;
    use std::sync::mpsc;
    use wolf_archive::KeySpec;

    struct Reply {
        status: u16,
        content_type: &'static str,
        body: Vec<u8>,
    }

    /// Serves `route(path)` on 127.0.0.1; sends each request's headers to the returned receiver.
    fn serve(route: impl Fn(&str) -> Reply + Send + 'static) -> (String, mpsc::Receiver<Vec<(String, String)>>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for req in server.incoming_requests() {
                let headers = req.headers().iter().map(|h| (h.field.to_string(), h.value.to_string())).collect();
                let _ = tx.send(headers);
                let r = route(req.url());
                let ct = tiny_http::Header::from_bytes("Content-Type", r.content_type).unwrap();
                let _ = req.respond(tiny_http::Response::from_data(r.body).with_status_code(r.status).with_header(ct));
            }
        });
        (base, rx)
    }

    fn game_zip() -> Vec<u8> {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zw.start_file("G/Data/BasicData/Game.dat", zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(b"dat").unwrap();
        zw.finish().unwrap().into_inner()
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfakepng";

    fn site() -> String {
        serve(|path| match path {
            "/g.zip" => Reply { status: 200, content_type: "application/zip", body: game_zip() },
            "/c.png" => Reply { status: 200, content_type: "image/png", body: PNG.to_vec() },
            "/page.png" => Reply { status: 200, content_type: "text/html", body: b"<html>".to_vec() },
            _ => Reply { status: 404, content_type: "text/plain", body: b"no".to_vec() },
        })
        .0
    }

    fn lib(root: &std::path::Path) -> Library {
        let mut lib = Library::open(root).unwrap();
        lib.insecure_covers = true;
        lib
    }

    fn fetch(url: String) -> Fetch {
        Fetch { url, file_name: None, headers: vec![] }
    }

    fn origin(cover: Option<String>) -> Origin {
        Origin { source: "url:test".into(), version: Some("1.0".into()), id_hint: Some("Net Game".into()), cover }
    }

    fn install(lib: &mut Library, f: &Fetch, o: Origin) -> Result<crate::Installed, LibraryError> {
        lib.install_url(f, o, &KeySpec::Auto, &mut |_| {})
    }

    #[test]
    fn installs_from_url() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let mut lib = lib(root.path());
        let g = install(&mut lib, &fetch(format!("{base}/g.zip")), origin(None)).unwrap();
        assert_eq!((g.id.as_str(), g.source.as_str(), g.version.as_deref()), ("net-game", "url:test", Some("1.0")));
        assert!(root.path().join("net-game/Data/BasicData/Game.dat").is_file());
        let left: Vec<_> = fs::read_dir(root.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left.len(), 2, "temp download left behind: {left:?}");
    }

    #[test]
    fn download_http_error_is_readable() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let mut lib = lib(root.path());
        let url = format!("{base}/missing.zip");
        let err = install(&mut lib, &fetch(url.clone()), origin(None)).unwrap_err();
        let LibraryError::Http(msg) = err else { panic!("{err:?}") };
        assert!(msg.contains("404") && msg.contains(&url), "{msg}");
        assert!(lib.games().is_empty());
        let left: Vec<_> = fs::read_dir(root.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert!(left.iter().all(|n| n == "library.json"), "{left:?}");
    }

    #[test]
    fn sends_given_headers() {
        let (base, rx) = serve(|_| Reply { status: 200, content_type: "application/zip", body: game_zip() });
        let root = tempfile::tempdir().unwrap();
        let mut lib = lib(root.path());
        let f = Fetch { url: format!("{base}/x"), file_name: Some("game.zip".into()), headers: vec![("X-Test".into(), "1".into())] };
        install(&mut lib, &f, origin(None)).unwrap();
        let headers = rx.recv().unwrap();
        assert!(headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("x-test") && v == "1"), "{headers:?}");
    }

    #[test]
    fn installs_cover_from_origin() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let mut lib = lib(root.path());
        let g = install(&mut lib, &fetch(format!("{base}/g.zip")), origin(Some(format!("{base}/c.png")))).unwrap();
        assert_eq!(g.cover.as_deref(), Some("covers/net-game.png"));
        assert_eq!(fs::read(root.path().join("covers/net-game.png")).unwrap(), PNG);
        assert_eq!(lib.cover_path("net-game"), Some(root.path().join("covers/net-game.png")));
        assert_eq!(Library::open(root.path()).unwrap().games()[0].cover.as_deref(), Some("covers/net-game.png"));
    }

    #[test]
    fn cover_failure_keeps_game() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let mut lib = lib(root.path());
        let g = install(&mut lib, &fetch(format!("{base}/g.zip")), origin(Some(format!("{base}/none.png")))).unwrap();
        assert_eq!(g.cover, None);
        assert_eq!(lib.cover_path("net-game"), None);
        assert_eq!(lib.games().len(), 1);
    }

    #[test]
    fn non_image_cover_is_skipped() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let mut lib = lib(root.path());
        let g = install(&mut lib, &fetch(format!("{base}/g.zip")), origin(Some(format!("{base}/page.png")))).unwrap();
        assert_eq!(g.cover, None);
        assert!(fs::read_dir(root.path().join("covers")).map(|d| d.count() == 0).unwrap_or(true));
    }

    #[test]
    fn plain_http_cover_is_refused_by_default() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::open(root.path()).unwrap();
        let g = install(&mut lib, &fetch(format!("{base}/g.zip")), origin(Some(format!("{base}/c.png")))).unwrap();
        assert_eq!(g.cover, None);
    }

    #[test]
    fn cached_image_downloads_once() {
        let (base, rx) = serve(|_| Reply { status: 200, content_type: "image/png", body: PNG.to_vec() });
        let root = tempfile::tempdir().unwrap();
        let lib = lib(root.path());
        let url = format!("{base}/c.png");
        let first = lib.cached_image(&url).unwrap();
        let second = lib.cached_image(&url).unwrap();
        assert_eq!(first, second);
        assert!(first.starts_with(root.path().join("cache/covers")), "{first:?}");
        assert_eq!(first.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(fs::read(&first).unwrap(), PNG);
        rx.recv().unwrap();
        assert!(rx.try_recv().is_err(), "second call hit the network");
    }

    #[test]
    fn cached_image_rejects_non_image() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let lib = lib(root.path());
        assert!(lib.cached_image(&format!("{base}/page.png")).is_err());
    }

    #[test]
    fn cached_image_requires_https() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let lib = Library::open(root.path()).unwrap();
        assert!(lib.cached_image(&format!("{base}/c.png")).is_err());
    }

    #[test]
    fn remove_deletes_cover() {
        let base = site();
        let root = tempfile::tempdir().unwrap();
        let mut lib = lib(root.path());
        install(&mut lib, &fetch(format!("{base}/g.zip")), origin(Some(format!("{base}/c.png")))).unwrap();
        lib.remove("net-game").unwrap();
        assert!(!root.path().join("covers/net-game.png").exists());
    }
}
