use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use wolf_plugin::{HttpRequest, HttpResponse, Manifest, PluginError, Source, Transport, UreqTransport, discover, host_allowed};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn testsrc_wasm() -> &'static [u8] {
    static WASM: OnceLock<Vec<u8>> = OnceLock::new();
    WASM.get_or_init(|| {
        let manifest = repo().join("plugins/testsrc/Cargo.toml");
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "--release", "--target", "wasm32-wasip2", "--manifest-path"])
            .arg(&manifest)
            .status()
            .expect("cargo runs");
        assert!(status.success(), "building testsrc failed");
        std::fs::read(repo().join("plugins/target/wasm32-wasip2/release/testsrc.wasm")).expect("testsrc.wasm")
    })
}

#[derive(Clone, Default)]
struct FakeTransport {
    seen: Arc<Mutex<Vec<HttpRequest>>>,
}

impl Transport for FakeTransport {
    fn send(&mut self, req: HttpRequest) -> Result<HttpResponse, String> {
        self.seen.lock().expect("lock").push(req);
        Ok(HttpResponse { status: 200, headers: vec![], body: b"canned title".to_vec() })
    }
}

fn manifest() -> Manifest {
    Manifest::parse("id = \"testsrc\"\nname = \"Test\"\nversion = \"0.1.0\"\nallowed_hosts = [\"allowed.test\"]\n").expect("manifest")
}

fn load() -> (Source, FakeTransport) {
    let t = FakeTransport::default();
    (Source::load(testsrc_wasm(), manifest(), Box::new(t.clone())).expect("loads"), t)
}

#[test]
fn catalog_uses_allowed_fetch() {
    let (mut s, t) = load();
    let games = s.catalog(0).expect("catalog");
    assert_eq!(games[0].title, "canned title");
    let seen = t.seen.lock().expect("lock");
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].method.as_str(), seen[0].url.as_str()), ("GET", "https://allowed.test/list"));
}

#[test]
fn disallowed_host_is_refused() {
    let (mut s, t) = load();
    let err = s.catalog(1).expect_err("refused");
    let PluginError::Plugin(msg) = err else { panic!("{err:?}") };
    assert!(msg.contains("not allowed"), "{msg}");
    assert!(t.seen.lock().expect("lock").is_empty());
}

#[test]
fn http_scheme_is_refused() {
    let (mut s, t) = load();
    let err = s.catalog(3).expect_err("refused");
    let PluginError::Plugin(msg) = err else { panic!("{err:?}") };
    assert!(msg.contains("only https"), "{msg}");
    assert!(t.seen.lock().expect("lock").is_empty());
}

#[test]
fn host_header_override_is_refused() {
    let (mut s, t) = load();
    let err = s.catalog(4).expect_err("refused");
    let PluginError::Plugin(msg) = err else { panic!("{err:?}") };
    assert!(msg.contains("header host"), "{msg}");
    assert!(t.seen.lock().expect("lock").is_empty());
}

#[test]
fn runaway_plugin_is_stopped() {
    let (mut s, _) = load();
    assert!(matches!(s.catalog(2), Err(PluginError::Trap(_))));
}

#[test]
fn plugin_error_is_returned() {
    let (mut s, _) = load();
    assert!(matches!(s.resolve("a", "b"), Err(PluginError::Plugin(m)) if m == "nope"));
    assert!(s.files("a").expect("files").is_empty());
}

#[test]
fn manifest_name_shows_in_source() {
    let (s, _) = load();
    assert_eq!(s.manifest().id, "testsrc");
}

#[test]
fn wildcard_hosts_match_subdomains() {
    let pats = vec!["itch.io".to_string(), "*.itch.io".to_string()];
    assert!(host_allowed(&pats, "kobato-games.itch.io"));
    assert!(host_allowed(&pats, "ITCH.IO"));
    assert!(!host_allowed(&pats, "itch.io.evil.com"));
    assert!(!host_allowed(&pats, "evilitch.io"));
}

#[test]
fn discover_pairs_manifest_and_wasm() {
    let d = tempfile::tempdir().expect("tempdir");
    let m = "id = \"a\"\nname = \"A\"\nversion = \"1\"\nallowed_hosts = []\n";
    std::fs::write(d.path().join("a.toml"), m).expect("write");
    std::fs::write(d.path().join("a.wasm"), b"\0asm").expect("write");
    std::fs::write(d.path().join("b.toml"), m.replace("\"a\"", "\"b\"")).expect("write");
    let found = discover(&[d.path().to_path_buf(), d.path().join("missing")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, d.path().join("a.wasm"));
    assert_eq!(found[0].1.id, "a");
}

#[test]
fn fetch_does_not_follow_redirects() {
    let server = tiny_http::Server::http("127.0.0.1:0").expect("server");
    let base = format!("http://{}", server.server_addr().to_ip().expect("ip"));
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let loc = tiny_http::Header::from_bytes("Location", "https://evil.test/").expect("header");
            let _ = req.respond(tiny_http::Response::empty(302).with_header(loc));
        }
    });
    let mut t = UreqTransport::new();
    let resp = t
        .send(HttpRequest { method: "GET".into(), url: format!("{base}/x"), headers: vec![], body: None })
        .expect("response");
    assert_eq!(resp.status, 302);
    assert!(resp.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("location") && v == "https://evil.test/"));
}
