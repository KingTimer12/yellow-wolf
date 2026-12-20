//! Hosts WebAssembly source plugins (component model) that list games and resolve downloads.
//!
//! A plugin's only way out is the `http` import, checked here: `https` only, a host from the
//! manifest's `allowed_hosts`, no redirects followed. WASI is linked with an empty context.

mod host;
mod manifest;
mod transport;

pub use host::{Download, File, Game, PluginError, Source};
pub use manifest::{Manifest, discover, host_allowed};
pub use transport::{HttpRequest, HttpResponse, Transport, UreqTransport};
