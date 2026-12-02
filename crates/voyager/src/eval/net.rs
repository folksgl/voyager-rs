//! The embedded net (D-25, D-4, INVARIANT 28).
//!
//! The net file is committed beside its provenance record in `crates/voyager/net/` and compiled
//! into the binary; there is no runtime net loading. Its SHA-256 is recorded here and checked by
//! test against both the bytes and the provenance file. At startup, [`load`] parses it through the
//! inference crate, which validates the format, architecture and checksum.
//!
//! Changing the net or the inference crate version changes `bench`: it is a functional change
//! that needs an SPRT (D-39, D-41).

use voyager_nnue::Network;

/// The committed net file's name, from the net project's release `v1d-40`.
pub const NET_FILE: &str = "v1d-40.vynn";

/// SHA-256 of [`NET_FILE`], as recorded in `net/PROVENANCE.json`.
pub const NET_SHA256: &str = "ebc05758e7c605d667ae72a2088fa5d5ad348e834ed37c84f149eeed0b11b41e";

/// The net's bytes, embedded at compile time.
static NET: &[u8] = include_bytes!("../../net/v1d-40.vynn");

/// Why the embedded net could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    /// The inference crate rejected the embedded bytes.
    #[error("the embedded net {NET_FILE} is invalid: {0}")]
    Invalid(#[from] voyager_nnue::Error),
}

/// Parses the embedded net. Called once at startup; the result is shared read-only.
///
/// # Errors
///
/// [`NetError::Invalid`] if the inference crate rejects the bytes — a wrong format or
/// architecture version for the pinned crate, or a corrupted file.
pub fn load() -> Result<Network, NetError> {
    Ok(Network::from_bytes(NET)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::fmt::Write;

    #[test]
    fn embedded_bytes_match_the_recorded_hash() {
        let digest = Sha256::digest(NET)
            .iter()
            .fold(String::new(), |mut hex, byte| {
                write!(hex, "{byte:02x}").unwrap();
                hex
            });
        assert_eq!(digest, NET_SHA256);
    }

    #[test]
    fn provenance_records_the_same_hash_and_file() {
        let provenance = include_str!("../../net/PROVENANCE.json");
        assert!(
            provenance.contains(NET_SHA256),
            "PROVENANCE.json names another net"
        );
        assert!(provenance.contains(NET_FILE));
        assert!(
            provenance.contains("MIT OR Apache-2.0"),
            "D-4: the net's license"
        );
    }

    #[test]
    fn the_embedded_net_loads() {
        assert!(load().is_ok());
        assert_eq!(NET.len(), Network::FILE_SIZE);
    }
}
