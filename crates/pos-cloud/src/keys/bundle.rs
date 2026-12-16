//! The key bundle: everything a deployer must keep, in one encrypted file
//! ([ADR-0280](../../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
//! rule 2).
//!
//! A bundle is a list of named files (the host's `secrets/cloud.toml`, `pos.env`, `nats.conf`, the
//! private CA key, the rclone configuration, …) sealed with XChaCha20-Poly1305 under a key that
//! Argon2id derives from a **recovery passphrase**. The passphrase is generated here, shown once,
//! and written by the deployer on the recovery sheet; it is never stored next to the bundle.
//!
//! The layout is `POSKEYB1` ‖ Argon2id memory (KiB, u32 LE) ‖ passes (u32 LE) ‖ lanes (u32 LE) ‖
//! salt (16) ‖ nonce (24) ‖ ciphertext. Everything before the ciphertext is the associated data, so
//! a header changed to weaken the derivation makes the bundle fail to open rather than open faster.
//! The plaintext is JSON: the creation time and each file's name and base64 contents.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

/// The eight bytes every bundle begins with.
pub const BUNDLE_MAGIC: &[u8; 8] = b"POSKEYB1";

/// The most files one bundle carries, and the most bytes one file may hold.
pub const BUNDLE_FILES_MAX: usize = 64;
/// See [`BUNDLE_FILES_MAX`].
pub const BUNDLE_FILE_BYTES_MAX: usize = 1024 * 1024;

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = BUNDLE_MAGIC.len() + 12 + SALT_LEN + NONCE_LEN;
/// Crockford base32: no I, L, O or U, so a passphrase copied by hand from paper reads back.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Random bytes in a passphrase: 160 bits, 32 base32 characters.
const PASSPHRASE_BYTES: usize = 20;

/// How hard the passphrase is stretched. [`DerivationCost::STANDARD`] is what a real bundle uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DerivationCost {
    /// Argon2id memory in KiB.
    pub memory_kib: u32,
    /// Argon2id passes.
    pub passes: u32,
    /// Argon2id lanes.
    pub lanes: u32,
}

impl DerivationCost {
    /// 64 MiB, three passes, one lane: about a second on a store-class CPU, once per bundle.
    pub const STANDARD: Self = Self {
        memory_kib: 64 * 1024,
        passes: 3,
        lanes: 1,
    };
    /// The least a bundle may claim. A header asking for less is refused before any work.
    pub const FLOOR: Self = Self {
        memory_kib: 8 * 1024,
        passes: 1,
        lanes: 1,
    };
}

/// One file in a bundle.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BundleFile {
    /// The file's name as it is restored, e.g. `cloud.toml` or `nats-ca/ca.key`.
    pub name: String,
    /// Its bytes. Never printed by `Debug`.
    #[serde(with = "b64")]
    pub contents: Vec<u8>,
}

impl core::fmt::Debug for BundleFile {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("BundleFile")
            .field("name", &self.name)
            .field("bytes", &self.contents.len())
            .finish()
    }
}

/// What a bundle holds once opened.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Bundle {
    /// When it was made, Unix milliseconds.
    pub created_time: i64,
    /// Its files, in the order they were given.
    pub files: Vec<BundleFile>,
}

/// Why a bundle could not be made or opened. No variant carries key material.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BundleError {
    /// The operating system gave no randomness.
    #[error("the operating system gave no randomness")]
    Entropy,
    /// Too many files, a file too large, an empty or unsafe name, or a name given twice.
    #[error("the bundle cannot hold this: {0}")]
    Refused(&'static str),
    /// The bytes are not a bundle, or ask for a derivation below the floor.
    #[error("this is not a key bundle")]
    NotABundle,
    /// The passphrase is wrong or the file was changed.
    #[error("the passphrase is wrong, or the bundle was changed")]
    Unopened,
}

/// A new recovery passphrase: 32 Crockford base32 characters in eight groups of four.
///
/// # Errors
///
/// [`BundleError::Entropy`] when the operating system gives no randomness.
pub fn new_passphrase() -> Result<Zeroizing<String>, BundleError> {
    let mut bytes = Zeroizing::new([0_u8; PASSPHRASE_BYTES]);
    getrandom::fill(bytes.as_mut_slice()).map_err(|_error| BundleError::Entropy)?;
    let mut out = Zeroizing::new(String::with_capacity(39));
    let (mut buffer, mut bits) = (0_u32, 0_u32);
    let mut written = 0_usize;
    for byte in bytes.iter() {
        buffer = (buffer << 8) | u32::from(*byte);
        bits = bits.saturating_add(8);
        while bits >= 5 {
            bits = bits.saturating_sub(5);
            let index = usize::try_from((buffer >> bits) & 31).unwrap_or(0);
            if written > 0 && written.is_multiple_of(4) {
                out.push('-');
            }
            out.push(char::from(ALPHABET.get(index).copied().unwrap_or(b'0')));
            written = written.saturating_add(1);
        }
    }
    Ok(out)
}

/// The passphrase as typed back: groups and case do not matter.
fn normalise(passphrase: &str) -> Zeroizing<String> {
    Zeroizing::new(
        passphrase
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|character| character.to_ascii_uppercase())
            .collect(),
    )
}

fn derive(
    passphrase: &str,
    salt: &[u8],
    cost: DerivationCost,
) -> Result<Zeroizing<[u8; 32]>, BundleError> {
    let params = Params::new(cost.memory_kib, cost.passes, cost.lanes, Some(32))
        .map_err(|_error| BundleError::NotABundle)?;
    let mut key = Zeroizing::new([0_u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(normalise(passphrase).as_bytes(), salt, key.as_mut_slice())
        .map_err(|_error| BundleError::NotABundle)?;
    Ok(key)
}

fn check(files: &[BundleFile]) -> Result<(), BundleError> {
    if files.is_empty() || files.len() > BUNDLE_FILES_MAX {
        return Err(BundleError::Refused("between 1 and 64 files"));
    }
    for (index, file) in files.iter().enumerate() {
        let name = file.name.as_str();
        if name.is_empty()
            || name.starts_with('/')
            || name.contains('\\')
            || name.split('/').any(|part| part.is_empty() || part == "..")
        {
            return Err(BundleError::Refused("a file name must be a relative path"));
        }
        if file.contents.len() > BUNDLE_FILE_BYTES_MAX {
            return Err(BundleError::Refused("a file is larger than 1 MiB"));
        }
        if files
            .iter()
            .take(index)
            .any(|other| other.name == file.name)
        {
            return Err(BundleError::Refused("a file name is given twice"));
        }
    }
    Ok(())
}

/// Seals `bundle` under `passphrase` at [`DerivationCost::STANDARD`].
///
/// # Errors
///
/// [`BundleError::Refused`] when the files break a limit, [`BundleError::Entropy`] without
/// randomness.
pub fn seal(bundle: &Bundle, passphrase: &str) -> Result<Vec<u8>, BundleError> {
    seal_with(bundle, passphrase, DerivationCost::STANDARD)
}

/// [`seal`] at a chosen cost, which may not be below [`DerivationCost::FLOOR`].
///
/// # Errors
///
/// As [`seal`], and [`BundleError::Refused`] for a cost below the floor.
pub fn seal_with(
    bundle: &Bundle,
    passphrase: &str,
    cost: DerivationCost,
) -> Result<Vec<u8>, BundleError> {
    check(&bundle.files)?;
    if below_floor(cost) {
        return Err(BundleError::Refused(
            "the derivation cost is below the floor",
        ));
    }
    let mut salt = [0_u8; SALT_LEN];
    let mut nonce = [0_u8; NONCE_LEN];
    getrandom::fill(&mut salt).map_err(|_error| BundleError::Entropy)?;
    getrandom::fill(&mut nonce).map_err(|_error| BundleError::Entropy)?;
    let mut out = Vec::with_capacity(HEADER_LEN);
    out.extend_from_slice(BUNDLE_MAGIC);
    out.extend_from_slice(&cost.memory_kib.to_le_bytes());
    out.extend_from_slice(&cost.passes.to_le_bytes());
    out.extend_from_slice(&cost.lanes.to_le_bytes());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    let plain =
        Zeroizing::new(serde_json::to_vec(bundle).map_err(|_error| BundleError::Refused("json"))?);
    let key = derive(passphrase, &salt, cost)?;
    let sealed = XChaCha20Poly1305::new((&*key).into())
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plain.as_slice(),
                aad: &out,
            },
        )
        .map_err(|_error| BundleError::Refused("encryption"))?;
    out.extend_from_slice(&sealed);
    Ok(out)
}

const fn below_floor(cost: DerivationCost) -> bool {
    cost.memory_kib < DerivationCost::FLOOR.memory_kib
        || cost.passes < DerivationCost::FLOOR.passes
        || cost.lanes < DerivationCost::FLOOR.lanes
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

/// Opens a bundle [`seal`] made.
///
/// # Errors
///
/// [`BundleError::NotABundle`] for bytes that are not one (or claim a cost below the floor or above
/// four times the standard), [`BundleError::Unopened`] for a wrong passphrase or a changed file.
pub fn open(bytes: &[u8], passphrase: &str) -> Result<Bundle, BundleError> {
    if bytes.len() <= HEADER_LEN || bytes.get(..BUNDLE_MAGIC.len()) != Some(BUNDLE_MAGIC) {
        return Err(BundleError::NotABundle);
    }
    let at = BUNDLE_MAGIC.len();
    let cost = DerivationCost {
        memory_kib: word(bytes, at).ok_or(BundleError::NotABundle)?,
        passes: word(bytes, at.saturating_add(4)).ok_or(BundleError::NotABundle)?,
        lanes: word(bytes, at.saturating_add(8)).ok_or(BundleError::NotABundle)?,
    };
    let ceiling = DerivationCost::STANDARD;
    if below_floor(cost)
        || cost.memory_kib > ceiling.memory_kib.saturating_mul(4)
        || cost.passes > ceiling.passes.saturating_mul(4)
        || cost.lanes > 16
    {
        return Err(BundleError::NotABundle);
    }
    let salt_at = at.saturating_add(12);
    let nonce_at = salt_at.saturating_add(SALT_LEN);
    let salt = bytes
        .get(salt_at..nonce_at)
        .ok_or(BundleError::NotABundle)?;
    let nonce = bytes
        .get(nonce_at..HEADER_LEN)
        .ok_or(BundleError::NotABundle)?;
    let nonce = XNonce::try_from(nonce).map_err(|_error| BundleError::NotABundle)?;
    let header = bytes.get(..HEADER_LEN).ok_or(BundleError::NotABundle)?;
    let body = bytes.get(HEADER_LEN..).ok_or(BundleError::NotABundle)?;
    let key = derive(passphrase, salt, cost)?;
    let plain = Zeroizing::new(
        XChaCha20Poly1305::new((&*key).into())
            .decrypt(
                &nonce,
                Payload {
                    msg: body,
                    aad: header,
                },
            )
            .map_err(|_error| BundleError::Unopened)?,
    );
    let bundle: Bundle =
        serde_json::from_slice(plain.as_slice()).map_err(|_error| BundleError::NotABundle)?;
    check(&bundle.files).map_err(|_error| BundleError::NotABundle)?;
    Ok(bundle)
}

mod b64 {
    use base64::Engine as _;

    pub(super) fn serialize<S: serde::Serializer>(
        bytes: &[u8],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let text: String = serde::Deserialize::deserialize(deserializer)?;
        base64::engine::general_purpose::STANDARD
            .decode(text.as_bytes())
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Bundle {
        Bundle {
            created_time: 1_765_843_200_000,
            files: vec![
                BundleFile {
                    name: "cloud.toml".to_owned(),
                    contents: b"table_token_secret = \"throwaway-test-value\"\n".to_vec(),
                },
                BundleFile {
                    name: "nats-ca/ca.key".to_owned(),
                    contents: vec![7; 121],
                },
            ],
        }
    }

    #[test]
    fn a_bundle_opens_with_its_passphrase_typed_back_by_hand() -> Result<(), BundleError> {
        let passphrase = new_passphrase()?;
        let sealed = seal_with(&sample(), &passphrase, DerivationCost::FLOOR)?;
        let typed = passphrase.to_lowercase().replace('-', " ");
        assert_eq!(open(&sealed, &typed)?, sample());
        Ok(())
    }

    #[test]
    fn a_wrong_passphrase_or_a_changed_byte_does_not_open() -> Result<(), BundleError> {
        let sealed = seal_with(&sample(), &new_passphrase()?, DerivationCost::FLOOR)?;
        assert_eq!(
            open(&sealed, &new_passphrase()?),
            Err(BundleError::Unopened)
        );
        let passphrase = new_passphrase()?;
        let mut changed = seal_with(&sample(), &passphrase, DerivationCost::FLOOR)?;
        if let Some(last) = changed.last_mut() {
            *last ^= 1;
        }
        assert_eq!(open(&changed, &passphrase), Err(BundleError::Unopened));
        Ok(())
    }

    #[test]
    fn a_header_lowered_below_the_floor_is_refused_before_any_work() -> Result<(), BundleError> {
        let passphrase = new_passphrase()?;
        let mut sealed = seal_with(&sample(), &passphrase, DerivationCost::FLOOR)?;
        if let Some(memory) = sealed.get_mut(8..12) {
            memory.copy_from_slice(&8_u32.to_le_bytes());
        }
        assert_eq!(open(&sealed, &passphrase), Err(BundleError::NotABundle));
        assert_eq!(
            open(b"not a bundle", &passphrase),
            Err(BundleError::NotABundle)
        );
        Ok(())
    }

    #[test]
    fn unsafe_names_and_duplicates_are_refused() {
        let mut bundle = sample();
        if let Some(file) = bundle.files.get_mut(1) {
            file.name = "../etc/passwd".to_owned();
        }
        assert!(matches!(
            seal_with(&bundle, "x", DerivationCost::FLOOR),
            Err(BundleError::Refused(_))
        ));
        let mut twice = sample();
        if let Some(file) = twice.files.get_mut(1) {
            file.name = "cloud.toml".to_owned();
        }
        assert!(matches!(
            seal_with(&twice, "x", DerivationCost::FLOOR),
            Err(BundleError::Refused(_))
        ));
    }

    #[test]
    fn passphrases_are_eight_groups_of_four_and_differ() -> Result<(), BundleError> {
        let first = new_passphrase()?;
        assert_eq!(first.len(), 39);
        assert_eq!(first.split('-').count(), 8);
        assert!(first.split('-').all(|group| group.len() == 4));
        assert_ne!(*first, *new_passphrase()?);
        Ok(())
    }

    #[test]
    fn debug_never_prints_contents() {
        let rendered = format!("{:?}", sample());
        assert!(!rendered.contains("throwaway-test-value"));
    }
}
