// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN root this device trusts (ADR-0281 decision 3, ADR-0286).
//!
//! A store whose `store_lan_tls` node is `OFFERED` or `REQUIRED` serves HTTPS under the deployment's
//! own root. After pairing, POS Desktop reads the root from `GET /api/pair/ca?format=json` over the
//! pairing connection, which is plain HTTP, and:
//!
//! 1. **hashes it itself** (`sha2`, ADR-0286). The fingerprint the store server sends beside the root
//!    proves nothing, since whoever swaps the root can send the real fingerprint; a root whose own
//!    hash differs from the one sent is refused outright, and the person compares the hash computed
//!    here with POS Console → Devices before saying yes;
//! 2. adds it to **the current user's** trust store, so the till's webview trusts the store's
//!    certificate: `certutil -user -addstore Root` on Windows, which shows Windows' own confirmation
//!    with the certificate's thumbprint. On Linux the webview (`WebKitGTK`) reads the system store
//!    only, which needs an administrator; the app adds the root to the user's NSS database when
//!    `certutil` is there (it serves a browser on the same machine) and the guide gives the system
//!    command;
//! 3. **pins** it: the app's own calls to the HTTPS origin trust this root and nothing else.
//!
//! The root is kept in the credential store beside the token, under the HTTPS origin.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use ureq::tls::{Certificate, RootCerts, TlsConfig};

use crate::address::EdgeOrigin;

/// The route the store server always serves on HTTP, in every mode.
pub(crate) const TRUST_PATH: &str = "/api/pair/ca?format=json";

/// What `GET /api/pair/ca?format=json` says. Every field is optional: an older store server does
/// not serve the route at all.
#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct StoreTrust {
    /// `STORE_LAN_TLS_MODE_*`. Anything unknown is `OFF`.
    #[serde(default)]
    pub(crate) mode: String,
    /// Non-null only while the HTTPS listener is serving.
    #[serde(default)]
    pub(crate) https_port: Option<u16>,
    /// The root, PEM.
    #[serde(default)]
    pub(crate) root_pem: Option<String>,
    /// The store server's own full fingerprint, checked against ours.
    #[serde(default)]
    pub(crate) fingerprint_sha256: Option<String>,
}

impl StoreTrust {
    /// Whether the store asks devices to move to HTTPS now: `OFFERED` or `REQUIRED`, with a port.
    pub(crate) fn wants_https(&self) -> bool {
        self.https_port.is_some()
            && matches!(
                self.mode.as_str(),
                "STORE_LAN_TLS_MODE_OFFERED" | "STORE_LAN_TLS_MODE_REQUIRED"
            )
    }

    /// Whether HTTP is no longer a fallback.
    pub(crate) fn required(&self) -> bool {
        self.mode == "STORE_LAN_TLS_MODE_REQUIRED"
    }
}

/// Why a root was not taken.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RootError {
    /// The store server sent no root, or one that is not a PEM certificate.
    NotACertificate,
    /// The root hashes to something other than what the store server said.
    Mismatch,
}

/// A root this device has hashed itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinnedRoot {
    pem: String,
    der: Vec<u8>,
    digest: [u8; 32],
}

impl PinnedRoot {
    /// Reads a PEM root and hashes its DER.
    pub(crate) fn from_pem(pem: &str) -> Result<Self, RootError> {
        let certificate =
            Certificate::from_pem(pem.as_bytes()).map_err(|_ignored| RootError::NotACertificate)?;
        let der = certificate.der().to_vec();
        if der.is_empty() {
            return Err(RootError::NotACertificate);
        }
        let digest: [u8; 32] = Sha256::digest(&der).into();
        Ok(Self {
            pem: pem.to_owned(),
            der,
            digest,
        })
    }

    /// The root the store server offered, refused if it hashes to anything but what it claimed.
    pub(crate) fn from_trust(trust: &StoreTrust) -> Result<Self, RootError> {
        let root = Self::from_pem(
            trust
                .root_pem
                .as_deref()
                .ok_or(RootError::NotACertificate)?,
        )?;
        match trust.fingerprint_sha256.as_deref() {
            Some(claimed)
                if !claimed
                    .trim()
                    .eq_ignore_ascii_case(&root.fingerprint_sha256()) =>
            {
                Err(RootError::Mismatch)
            }
            _ => Ok(root),
        }
    }

    /// The PEM, for the credential store.
    pub(crate) fn pem(&self) -> &str {
        &self.pem
    }

    /// The DER, for the print agent's file.
    pub(crate) fn der(&self) -> &[u8] {
        &self.der
    }

    /// The full form: 32 bytes, upper-case hex, colon-separated.
    pub(crate) fn fingerprint_sha256(&self) -> String {
        self.digest
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":")
    }

    /// The short form the person compares with POS Console: 8 groups of 4 hex digits.
    pub(crate) fn fingerprint(&self) -> String {
        self.digest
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

    /// A TLS configuration that trusts this root alone.
    pub(crate) fn tls_config(&self) -> TlsConfig {
        TlsConfig::builder()
            .root_certs(RootCerts::Specific(Arc::new(vec![
                Certificate::from_der(&self.der).to_owned(),
            ])))
            .build()
    }
}

/// The HTTPS origin of the store server `origin` names: the same host, the HTTPS port.
pub(crate) fn https_origin(origin: &EdgeOrigin, port: u16) -> EdgeOrigin {
    origin.with_https_port(port)
}

/// Where the root went on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UserStore {
    /// Windows' `CurrentUser\Root`, which the till's `WebView2` trusts.
    Windows,
    /// The user's NSS database (`~/.pki/nssdb`), which a browser on the machine trusts. The app's own
    /// webview does not read it.
    LinuxNss,
    /// Nowhere the app can reach without an administrator; the guide gives the command.
    None,
}

impl UserStore {
    /// Whether the till's webview now trusts the store's certificate, so the till may move.
    pub(crate) fn webview_trusts(self) -> bool {
        self == Self::Windows
    }
}

/// Adds the root to the current user's trust store, writing it to `dir` first for the tool to read.
///
/// # Errors
///
/// A sentence for the log when the file cannot be written or the tool refuses. On Windows a refusal
/// includes the person pressing *No* on Windows' own confirmation.
pub(crate) fn add_to_user_store(root: &PinnedRoot, dir: &Path) -> Result<UserStore, String> {
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let file = dir.join("pos-store-lan-root.crt");
    std::fs::write(&file, root.pem()).map_err(|error| format!("{}: {error}", file.display()))?;
    if cfg!(target_os = "windows") {
        run(Command::new("certutil")
            .args(["-user", "-addstore", "Root"])
            .arg(&file))?;
        return Ok(UserStore::Windows);
    }
    if cfg!(target_os = "linux") {
        let Some(nssdb) = std::env::var_os("HOME").map(|home| Path::new(&home).join(".pki/nssdb"))
        else {
            return Ok(UserStore::None);
        };
        if !nssdb.is_dir() {
            return Ok(UserStore::None);
        }
        let database = format!("sql:{}", nssdb.display());
        let nickname = format!("POS store LAN root {}", root.fingerprint());
        return match run(Command::new("certutil")
            .args(["-d", &database, "-A", "-t", "C,,", "-n", &nickname, "-i"])
            .arg(&file))
        {
            Ok(()) => Ok(UserStore::LinuxNss),
            // No `certutil` (libnss3-tools) is an ordinary machine, not a failure.
            Err(error) => {
                log::info!("the root was not added to the user's NSS database: {error}");
                Ok(UserStore::None)
            }
        };
    }
    Ok(UserStore::None)
}

fn run(command: &mut Command) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|error| format!("could not run certutil: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "certutil refused ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{PinnedRoot, RootError, StoreTrust, UserStore};

    /// A self-signed P-256 certificate made for this test only (`openssl req -x509 -newkey ec
    /// -pkeyopt ec_paramgen_curve:P-256 -subj /CN=pos-station-test-root -days 1`). A certificate is
    /// public; its key was discarded. Inline because the repository ignores `*.pem` files.
    const ROOT_PEM: &str = "\
-----BEGIN CERTIFICATE-----
MIIBlTCCATugAwIBAgIUUDIffujcHxxaQXfBfbIpY1T4it0wCgYIKoZIzj0EAwIw
IDEeMBwGA1UEAwwVcG9zLXN0YXRpb24tdGVzdC1yb290MB4XDTI2MTIyMTA3NDIy
N1oXDTI2MTIyMjA3NDIyN1owIDEeMBwGA1UEAwwVcG9zLXN0YXRpb24tdGVzdC1y
b290MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAElOwdARL9NWBEsHkkLDmJe7Ji
mt1Bc1iH/tRml4PO0xAKg0W01mQXHS420YsAGHvJRsgqvUU3COCAG1pt38R8Z6NT
MFEwHQYDVR0OBBYEFD5crmKGrrCyPYuIammWP9UCXA1fMB8GA1UdIwQYMBaAFD5c
rmKGrrCyPYuIammWP9UCXA1fMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwID
SAAwRQIhAO+3+5ULZQaFd0vEYiixgUUlHpIfp9UV4coN/qfxdFauAiB5nm+RIElP
qP+YzNFS9xEsIXAxnlcifR9ThnrKLYBtWw==
-----END CERTIFICATE-----\n";
    /// Its SHA-256, from `openssl x509 -outform der | sha256sum`.
    const ROOT_SHA256: &str = "e06be575833125de2bd56a1c9f5e81b1e56a5d0621f52dcb24f6f56ce4f03ce4";

    fn offered(pem: Option<&str>, claimed: Option<&str>) -> StoreTrust {
        StoreTrust {
            mode: "STORE_LAN_TLS_MODE_OFFERED".to_owned(),
            https_port: Some(8443),
            root_pem: pem.map(str::to_owned),
            fingerprint_sha256: claimed.map(str::to_owned),
        }
    }

    #[test]
    fn the_root_is_hashed_here_and_named_in_both_forms() {
        let root = PinnedRoot::from_pem(ROOT_PEM).expect("a certificate");
        let expected = ROOT_SHA256.trim().to_ascii_uppercase();
        assert_eq!(root.fingerprint_sha256().replace(':', ""), expected);
        assert_eq!(
            root.fingerprint().replace(' ', ""),
            expected.get(..32).expect("64 digits")
        );
        assert_eq!(root.fingerprint().len(), 39);
    }

    #[test]
    fn a_root_that_is_not_what_the_server_claimed_is_refused() {
        let ours = PinnedRoot::from_pem(ROOT_PEM)
            .expect("a certificate")
            .fingerprint_sha256();
        assert!(PinnedRoot::from_trust(&offered(Some(ROOT_PEM), Some(&ours))).is_ok());
        assert!(
            PinnedRoot::from_trust(&offered(Some(ROOT_PEM), Some(&ours.to_lowercase()))).is_ok()
        );
        assert_eq!(
            PinnedRoot::from_trust(&offered(Some(ROOT_PEM), Some("00:11"))),
            Err(RootError::Mismatch)
        );
        assert_eq!(
            PinnedRoot::from_trust(&offered(None, Some(&ours))),
            Err(RootError::NotACertificate)
        );
        assert_eq!(
            PinnedRoot::from_trust(&offered(Some("not a certificate"), None)),
            Err(RootError::NotACertificate)
        );
    }

    #[test]
    fn only_offered_or_required_with_a_port_asks_for_https() {
        assert!(offered(None, None).wants_https());
        let mut trust = offered(None, None);
        trust.https_port = None;
        assert!(!trust.wants_https(), "no listener yet");
        for mode in [
            "STORE_LAN_TLS_MODE_OFF",
            "STORE_LAN_TLS_MODE_UNSPECIFIED",
            "SOMETHING_NEW",
            "",
        ] {
            let trust = StoreTrust {
                mode: mode.to_owned(),
                ..offered(None, None)
            };
            assert!(!trust.wants_https(), "{mode}");
        }
        let required = StoreTrust {
            mode: "STORE_LAN_TLS_MODE_REQUIRED".to_owned(),
            ..offered(None, None)
        };
        assert!(required.wants_https() && required.required());
    }

    #[test]
    fn an_older_store_server_reads_as_off() {
        let trust: StoreTrust = serde_json::from_str("{}").expect("all optional");
        assert!(!trust.wants_https());
    }

    #[test]
    fn only_the_windows_user_store_moves_the_webview() {
        assert!(UserStore::Windows.webview_trusts());
        assert!(!UserStore::LinuxNss.webview_trusts());
        assert!(!UserStore::None.webview_trusts());
    }
}
