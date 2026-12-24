// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN root this agent pins
//! ([ADR-0281](../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 3).
//!
//! A store whose `store_lan_tls` node is not `OFF` serves HTTPS under the deployment's own root, which
//! no public trust store holds. The agent pins that root **at its pairing**: whoever pairs the
//! machine reads the root's fingerprint off POS Console → Devices and runs
//! `pos_print_agent --pin-store-root <fingerprint>`. The agent downloads the root from the store
//! server's always-on HTTP route, hashes it **itself**, and keeps it only if the hash matches what
//! the person typed. A fingerprint the store server sent would prove nothing: whoever could swap the
//! root on the wire could send the real fingerprint beside it.
//!
//! From then on an `https://` `edge_url` trusts that root and nothing else: not the bundled Mozilla
//! roots, not the machine's store. The configuration names the root's file and its full SHA-256, and
//! a file that no longer hashes to it stops the agent at start, where an operator reads why.
//!
//! The hash is the SHA-256 of the `ring` provider the agent's TLS stack already links, reached through
//! rustls's public cipher-suite API, so pinning adds no dependency.

use std::path::Path;

use tokio_rustls::rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256;
use tokio_rustls::rustls::pki_types::CertificateDer;
use tokio_rustls::rustls::pki_types::pem::PemObject as _;

use crate::AgentError;

/// Where the store server serves its root as DER, on HTTP, in every mode (ADR-0281 decision 4).
pub const ROOT_PATH: &str = "/api/pair/ca?format=der";

/// The command-line flag that pins the root at pairing.
pub const PIN_FLAG: &str = "--pin-store-root";

/// The SHA-256 of `bytes`, from the rustls `ring` provider's own hash.
///
/// # Errors
///
/// [`AgentError::Config`] if the provider has no TLS 1.3 SHA-256 suite, which a build of rustls with
/// `ring` always has; a `Result` only to stay panic-free.
pub fn sha256(bytes: &[u8]) -> Result<[u8; 32], AgentError> {
    let suite = TLS13_AES_128_GCM_SHA256
        .tls13()
        .ok_or_else(|| AgentError::Config("rustls has no TLS 1.3 SHA-256 suite".to_owned()))?;
    let output = suite.common.hash_provider.hash(bytes);
    <[u8; 32]>::try_from(output.as_ref())
        .map_err(|_ignored| AgentError::Config("the hash is not 32 bytes".to_owned()))
}

/// The full form: 32 bytes, upper-case hex, colon-separated (`3F:2A:…`).
#[must_use]
pub fn colon_hex(digest: &[u8; 32]) -> String {
    digest
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// The short form a person compares: the first 16 bytes as 8 groups of 4 hex digits.
#[must_use]
pub fn short_form(digest: &[u8; 32]) -> String {
    digest
        .chunks(2)
        .take(8)
        .map(|pair| {
            pair.iter()
                .map(|byte| format!("{byte:02X}"))
                .collect::<Vec<_>>()
                .concat()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The hex digits of a typed fingerprint, upper-cased, separators dropped. `None` unless it is the
/// short form (32 digits) or the full form (64 digits).
#[must_use]
pub fn typed_digits(text: &str) -> Option<String> {
    let digits: String = text
        .chars()
        .filter(|character| !matches!(character, ':' | ' ' | '-'))
        .collect();
    let well_formed = digits
        .chars()
        .all(|character| character.is_ascii_hexdigit())
        && (digits.len() == 32 || digits.len() == 64);
    well_formed.then(|| digits.to_ascii_uppercase())
}

/// Whether `digest` is the fingerprint the person typed, in either form.
#[must_use]
pub fn matches(digest: &[u8; 32], typed: &str) -> bool {
    let Some(digits) = typed_digits(typed) else {
        return false;
    };
    let ours = colon_hex(digest).replace(':', "");
    ours.starts_with(&digits)
}

/// A root this agent trusts, checked against the fingerprint it was pinned by.
#[derive(Debug, Clone)]
pub struct StoreRoot {
    der: CertificateDer<'static>,
    digest: [u8; 32],
}

impl StoreRoot {
    /// Accepts `bytes` (DER, or one PEM certificate) only if it hashes to `expected`.
    ///
    /// # Errors
    ///
    /// [`AgentError::Config`] if the bytes are not a certificate, or hash to something else: the
    /// message names both short forms, so the person sees which side is wrong.
    pub fn checked(bytes: &[u8], expected: &str) -> Result<Self, AgentError> {
        let der = if bytes.starts_with(b"-----BEGIN") {
            CertificateDer::from_pem_slice(bytes).map_err(|error| {
                AgentError::Config(format!("the store root is not PEM: {error}"))
            })?
        } else {
            CertificateDer::from(bytes.to_vec())
        };
        if der.as_ref().is_empty() {
            return Err(AgentError::Config("the store root is empty".to_owned()));
        }
        let digest = sha256(der.as_ref())?;
        if typed_digits(expected).is_none() {
            return Err(AgentError::Config(
                "the store root's fingerprint must be 8 groups of 4 hex digits (as POS Console \
                 shows it) or the full SHA-256"
                    .to_owned(),
            ));
        }
        if !matches(&digest, expected) {
            return Err(AgentError::Config(format!(
                "the store root's fingerprint is {}, not {}: do not pin it, and check with POS \
                 Console → Devices",
                short_form(&digest),
                expected.trim()
            )));
        }
        Ok(Self { der, digest })
    }

    /// Reads a pinned root from `path` and checks it against `expected`.
    ///
    /// # Errors
    ///
    /// [`AgentError::Config`] if the file cannot be read or no longer hashes to `expected`.
    pub fn load(path: &Path, expected: &str) -> Result<Self, AgentError> {
        let bytes = std::fs::read(path).map_err(|error| {
            AgentError::Config(format!(
                "the store root {} could not be read: {error}",
                path.display()
            ))
        })?;
        Self::checked(&bytes, expected)
    }

    /// Writes the root to `path` as DER.
    ///
    /// # Errors
    ///
    /// [`AgentError::Config`] if the file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), AgentError> {
        std::fs::write(path, self.der.as_ref()).map_err(|error| {
            AgentError::Config(format!(
                "the store root could not be written to {}: {error}",
                path.display()
            ))
        })
    }

    /// The certificate, for a root store that holds it alone.
    #[must_use]
    pub fn certificate(&self) -> CertificateDer<'static> {
        self.der.clone()
    }

    /// The full fingerprint, for the configuration.
    #[must_use]
    pub fn fingerprint_sha256(&self) -> String {
        colon_hex(&self.digest)
    }

    /// The short fingerprint, for a person.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        short_form(&self.digest)
    }
}

#[cfg(test)]
mod tests {
    use super::{StoreRoot, colon_hex, matches, sha256, short_form, typed_digits};

    /// A few bytes standing for a certificate: the pin hashes bytes and never parses them.
    const DER: &[u8] = b"0\x03\x02\x01\x00";

    #[test]
    fn sha256_is_sha256() {
        // FIPS 180-2's "abc" vector.
        let digest = sha256(b"abc").expect("hash");
        assert_eq!(
            colon_hex(&digest).replace(':', ""),
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        );
        assert_eq!(
            short_form(&digest),
            "BA78 16BF 8F01 CFEA 4141 40DE 5DAE 2223"
        );
    }

    #[test]
    fn either_form_matches_whatever_its_separators() {
        let digest = sha256(b"abc").expect("hash");
        assert!(matches(&digest, "BA78 16BF 8F01 CFEA 4141 40DE 5DAE 2223"));
        assert!(matches(&digest, "ba7816bf8f01cfea414140de5dae2223"));
        assert!(matches(&digest, &colon_hex(&digest)));
        assert!(!matches(&digest, "BA78 16BF 8F01 CFEA 4141 40DE 5DAE 2224"));
        // A prefix that is neither form is not a fingerprint at all.
        assert!(!matches(&digest, "BA78 16BF"));
        assert!(typed_digits("not hex at all, not hex at all!!").is_none());
    }

    #[test]
    fn a_root_that_hashes_to_something_else_is_refused() {
        let digest = sha256(DER).expect("hash");
        let pinned = StoreRoot::checked(DER, &short_form(&digest)).expect("the typed short form");
        assert_eq!(pinned.fingerprint_sha256(), colon_hex(&digest));
        let refused = StoreRoot::checked(DER, "0000 0000 0000 0000 0000 0000 0000 0000")
            .expect_err("another root");
        assert!(
            refused.to_string().contains(&short_form(&digest)),
            "the refusal names what was downloaded: {refused}"
        );
        assert!(StoreRoot::checked(b"", &short_form(&digest)).is_err());
        assert!(StoreRoot::checked(DER, "short").is_err());
    }

    #[test]
    fn a_pinned_root_survives_its_file_and_a_changed_file_does_not() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("store-lan-root.der");
        let root = StoreRoot::checked(DER, &colon_hex(&sha256(DER).expect("hash"))).expect("pin");
        root.save(&path).expect("save");
        assert!(StoreRoot::load(&path, &root.fingerprint_sha256()).is_ok());
        std::fs::write(&path, b"0\x03\x02\x01\x01").expect("tamper");
        assert!(StoreRoot::load(&path, &root.fingerprint_sha256()).is_err());
    }
}
