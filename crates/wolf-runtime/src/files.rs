use std::collections::HashMap;

/// Read access to a game's `Data/` files by Wolf path (`MapChip/a.png`, any case,
/// `\` or `/`). `None` when the file does not exist or cannot be read.
pub trait Files {
    fn read(&self, path: &str) -> Option<Vec<u8>>;
}

impl Files for wolf_vfs::GameFs {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        wolf_vfs::GameFs::read(self, &format!("Data/{path}")).ok()
    }
}

/// In-memory files keyed by normalized path (lowercase, `/`); handy for tests and tools.
impl Files for HashMap<String, Vec<u8>> {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.get(&normalize(path)).cloned()
    }
}

/// Lowercases and turns `\` into `/`, the key form used by caches and [`HashMap`] files.
pub fn normalize(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}
