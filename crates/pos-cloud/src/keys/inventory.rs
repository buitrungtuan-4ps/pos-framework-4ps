//! Which of the deployment's keys `cloud.toml` holds, by fingerprint
//! ([ADR-0280](../../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
//! rules 2, 3 and 5; the key register's K numbers).
//!
//! `pos-cloud keys status` reads the configuration file as text, not as [`crate::CloudConfig`], so
//! it reports a key even when another part of the file would refuse a boot, and so no secret type
//! needs a new accessor. A fingerprint is the first eight bytes of SHA-256 over a fixed label, the
//! key's name and its value: two deployments' keys never share one, it shows whether a key changed,
//! and it says nothing usable about a 256-bit secret.

use core::fmt::Write as _;

use sha2::{Digest as _, Sha256};

/// How the deployer keeps a key (ADR-0280 inventory, "Handed over").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandOver {
    /// In the encrypted key bundle.
    Bundle,
    /// Read once from the host and then gone.
    SingleUse,
    /// Given to the receiver that verifies it, and in the bundle.
    BundleAndReceiver,
}

impl HandOver {
    /// The words `keys status` prints.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bundle => "key bundle",
            Self::SingleUse => "single use",
            Self::BundleAndReceiver => "key bundle + the receiver",
        }
    }
}

/// A key `cloud.toml` may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeySpec {
    /// The key register's number, e.g. `K8`.
    pub register_id: &'static str,
    /// The `cloud.toml` key, at the top level.
    pub field: &'static str,
    /// How the deployer keeps it.
    pub hand_over: HandOver,
    /// Days between planned rotations, when it has a period.
    pub rotation_days: Option<u32>,
    /// What rotates it.
    pub rotation: &'static str,
    /// The command that rotates it on the host, when one does.
    pub command: Option<&'static str>,
}

/// Every key `cloud.toml` may hold, in register order.
pub const CLOUD_TOML_KEYS: &[KeySpec] = &[
    KeySpec {
        register_id: "K7",
        field: "archive_key_secret",
        hand_over: HandOver::Bundle,
        rotation_days: None,
        rotation: "planned versioned rotation (ADR-0280); until then keep the old value to read old archives",
        command: None,
    },
    KeySpec {
        register_id: "K8",
        field: "table_token_secret",
        hand_over: HandOver::Bundle,
        rotation_days: Some(365),
        rotation: "pos-cloud keys rotate table-token (30-day overlap), then reprint table codes",
        command: Some("pos-cloud keys rotate table-token"),
    },
    KeySpec {
        register_id: "K9",
        field: "internal_shared_secret",
        hand_over: HandOver::Bundle,
        rotation_days: Some(365),
        rotation: "new value, restart pos_cloud",
        command: None,
    },
    KeySpec {
        register_id: "K20",
        field: "alert_webhook_secret",
        hand_over: HandOver::BundleAndReceiver,
        rotation_days: Some(365),
        rotation: "new value here and at the receiver",
        command: None,
    },
    KeySpec {
        register_id: "K23",
        field: "integration_secret",
        hand_over: HandOver::Bundle,
        rotation_days: None,
        rotation: "pos-cloud keys reseal per tenant first (ADR-0217), then retire",
        command: Some("pos-cloud keys reseal --tenant <tenant_id>"),
    },
    KeySpec {
        register_id: "K26",
        field: "admin_setup_token",
        hand_over: HandOver::SingleUse,
        rotation_days: None,
        rotation: "removed after the first enrolment; deploy/reset-admin.sh mints a new one",
        command: Some("deploy/reset-admin.sh"),
    },
];

/// The deployment's store-LAN root (ADR-0281 decision 1): not in `cloud.toml` but in the database,
/// its private key sealed under the environment key. `pos-cloud keys bundle --store-lan-root` puts
/// it in the key bundle. Rotating it (ADR-0281 decision 7) is not built yet; a store's intermediate
/// rotates by re-activating its store server.
pub const STORE_LAN_ROOT: KeySpec = KeySpec {
    register_id: "K21",
    field: "store_lan_root",
    hand_over: HandOver::Bundle,
    rotation_days: None,
    rotation: "on need, from the Keys screen once root rotation is built (ADR-0281 decision 7)",
    command: None,
};

/// The line `pos-cloud keys status` prints for the store-LAN root, which it does not read: the root
/// is in the database, and `status` needs none.
#[must_use]
pub fn render_store_lan_root() -> String {
    format!(
        "{:<4} {:<23} {:<20} {:<26} on need: {}\n",
        STORE_LAN_ROOT.register_id,
        STORE_LAN_ROOT.field,
        "(in the database)",
        "key bundle (--store-lan-root)",
        STORE_LAN_ROOT.rotation,
    )
}

/// One key's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyStatus {
    /// Which key.
    pub spec: KeySpec,
    /// Its fingerprint, `None` when the file does not hold it.
    pub fingerprint: Option<String>,
}

/// Why `cloud.toml` could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("cloud.toml is not valid TOML")]
pub struct InventoryError;

/// The fingerprint of `value` as the key `name`: four groups of four hexadecimal digits.
#[must_use]
pub fn fingerprint(name: &str, value: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"pos-key-fingerprint/v1\0");
    digest.update(name.as_bytes());
    digest.update(b"\0");
    digest.update(value);
    let hash = digest.finalize();
    let mut out = String::with_capacity(19);
    for (index, byte) in hash.iter().take(8).enumerate() {
        if index > 0 && index.is_multiple_of(2) {
            out.push('-');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Each key in [`CLOUD_TOML_KEYS`] and whether `cloud_toml` holds it.
///
/// # Errors
///
/// [`InventoryError`] when the text is not TOML.
pub fn status(cloud_toml: &str) -> Result<Vec<KeyStatus>, InventoryError> {
    let table: toml::Table = cloud_toml.parse().map_err(|_error| InventoryError)?;
    Ok(CLOUD_TOML_KEYS
        .iter()
        .map(|spec| KeyStatus {
            spec: *spec,
            fingerprint: table
                .get(spec.field)
                .and_then(toml::Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(|value| fingerprint(spec.field, value.trim().as_bytes())),
        })
        .collect())
}

/// The table `pos-cloud keys status` prints: one line per key, never a value.
#[must_use]
pub fn render(statuses: &[KeyStatus]) -> String {
    let mut out = String::from(
        "key  name                    fingerprint          kept in                    rotation\n",
    );
    for status in statuses {
        let period = status
            .spec
            .rotation_days
            .map_or_else(|| "on need".to_owned(), |days| format!("every {days} days"));
        let _ = writeln!(
            out,
            "{:<4} {:<23} {:<20} {:<26} {}: {}",
            status.spec.register_id,
            status.spec.field,
            status.fingerprint.as_deref().unwrap_or("(not set)"),
            status.spec.hand_over.label(),
            period,
            status.spec.rotation,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "database_url = \"host=postgres\"\n\
        table_token_secret = \"throwaway-table-token-for-tests\"\n\
        internal_shared_secret = \"throwaway-internal-for-tests\"\n";

    #[test]
    fn status_lists_every_key_and_fingerprints_only_those_present() -> Result<(), InventoryError> {
        let statuses = status(SAMPLE)?;
        assert_eq!(statuses.len(), CLOUD_TOML_KEYS.len());
        let held: Vec<&str> = statuses
            .iter()
            .filter(|status| status.fingerprint.is_some())
            .map(|status| status.spec.field)
            .collect();
        assert_eq!(held, ["table_token_secret", "internal_shared_secret"]);
        Ok(())
    }

    #[test]
    fn the_table_never_prints_a_value() -> Result<(), InventoryError> {
        let rendered = render(&status(SAMPLE)?);
        assert!(!rendered.contains("throwaway"));
        assert!(rendered.contains("(not set)"));
        Ok(())
    }

    #[test]
    fn a_fingerprint_changes_with_the_value_and_with_the_name() {
        let one = fingerprint("table_token_secret", b"a");
        assert_eq!(one.len(), 19);
        assert_ne!(one, fingerprint("table_token_secret", b"b"));
        assert_ne!(one, fingerprint("internal_shared_secret", b"a"));
        assert_eq!(one, fingerprint("table_token_secret", b"a"));
    }

    #[test]
    fn invalid_toml_is_an_error_not_an_empty_list() {
        assert_eq!(status("= nope"), Err(InventoryError));
    }
}
