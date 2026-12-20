use serde::Deserialize;
use std::fs;
use std::path::PathBuf;

/// A plugin's `<id>.toml`, next to `<id>.wasm`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Host patterns the plugin may fetch from; `*` is a wildcard (`*.itch.io`).
    pub allowed_hosts: Vec<String>,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }
}

/// Whether `host` matches one of `patterns` (case-insensitive wildcards).
pub fn host_allowed(patterns: &[String], host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    patterns.iter().any(|p| wildmatch::WildMatch::new(&p.to_ascii_lowercase()).matches(&host))
}

/// Finds `<name>.toml` manifests with a `<name>.wasm` next to them in `dirs`, sorted by path.
/// Unreadable or invalid manifests are skipped with a warning.
pub fn discover(dirs: &[PathBuf]) -> Vec<(PathBuf, Manifest)> {
    let mut found = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        let mut tomls: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("toml")))
            .collect();
        tomls.sort();
        for toml_path in tomls {
            let wasm = toml_path.with_extension("wasm");
            if !wasm.is_file() {
                continue;
            }
            match fs::read_to_string(&toml_path).map_err(|e| e.to_string()).and_then(|t| Manifest::parse(&t).map_err(|e| e.to_string())) {
                Ok(m) => found.push((wasm, m)),
                Err(e) => tracing::warn!("skipping plugin manifest {}: {e}", toml_path.display()),
            }
        }
    }
    found
}
