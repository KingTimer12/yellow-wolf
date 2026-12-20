use crate::{HttpRequest, Manifest, Transport, host_allowed};
use thiserror::Error;
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

const FUEL_PER_CALL: u64 = 1_000_000_000;

/// Headers a plugin may not set: they would change where or how the request goes.
const FORBIDDEN_HEADERS: [&str; 6] = ["host", "connection", "content-length", "transfer-encoding", "upgrade", "proxy-authorization"];

mod bindings {
    wasmtime::component::bindgen!({ path: "../../plugins/wit", world: "source" });
}

use bindings::wolf::source::{http, types};

/// A game listed by a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover: Option<String>,
    pub page: String,
    pub version: Option<String>,
    pub platforms: Vec<String>,
}

/// A downloadable file of a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub id: String,
    pub name: String,
    pub size: Option<u64>,
    pub platforms: Vec<String>,
}

/// Where to download a file from, valid for a short time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    pub file_name: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin failed to load: {0}")]
    Load(String),
    #[error("plugin error: {0}")]
    Plugin(String),
    #[error("plugin crashed or ran too long: {0}")]
    Trap(String),
}

struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    manifest: Manifest,
    transport: Box<dyn Transport>,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView { ctx: &mut self.wasi, table: &mut self.table }
    }
}

impl types::Host for State {}

impl http::Host for State {
    fn fetch(&mut self, req: http::Request) -> Result<http::Response, String> {
        let uri: ureq::http::Uri = req.url.parse().map_err(|e| format!("bad url {}: {e}", req.url))?;
        if !uri.scheme_str().is_some_and(|s| s.eq_ignore_ascii_case("https")) {
            return Err(format!("only https is allowed: {}", req.url));
        }
        let host = uri.host().unwrap_or_default();
        if !host_allowed(&self.manifest.allowed_hosts, host) {
            return Err(format!("host {host} not allowed for plugin {}", self.manifest.id));
        }
        if let Some((name, _)) = req.headers.iter().find(|(k, _)| FORBIDDEN_HEADERS.iter().any(|f| k.eq_ignore_ascii_case(f))) {
            return Err(format!("header {} not allowed for plugins", name.to_ascii_lowercase()));
        }
        tracing::debug!(plugin = %self.manifest.id, method = %req.method, url = %req.url, "plugin fetch");
        let resp = self.transport.send(HttpRequest { method: req.method, url: req.url, headers: req.headers, body: req.body })?;
        Ok(http::Response { status: resp.status, headers: resp.headers, body: resp.body })
    }
}

/// A loaded source plugin.
pub struct Source {
    store: Store<State>,
    plugin: bindings::Source,
}

impl Source {
    /// Compiles and instantiates `wasm` with an empty WASI context and the checked `http` import.
    pub fn load(wasm: &[u8], manifest: Manifest, transport: Box<dyn Transport>) -> Result<Self, PluginError> {
        let load = |e: wasmtime::Error| PluginError::Load(format!("{e:#}"));
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(load)?;
        let component = Component::new(&engine, wasm).map_err(load)?;
        let mut linker: Linker<State> = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(load)?;
        bindings::Source::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s).map_err(load)?;
        let state = State { wasi: WasiCtx::builder().build(), table: ResourceTable::new(), manifest, transport };
        let mut store = Store::new(&engine, state);
        store.set_fuel(FUEL_PER_CALL).map_err(load)?;
        let plugin = bindings::Source::instantiate(&mut store, &component, &linker).map_err(load)?;
        Ok(Self { store, plugin })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.store.data().manifest
    }

    fn refuel(&mut self) -> Result<(), PluginError> {
        self.store.set_fuel(FUEL_PER_CALL).map_err(|e| PluginError::Trap(format!("{e:#}")))
    }

    pub fn catalog(&mut self, page: u32) -> Result<Vec<Game>, PluginError> {
        self.refuel()?;
        let games = flatten(self.plugin.call_catalog(&mut self.store, page))?;
        Ok(games
            .into_iter()
            .map(|g| Game {
                id: g.id,
                title: g.title,
                author: g.author,
                cover: g.cover,
                page: g.page,
                version: g.version,
                platforms: g.platforms,
            })
            .collect())
    }

    pub fn files(&mut self, game_id: &str) -> Result<Vec<File>, PluginError> {
        self.refuel()?;
        let files = flatten(self.plugin.call_files(&mut self.store, game_id))?;
        Ok(files.into_iter().map(|f| File { id: f.id, name: f.name, size: f.size, platforms: f.platforms }).collect())
    }

    pub fn resolve(&mut self, game_id: &str, file_id: &str) -> Result<Download, PluginError> {
        self.refuel()?;
        let d = flatten(self.plugin.call_resolve(&mut self.store, game_id, file_id))?;
        Ok(Download { url: d.url, file_name: d.file_name, headers: d.headers })
    }
}

fn flatten<T>(r: wasmtime::Result<Result<T, String>>) -> Result<T, PluginError> {
    match r {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(msg)) => Err(PluginError::Plugin(msg)),
        Err(e) => Err(PluginError::Trap(format!("{e:#}"))),
    }
}
