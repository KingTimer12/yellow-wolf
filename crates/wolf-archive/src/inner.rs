//! Post-processing of files extracted from `BasicData` (Game.dat, databases,
//! common events). Encrypted inner formats are detected here; decrypting them
//! belongs to `wolf-data` (see Plan 2).

/// Prefix some Wolf v3 games put in front of their data files.
pub(crate) const ANTI_UNPACK_PREFIX: &[u8] = b"Extracting data from encrypted files violates the guidelines.\0";

const PREFIXED: &[&str] = &["game.dat", "cdatabase.dat", "database.dat", "commonevent.dat"];
const DATA_FILES: &[&str] = &[
    "game.dat",
    "commonevent.dat",
    "database.dat",
    "cdatabase.dat",
    "sysdatabase.dat",
    "tilesetdata.dat",
];

/// Removes the anti-unpack prefix from the data files that may carry it.
pub(crate) fn strip_anti_unpack_prefix(file_name: &str, bytes: Vec<u8>) -> Vec<u8> {
    let lower = file_name.to_ascii_lowercase();
    if PREFIXED.contains(&lower.as_str()) && bytes.starts_with(ANTI_UNPACK_PREFIX) {
        bytes[ANTI_UNPACK_PREFIX.len()..].to_vec()
    } else {
        bytes
    }
}

/// True for a Wolf data file stored with the Pro inner encryption
/// (second byte `0x50`), which this crate leaves as-is.
pub(crate) fn is_encrypted_inner(file_name: &str, bytes: &[u8]) -> bool {
    DATA_FILES.contains(&file_name.to_ascii_lowercase().as_str()) && bytes.get(1) == Some(&0x50)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_anti_unpack_prefix() {
        let mut b = ANTI_UNPACK_PREFIX.to_vec();
        b.extend_from_slice(b"\0\0rest");
        assert_eq!(strip_anti_unpack_prefix("Game.dat", b), b"\0\0rest");
    }

    #[test]
    fn prefix_kept_for_other_files() {
        let mut b = ANTI_UNPACK_PREFIX.to_vec();
        b.extend_from_slice(b"x");
        assert_eq!(strip_anti_unpack_prefix("picture.png", b.clone()), b);
    }

    #[test]
    fn detects_encrypted_inner_files() {
        assert!(is_encrypted_inner("CommonEvent.dat", &[0x00, 0x50, 0, 0, 0, 0x55]));
        assert!(!is_encrypted_inner("CommonEvent.dat", &[0x00, 0x57, 0x00, 0x00, 0x4F, 0x4C]));
        assert!(!is_encrypted_inner("icon.png", &[0x00, 0x50]));
    }
}
