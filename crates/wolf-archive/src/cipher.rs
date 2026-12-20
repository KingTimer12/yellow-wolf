//! Stream ciphers applied to archive bytes.

use crate::key::{key_conv, key_create};
use crate::wolf::crypt::WolfTable;

/// How archive bytes are encrypted.
pub(crate) enum Cipher {
    None,
    Dx { global: [u8; 7] },
    Wolf(Box<WolfTable>),
}

impl Cipher {
    pub(crate) fn dx(key_string: &[u8]) -> Cipher {
        Cipher::Dx { global: key_create(key_string) }
    }

    /// Decrypts `data`, which sits at cipher stream position `pos`.
    pub(crate) fn apply(&self, data: &mut [u8], pos: u64, file_key: Option<&[u8; 7]>) {
        match self {
            Cipher::None => {}
            Cipher::Dx { global } => key_conv(data, pos, file_key.unwrap_or(global)),
            Cipher::Wolf(table) => table.xor(data, pos),
        }
    }

    pub(crate) fn uses_file_keys(&self) -> bool {
        matches!(self, Cipher::Dx { .. })
    }
}
