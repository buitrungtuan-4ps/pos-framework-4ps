// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Device pairing: a single-use, short-lived 6-digit code (ADR-0030).
//!
//! A tablet joins the store by presenting a code the edge minted; the edge issues it a device token.
//! The code is worth little if shoulder-surfed — it is **single use** and **expires** in
//! [`CODE_TTL`] — and the whole flow works with the cable unplugged
//! ([ADR-0001](../../../docs/adr/0001-offline-first-store-autonomy.md)), because pairing a device
//! during an internet outage is exactly when a store needs it.
//!
//! This is device-level trust (which tablets may reach the edge), distinct from which employee is
//! acting ([`crate::auth`]).
//!
//! # Secrets
//!
//! A pairing code and a device token are secrets. Neither enters the fan-out, and neither reaches
//! the durable log file: the announcement carries the [`ANNOUNCE_TARGET`] target, which
//! [`crate::telemetry::EXCLUDED_TARGETS`] keeps out of it
//! ([ADR-0117](../../../docs/adr/0117-a-headless-store-keeps-a-log.md) decisions 2 and 3). It does
//! still reach stdout and journald, where it is the one thing an operator at a console needs.
//!
//! A box with no console has no console to read, which is what [`PAIRING_FILE_VARIABLE`] answers:
//! the resolved pairing **URL** is written to that file, owner-only, and [`Pairing::redeem`] deletes
//! it the moment a device pairs. Exposure is bounded by [`CODE_TTL`] and by single-use redemption —
//! the same bound a console already had, now reachable without one.
//!
//! # What leaves the box, and what does not
//!
//! Admission stays edge-local, offline and unconditional
//! ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §2): the four
//! refusals here — the attempt budget, the lockout, an unknown code, an expired code — are all
//! derived from state this store owns alone, and **no refusal on this path may derive from a document
//! the store did not author**. What is new is only that the store *reports*: an admission and a
//! revocation each ride the durable outbox as an event, so a till paired during a WAN outage reaches
//! the fleet console when the link returns. See [`crate::admission_events`].
//!
//! Those events name **devices**. Who admitted a device is recorded here too, on the store's own
//! disk, as [`PairedDevice::admitted_by`] — and goes no further. The split is [`Minter`]'s two
//! accessors, and ADR-0118 §5 is why it exists.

use core::fmt::{self, Write as _};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pos_ports::device_registry::{PairedDevice, TokenDigest};
use pos_ports::error::PortError;
use pos_proto::ids::{DeviceId, EmployeeId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use sha2::{Digest as _, Sha256};

use crate::admission_events::AdmissionEvents;
use crate::durable_auth::DurableAuth;

/// How long a freshly minted pairing code stays valid.
pub const CODE_TTL: Duration = Duration::from_secs(5 * 60);

/// The `tracing` target the pairing announcement carries, and nothing else does.
///
/// A target of its own is what lets one sink show the code and another refuse to: stdout and
/// journald keep the line, the durable log file drops it
/// ([ADR-0117](../../../docs/adr/0117-a-headless-store-keeps-a-log.md) decision 3, upholding
/// ADR-0030 rather than amending it). Read by [`crate::telemetry::EXCLUDED_TARGETS`], so the two
/// cannot disagree.
pub const ANNOUNCE_TARGET: &str = "pos_edge::pairing_announce";

/// The environment variable that names the file the pairing URL is written to.
///
/// Set by the generated Windows installer, because a service started by the Service Control Manager
/// has no console to read the announcement off and no route mints a second code. Unset — the Linux
/// units, `just run-edge`, the examples and the tests — and no file is ever created.
pub const PAIRING_FILE_VARIABLE: &str = "POS_EDGE_PAIRING_FILE";

/// The pairing file's path as the environment names it, or `None` when the variable is unset or
/// empty.
///
/// Read once, where the real edge is composed ([`crate::serve_until`]), and handed to
/// [`Pairing::with_pairing_file`]. Deliberately not read inside [`Pairing::redeem`]: a redemption is
/// on the path a store takes to bring a till up, and what it does to the filesystem should be
/// visible in how the [`Pairing`] was built rather than in the process's environment.
#[must_use]
pub fn pairing_file_from_env() -> Option<PathBuf> {
    let raw = std::env::var_os(PAIRING_FILE_VARIABLE)?;
    (!raw.is_empty()).then(|| PathBuf::from(raw))
}

/// Writes `url` to `path`, truncating whatever a previous run left there, owner-only where there is
/// a mode.
///
/// The mode is set explicitly as well as through [`OpenOptions`], because `OpenOptions::mode`
/// applies to a file this call *creates* and this one may already exist from the run before.
///
/// # Errors
///
/// Whatever creating the parent directory, opening the file or writing to it reports.
fn write_pairing_file(path: &Path, url: &str) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(url.as_bytes())?;
    file.write_all(b"\n")
}

/// How many failed redemptions the box answers before it stops answering at all
/// (production-readiness **S4**).
///
/// A pairing code is six digits — a million values — and until this existed nothing counted a wrong
/// one. Anything that can reach the box's HTTP port could walk the space at request speed, and the
/// five-minute expiry is no defence against a caller making thousands of attempts a second. The
/// sibling PIN path has had a lockout since ADR-0030; this is the same rule for the other door.
pub const MAX_FAILED_REDEMPTIONS: u32 = 10;

/// How long the pairing endpoint stays shut once [`MAX_FAILED_REDEMPTIONS`] is reached.
///
/// Ten tries a minute walks a million codes in about sixty-nine days, against a code that lives five
/// minutes — so the budget is not a speed bump, it closes the attack. It costs a legitimate operator
/// nothing they would notice: pairing is a deliberate act performed once per device, at the box, by
/// someone reading the code off the screen.
pub const REDEEM_LOCKOUT: Duration = Duration::from_secs(60);

/// A six-digit pairing code.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Code(String);

impl Code {
    /// Derives a code from three bytes of entropy — pure, so it is tested without the OS RNG.
    ///
    /// A pairing code is not a cryptographic key: the single-use rule and the five-minute expiry are
    /// its defence, so the negligible modulo bias in mapping 24 bits onto a million values does not
    /// matter here.
    #[must_use]
    pub fn from_entropy(bytes: [u8; 3]) -> Self {
        let value = (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]);
        Self(format!("{:06}", value % 1_000_000))
    }

    /// Parses a submitted code, accepting exactly six ASCII digits.
    ///
    /// `None` for anything else, so a malformed code is rejected before it reaches the code table —
    /// a code is looked up by equality, and only a well-formed one can match a minted code.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() == 6 && text.bytes().all(|b| b.is_ascii_digit()) {
            Some(Self(text.to_owned()))
        } else {
            None
        }
    }

    /// The six digits, for display in the pairing URL.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An opaque bearer token a paired device presents on later requests. 128 bits, hex-encoded.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceToken(String);

impl DeviceToken {
    /// Builds a token from sixteen bytes of entropy.
    #[must_use]
    fn from_entropy(bytes: [u8; 16]) -> Self {
        let hex = bytes
            .iter()
            .fold(String::with_capacity(32), |mut acc, byte| {
                let _ = write!(acc, "{byte:02x}");
                acc
            });
        Self(hex)
    }

    /// The token string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The SHA-256 of this token — what the durable registry stores in place of it (ADR-0091).
    ///
    /// A digest and not a password KDF: the token is 128 bits from the OS CSPRNG, so there is no
    /// dictionary to run and no salt to add, and this is computed on the gate every request crosses.
    #[must_use]
    pub fn digest(&self) -> TokenDigest {
        TokenDigest::from_bytes(Sha256::digest(self.0.as_bytes()).into())
    }

    /// Parses a presented token: exactly the 32 lowercase hex characters [`from_entropy`] produces.
    ///
    /// `None` for anything else, so a malformed token is rejected before it reaches the issued table
    /// — a token is looked up by equality, and only a well-formed one can match an issued one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let well_formed = text.len() == 32
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        well_formed.then(|| Self(text.to_owned()))
    }
}

/// The raw-IP pairing URL an operator scans or types — the discovery path that needs no name
/// resolution (ADR-0030). `code` is embedded so a scan pairs in one step.
#[must_use]
pub fn pairing_url(host: IpAddr, port: u16, code: &Code) -> String {
    format!("http://{host}:{port}/pair?code={}", code.as_str())
}

/// The pairing URL for a store whose devices are **not** on its edge's LAN
/// ([ADR-0111](../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)).
///
/// The raw-IP form above does not move and is still what an `EDGE_PLACEMENT_IN_STORE` store mints:
/// ADR-0030's constraints have not changed, Chrome on Android still does not resolve mDNS, and an
/// operator in a shop still needs a URL that depends on no name resolution at all. This is the
/// second form, for the box that has been given a public origin — and a box that has been given one
/// is a box whose devices cannot reach it by LAN address.
///
/// The scheme is not chosen here: `EdgeConfig::validate` has already refused anything but `https`,
/// so a non-`https` origin never reaches this function on a running edge.
///
/// `None` only if `origin` cannot be joined with a path, which an absolute origin always can — the
/// caller falls back to the raw-IP form rather than panicking on a till.
#[must_use]
pub fn hosted_pairing_url(origin: &url::Url, code: &Code) -> Option<String> {
    let mut url = origin.join("/pair").ok()?;
    url.set_query(Some(&format!("code={}", code.as_str())));
    Some(url.to_string())
}

/// One paired device as the in-memory table holds it: which device a token digest authenticates as,
/// and when it paired. The instant is carried so the console can list devices without a second read
/// of the durable registry — and so an in-memory-only box (`Pairing::new`, the examples and tests)
/// can answer the same question the durable one does.
#[derive(Clone, Copy, Debug)]
struct Issued {
    device_id: DeviceId,
    paired_at: Timestamp,
}

/// The edge's live pairing codes and the devices it has admitted.
///
/// # Reads are in memory; writes go through to the registry
///
/// [`Self::device_for`] runs on the front of every request, so it answers from a map without
/// touching a database. Every *change* — a redeem, a revoke — is written through to the
/// [`DurableAuth`] registry when one is composed ([ADR-0091](../../../docs/adr/0091-durable-edge-auth-state.md)),
/// and [`Self::load`] refills the map at boot. So a restart no longer unpairs the store, and the hot
/// path costs what it always did.
///
/// With no registry ([`Pairing::new`]) the behaviour is exactly what it was before S0d: memory only,
/// cleared by a restart. That is what the tests and the on-fakes example use.
///
/// # The map is keyed by digest, so the edge holds no device token anywhere
///
/// It has to be: a restart can only restore what was stored, and what is stored is a SHA-256
/// (ADR-0091). Keying the live map the same way means loaded rows and fresh redeems are
/// indistinguishable, and it removes the token from the process's memory as well as from its disk —
/// [`Self::device_for`] hashes what the client presented and looks *that* up. The token exists for
/// exactly as long as it takes [`Self::redeem`] to hand it back to the device that will hold it.
#[derive(Default)]
pub struct Pairing {
    /// Active codes to what is known about them. Deliberately **not** persisted: a code lives five
    /// minutes and is single-use, so surviving a restart would buy nothing and would keep a
    /// credential-shaped value on disk for no reason. At most one entry — see [`Self::mint`].
    codes: Mutex<HashMap<Code, Minted>>,
    /// The redemption attempt budget (**S4**): consecutive failures, and when the endpoint reopens.
    ///
    /// One counter for the box, not one per code: an attacker guessing has no identity to key on, and
    /// a code they have not guessed yet is not a key either. Deliberately **not** persisted, for the
    /// same reason the PIN lockout is not — a restart forgetting failures is the safe direction, and
    /// a restart is not something an attacker on the LAN can cause.
    attempts: Mutex<RedeemBudget>,
    /// Digests of the tokens issued to paired devices, each bound to the device it authenticates as
    /// and when it paired.
    issued: Mutex<HashMap<TokenDigest, Issued>>,
    /// Where issued tokens are recorded so they survive a restart. `None` keeps the pre-S0d
    /// behaviour.
    registry: Option<Arc<dyn DurableAuth>>,
    /// The file the pairing URL is written to, for a placement with no console to read it off
    /// ([ADR-0117](../../../docs/adr/0117-a-headless-store-keeps-a-log.md) decision 4). `None` — the
    /// Linux units, `just run-edge`, the examples and every test — and no such file is ever created.
    url_file: Option<PathBuf>,
    /// Where admissions and revocations are reported so the cloud can learn about them
    /// ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §4).
    /// `None` keeps the pre-ADR-0118 behaviour: the store admits devices and tells nobody.
    events: Option<Arc<dyn AdmissionEvents>>,
}

/// A live pairing code, and what it will admit a device as.
///
/// The two fields go **different places on purpose**, and holding them together here is what makes
/// that split happen at the one moment both facts are known. See [`Minter`].
#[derive(Debug, Clone, Copy)]
struct Minted {
    /// When the code stops redeeming (ms since epoch).
    expires_at_ms: i64,
    /// Who minted it.
    minter: Minter,
}

/// Who minted a pairing code — and therefore who authorised the admission it performs.
///
/// # Why this is one type with two accessors rather than two arguments
///
/// The two facts about an admission leave the box by **different routes**, and ADR-0118 §5 is the
/// decision that they do:
///
/// * [`Self::device_id`] reaches the cloud, on `device.admission.granted`. A device id is what the fleet
///   console needs to show a store's real tills and what a remote revocation names.
/// * [`Self::employee_id`] reaches the store's own disk, and nothing else. An employee identity in
///   the cloud's event log would be a durable, central, cross-border, attributable record of
///   managerial activity — a lawful basis, a retention period, a DPIA and a transfer basis under
///   Decree 13/2023, and a failure of GDPR's prior question, because the purpose the event serves
///   does not need it.
///
/// An enum rather than a pair of `Option`s because "a device but no employee" and "an employee but
/// no device" are both impossible: the mint route sits behind the paired gate *and* the signed-in
/// gate, and the boot path has neither. Making that structural means no caller can invent half a
/// minter, and no future caller can be forced to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Minter {
    /// Boot announced the code. Nothing authorised it, because on a virgin box nothing could: the
    /// first device has no credential to present and no manager can be signed in before it.
    #[default]
    Boot,
    /// A signed-in manager minted it from a paired device (`POST /api/pair/codes`).
    Manager {
        /// The paired device the request came from.
        device_id: DeviceId,
        /// The employee signed in on it.
        employee_id: EmployeeId,
    },
}

impl Minter {
    /// The authorising device, for `device.admission.granted`. `None` for [`Self::Boot`].
    #[must_use]
    pub const fn device_id(self) -> Option<DeviceId> {
        match self {
            Self::Boot => None,
            Self::Manager { device_id, .. } => Some(device_id),
        }
    }

    /// The authorising employee, for the store's own `paired_devices` row. `None` for [`Self::Boot`].
    ///
    /// **This value must not reach an event payload or the cloud.** It is the local half of the
    /// split ADR-0118 §5 decided, and [`AdmissionEvents`] is shaped so that it cannot.
    #[must_use]
    pub const fn employee_id(self) -> Option<EmployeeId> {
        match self {
            Self::Boot => None,
            Self::Manager { employee_id, .. } => Some(employee_id),
        }
    }
}

#[expect(
    clippy::missing_fields_in_debug,
    reason = "`codes` and `issued` are summarised as counts on purpose: a live pairing code is a \
              secret, and a token digest correlates a device across restarts. Neither belongs in a log."
)]
impl fmt::Debug for Pairing {
    /// Counts, never contents. There is no token here to leak any more, but a digest still
    /// correlates a device across restarts, so `{:?}` reports sizes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing")
            .field("live_codes", &self.code_count())
            .field("issued", &self.issued_count())
            .field("durable", &self.registry.is_some())
            .field("hands_over_the_url_in_a_file", &self.url_file.is_some())
            .field("reports_admissions", &self.events.is_some())
            .finish()
    }
}

/// The box's redemption attempt budget (**S4**).
#[derive(Debug, Default, Clone, Copy)]
struct RedeemBudget {
    /// Consecutive failures since the last success or served lockout.
    failures: u32,
    /// When the endpoint reopens, if it is shut (ms since epoch).
    shut_until_ms: Option<i64>,
}

/// What came of presenting a pairing code.
///
/// Three outcomes rather than an `Option`, because "the box is not answering right now" is not the
/// same answer as "that code is wrong", and a caller that cannot tell them apart cannot tell an
/// operator which one it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Redeemed {
    /// The code was live: here is the device's token.
    Paired(DeviceToken),
    /// The code was unknown or expired. One answer for both, so a probe learns nothing about which.
    Rejected,
    /// Too many wrong codes; the endpoint is shut until this instant (ms since epoch).
    TooManyAttempts {
        /// When redemption reopens.
        until_ms: i64,
    },
}

impl Redeemed {
    /// The issued token, or `None` for either refusal.
    ///
    /// For a caller that only needs to know whether it holds a credential — the shape this returned
    /// before the attempt budget gave "not now" its own answer.
    #[must_use]
    pub fn token(self) -> Option<DeviceToken> {
        match self {
            Self::Paired(token) => Some(token),
            Self::Rejected | Self::TooManyAttempts { .. } => None,
        }
    }
}

impl Pairing {
    /// A fresh pairing state with no active codes, in memory only.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pairing state that records what it issues, so a restart does not unpair the store.
    #[must_use]
    pub fn durable(registry: Arc<dyn DurableAuth>) -> Self {
        Self {
            registry: Some(registry),
            ..Self::default()
        }
    }

    /// Names the file the pairing URL is handed over in, or `None` for the console placements that
    /// need no such file ([ADR-0117](../../../docs/adr/0117-a-headless-store-keeps-a-log.md)
    /// decision 4).
    ///
    /// Pass [`pairing_file_from_env`]. Held rather than re-read, so that what a redemption does to
    /// the filesystem is a property of how this was built.
    #[must_use]
    pub fn with_pairing_file(mut self, path: Option<PathBuf>) -> Self {
        self.url_file = path;
        self
    }

    /// Names where admissions and revocations are reported, so the cloud can learn what this store
    /// admitted ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md)
    /// §4).
    ///
    /// Pass the composed `Arc<Edge<S>>`: it implements [`AdmissionEvents`] by appending to the
    /// durable outbox the store already drains. `None` — the examples and most tests — and the store
    /// admits devices and tells nobody, which is what it did before ADR-0118.
    #[must_use]
    pub fn with_admission_events(mut self, events: Option<Arc<dyn AdmissionEvents>>) -> Self {
        self.events = events;
        self
    }

    /// Writes the resolved pairing `url` to the file this was built with, if it was built with one.
    ///
    /// A no-op otherwise, which is every placement that has a console. Every failure is a warning
    /// and nothing more: a box that cannot write this file must still come up and sell, and the
    /// announcement is still on stdout for anyone who can see it.
    pub fn publish_pairing_url(&self, url: &str) {
        let Some(path) = self.url_file.as_deref() else {
            return;
        };
        match write_pairing_file(path, url) {
            // Deliberately not the URL: this line is durable, and the file it names is not.
            Ok(()) => tracing::info!(
                pairing_file = %path.display(),
                ttl_seconds = CODE_TTL.as_secs(),
                "the pairing URL is in this file until a device redeems it or it expires"
            ),
            Err(error) => tracing::warn!(
                pairing_file = %path.display(),
                %error,
                "the pairing file could not be written; no device can pair on a box with no \
                 console until it can"
            ),
        }
    }

    /// Deletes the pairing file, if there is one to delete.
    ///
    /// Called on a successful redemption, so the credential's window on disk closes with the
    /// redemption rather than with the code's expiry. Already-gone is the ordinary case — an
    /// operator may have deleted it, or this may be the second device on this box — and is silent.
    fn withdraw_pairing_url(&self) {
        let Some(path) = self.url_file.as_deref() else {
            return;
        };
        match fs::remove_file(path) {
            Ok(()) => tracing::info!(
                pairing_file = %path.display(),
                "a device paired, so the pairing file is gone"
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(
                pairing_file = %path.display(),
                %error,
                "a device paired but the pairing file could not be deleted; it holds a code that \
                 is now spent"
            ),
        }
    }

    /// Refills the in-memory table from the registry — the boot step that makes a restart invisible
    /// to a device that had already paired. Returns how many devices were restored.
    ///
    /// # Errors
    ///
    /// [`PortError`] if the registry cannot be read. `serve` treats that as fatal: starting with an
    /// empty table would silently unpair a store that *is* paired, and an operator would then be
    /// re-pairing tills to fix a problem that was never theirs.
    pub async fn load(&self) -> Result<usize, PortError> {
        let Some(registry) = self.registry.as_ref() else {
            return Ok(0);
        };
        let devices = registry.paired_devices().await?;
        let mut issued = self.issued.lock().unwrap_or_else(PoisonError::into_inner);
        issued.clear();
        for device in &devices {
            issued.insert(
                device.token_digest,
                Issued {
                    device_id: device.device_id,
                    paired_at: device.paired_at,
                },
            );
        }
        Ok(devices.len())
    }

    /// Mints a new code valid for [`CODE_TTL`] from `now`, and returns it with the instant it
    /// expires (Unix ms).
    ///
    /// # Exactly one code is live, and this enforces it
    ///
    /// Minting **replaces** the code table rather than adding to it. Until
    /// [ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) that
    /// invariant held only by accident — one caller existed, at boot — and a second caller inserting
    /// beside it would have left two codes live at once, doubling the window a guess has to hit and
    /// leaving an operator unable to say which of two codes was the one they were told to use.
    ///
    /// It also unlinks the pairing file, because whatever that file held names a code this call has
    /// just invalidated. The boot path re-publishes it; a mint on a live route does not
    /// ([`crate::http::pair`]).
    ///
    /// # The minter is recorded now, not at redemption
    ///
    /// [`Minter`] rides on the code, because the moment the code is minted is the only moment both
    /// halves of "who authorised this" are known: the redeeming device presents six digits and
    /// nothing else. [`Self::redeem`] then splits them — the authorising **device** onto
    /// `device.admission.granted` for the cloud, the authorising **employee** onto the store's own
    /// `paired_devices` row and nowhere else (ADR-0118 §5).
    ///
    /// # Errors
    ///
    /// [`getrandom::Error`] if the OS entropy source is unavailable — a code is never faked.
    pub fn mint(&self, now: Timestamp, minter: Minter) -> Result<(Code, i64), getrandom::Error> {
        let mut bytes = [0_u8; 3];
        getrandom::fill(&mut bytes)?;
        let code = Code::from_entropy(bytes);
        let ttl = i64::try_from(CODE_TTL.as_millis()).unwrap_or(i64::MAX);
        let expiry = now.as_milliseconds_since_epoch().saturating_add(ttl);
        {
            let mut codes = self.codes.lock().unwrap_or_else(PoisonError::into_inner);
            // Replace, never add. See the doc comment above: one live code is the invariant the
            // whole pairing surface is reasoned about under, and until ADR-0118 it held only because
            // exactly one caller existed.
            codes.clear();
            codes.insert(
                code.clone(),
                Minted {
                    expires_at_ms: expiry,
                    minter,
                },
            );
        }
        // Whatever the file held names a code this call has just invalidated, so it is now worse
        // than nothing: an operator would read a URL that cannot redeem and conclude pairing is
        // broken. Boot re-publishes it immediately afterwards; a mint on a live route deliberately
        // does not, because the response body is that caller's only delivery channel (ADR-0118).
        self.withdraw_pairing_url();
        Ok((code, expiry))
    }

    /// Redeems a code, issuing a device token if it is live and unexpired.
    ///
    /// Single use: a redeemed or expired code is removed, so it cannot pair a second device.
    /// [`Redeemed::Rejected`] covers unknown and expired alike — an ordinary rejection, not an error,
    /// and one answer for both so a probe learns nothing about which.
    ///
    /// # The attempt budget
    ///
    /// Six digits is a million values, and until **S4** nothing counted a wrong one. After
    /// [`MAX_FAILED_REDEMPTIONS`] consecutive failures the box answers [`Redeemed::TooManyAttempts`]
    /// for [`REDEEM_LOCKOUT`] and stops looking codes up at all — checked before the code table is
    /// touched, so a shut box never consumes the live code an operator is about to use. A successful
    /// pairing clears the count.
    ///
    /// # Durability
    ///
    /// The device is recorded in the registry **before** the token is returned, so a crash between
    /// the two leaves the device recorded but the operator without a token — they pair again, which
    /// is the safe direction. The reverse order would hand out a credential the box would forget.
    ///
    /// # Errors
    ///
    /// [`PairError::Entropy`] if the OS entropy source is unavailable — a token is never faked — or
    /// [`PairError::Registry`] if the device could not be recorded. Both refuse the pairing rather
    /// than issuing a token that might not survive.
    pub async fn redeem(&self, code: &Code, now: Timestamp) -> Result<Redeemed, PairError> {
        let now_ms = now.as_milliseconds_since_epoch();
        // The attempt budget is checked *before* the code table is touched (**S4**), so a shut box
        // does not consume a live code an operator is about to use legitimately.
        if let Some(until_ms) = self.shut_until(now_ms) {
            return Ok(Redeemed::TooManyAttempts { until_ms });
        }
        // The code is removed whether or not it was still live: an expired one is spent either way,
        // and leaving it would let a second attempt find it again. What comes back with it is who
        // minted it, which is the only record of that fact anywhere.
        let live = {
            let mut codes = self.codes.lock().unwrap_or_else(PoisonError::into_inner);
            codes
                .remove(code)
                .filter(|minted| now_ms < minted.expires_at_ms)
        };
        let Some(minted) = live else {
            return Ok(self.record_failure(now_ms));
        };
        // Sixteen bytes seed the bearer token; ten more seed the device id it binds to. Two fixed
        // arrays rather than one sliced buffer, so no indexing or unwrap can panic here.
        let mut token_bytes = [0_u8; 16];
        getrandom::fill(&mut token_bytes).map_err(PairError::Entropy)?;
        let token = DeviceToken::from_entropy(token_bytes);
        let mut device_bytes = [0_u8; 10];
        getrandom::fill(&mut device_bytes).map_err(PairError::Entropy)?;
        let device_id = mint_device_id(now, &device_bytes);
        let digest = token.digest();

        if let Some(registry) = self.registry.as_ref() {
            registry
                .record_pairing(PairedDevice {
                    device_id,
                    token_digest: digest,
                    paired_at: now,
                    // The local half of ADR-0118 §5. This is the store's own answer to "who let
                    // this tablet in", and the only one that exists.
                    admitted_by: minted.minter.employee_id(),
                })
                .await
                .map_err(PairError::Registry)?;
        }
        self.issued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                digest,
                Issued {
                    device_id,
                    paired_at: now,
                },
            );
        // A successful pairing clears the budget: the operator is at the box, and the next device
        // they pair must not inherit a stranger's failed guesses.
        *self.attempts.lock().unwrap_or_else(PoisonError::into_inner) = RedeemBudget::default();
        // The code this consumed is spent, so the file a headless operator read it out of should not
        // outlive it (ADR-0117 decision 4). One `unlink` on a path that is usually already absent,
        // on a route a store takes once per till.
        self.withdraw_pairing_url();
        // Last, and after the durable record: the event says the store *has* admitted a device, so
        // it must not be written before that is true. The device id it names is the cloud's half of
        // ADR-0118 §5; the employee who minted the code is not on it.
        self.report_admission(device_id, minted.minter.device_id())
            .await;
        Ok(Redeemed::Paired(token))
    }

    /// When the endpoint reopens, or `None` if it is open now. Clears an elapsed lockout.
    fn shut_until(&self, now_ms: i64) -> Option<i64> {
        let mut budget = self.attempts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(until) = budget.shut_until_ms {
            if now_ms < until {
                return Some(until);
            }
            *budget = RedeemBudget::default();
        }
        None
    }

    /// Records a wrong code and says what to answer.
    fn record_failure(&self, now_ms: i64) -> Redeemed {
        let mut budget = self.attempts.lock().unwrap_or_else(PoisonError::into_inner);
        budget.failures = budget.failures.saturating_add(1);
        if budget.failures < MAX_FAILED_REDEMPTIONS {
            return Redeemed::Rejected;
        }
        let lockout_ms = i64::try_from(REDEEM_LOCKOUT.as_millis()).unwrap_or(i64::MAX);
        let until_ms = now_ms.saturating_add(lockout_ms);
        budget.shut_until_ms = Some(until_ms);
        // The count, never the codes tried: a guessed code is still a credential-shaped value.
        tracing::warn!(
            failures = budget.failures,
            "too many wrong pairing codes; the pairing endpoint is shut for a minute"
        );
        Redeemed::TooManyAttempts { until_ms }
    }

    /// The device a presented token authenticates as, or `None` if it was never issued or has been
    /// revoked. This is the check every gated route makes before acting (ADR-0084).
    ///
    /// Hashes the presented token and looks the digest up, which is the same single map read it
    /// always was plus one SHA-256 of 32 bytes.
    #[must_use]
    pub fn device_for(&self, token: &DeviceToken) -> Option<DeviceId> {
        self.issued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&token.digest())
            .map(|issued| issued.device_id)
    }

    /// When `device_id` paired, or `None` if it is not paired: never was, or has been retired.
    ///
    /// One device's own row, for `GET /api/pair/this_device`. A device asking about itself is told
    /// about itself, and the list of every other device stays out of the answer.
    #[must_use]
    pub fn paired_at(&self, device_id: DeviceId) -> Option<Timestamp> {
        self.issued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .find(|issued| issued.device_id == device_id)
            .map(|issued| issued.paired_at)
    }

    /// Every paired device and when it paired, newest first — what the operator picks from to retire
    /// a lost till (production-readiness **O1**).
    ///
    /// The instant is the only handle the edge has on *which tablet this is*: it does not know the
    /// device's name (that lives in the cloud's approved-device registry, and a store that has never
    /// synced has none), so the console shows when each one paired and lets the operator recognise
    /// the odd one out. The token digest is deliberately not returned — it correlates a device across
    /// restarts and buys the caller nothing the id does not.
    #[must_use]
    pub fn paired_devices(&self) -> Vec<(DeviceId, Timestamp)> {
        let mut devices: Vec<(DeviceId, Timestamp)> = self
            .issued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|issued| (issued.device_id, issued.paired_at))
            .collect();
        // Newest first, and the id breaks a tie so the order is stable across reads — a list that
        // reshuffles between the render and the tap is a list an operator can revoke the wrong row
        // from.
        devices.sort_by(|left, right| {
            right
                .1
                .as_milliseconds_since_epoch()
                .cmp(&left.1.as_milliseconds_since_epoch())
                .then_with(|| left.0.as_ulid().cmp(&right.0.as_ulid()))
        });
        devices
    }

    /// Retires one device: its token stops resolving here and in the registry. Idempotent.
    ///
    /// Removed from the registry **first**. If that fails the in-memory entry is left alone and the
    /// error is reported, because a device that looks revoked on this box but is restored by the
    /// next restart is the worst of the three outcomes — the operator believes a lost tablet is
    /// locked out when it is not.
    ///
    /// # Errors
    ///
    /// [`PortError`] if the registry could not be written.
    pub async fn revoke(&self, device_id: DeviceId) -> Result<(), PortError> {
        if let Some(registry) = self.registry.as_ref() {
            registry.revoke_device(device_id).await?;
        }
        self.issued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, held| held.device_id != device_id);
        self.report_revocation(device_id).await;
        Ok(())
    }

    /// Retires every device — the break-glass that reproduces, on purpose, what a restart used to do
    /// by accident. Idempotent.
    ///
    /// # Errors
    ///
    /// [`PortError`] if the registry could not be written. As with [`Self::revoke`], memory is
    /// cleared only after the durable table is.
    pub async fn revoke_all(&self) -> Result<(), PortError> {
        // Read the ids before anything is cleared: after the break-glass there is nothing left to
        // name, and one `device.admission.revoked` per device is what keeps the cloud's reader to a single
        // shape rather than making it read an absent field as *all of them*
        // ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §4).
        let retired: Vec<DeviceId> = self
            .paired_devices()
            .into_iter()
            .map(|(device_id, _paired_at)| device_id)
            .collect();
        if let Some(registry) = self.registry.as_ref() {
            registry.revoke_all_devices().await?;
        }
        self.issued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        for device_id in retired {
            self.report_revocation(device_id).await;
        }
        Ok(())
    }

    /// Tells the cloud a device was admitted, and carries on if it cannot.
    ///
    /// The failure is a warning, never an error the caller sees. The device **is** admitted: the
    /// durable row is written and the token is about to be handed over. Refusing the pairing at this
    /// point would leave a device holding a credential the store has forgotten, which is the exact
    /// failure ADR-0091 exists to remove — and it would do so to protect an observability feature.
    /// The event is at-least-once on a durable outbox, so the ways this can fail are a full disk or
    /// an unencodable payload, both of which the operator learns about from every other write too.
    async fn report_admission(&self, admitted: DeviceId, admitted_by: Option<DeviceId>) {
        let Some(events) = self.events.as_ref() else {
            return;
        };
        if let Err(error) = events.device_admitted(admitted, admitted_by).await {
            tracing::warn!(
                %error,
                %admitted,
                "the store admitted a device but could not record the event the cloud learns from; \
                 the device is admitted and the fleet console will not know about it"
            );
        }
    }

    /// Tells the cloud a device was retired, and carries on if it cannot.
    ///
    /// Swallowed for the mirror-image reason: the device is already revoked here and in the durable
    /// table, and un-revoking it because the cloud could not be told would hand a lost tablet back
    /// its access to protect a console column.
    async fn report_revocation(&self, revoked: DeviceId) {
        let Some(events) = self.events.as_ref() else {
            return;
        };
        if let Err(error) = events.device_revoked(revoked).await {
            tracing::warn!(
                %error,
                %revoked,
                "the store retired a device but could not record the event the cloud learns from; \
                 the device is revoked here and the fleet console will still list it"
            );
        }
    }

    /// Whether this state writes through to a registry — what the pairing screen reports so an
    /// operator knows whether a restart will cost them the fleet.
    #[must_use]
    pub fn is_durable(&self) -> bool {
        self.registry.is_some()
    }

    /// How many devices have been paired — for the pairing screen and tests.
    #[must_use]
    pub fn issued_count(&self) -> usize {
        self.issued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// How many pairing codes are live.
    ///
    /// Zero or one on a running store: [`Self::mint`] replaces rather than adds
    /// ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md)), and a
    /// redemption consumes. Reported by [`fmt::Debug`], and asserted on by the tests that pin the
    /// one-live-code invariant from outside the module — the count is the invariant, so a test that
    /// can only read the response body cannot see a second code that should not exist.
    #[must_use]
    pub fn code_count(&self) -> usize {
        self.codes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// Why a pairing could not be completed.
///
/// Two causes rather than one, because they need different operator responses: no entropy is a
/// broken machine, and a registry failure is a full or unwritable disk. Both refuse the pairing —
/// issuing a token the box might forget would hand a device a credential that stops working at the
/// next restart, which is the failure S0d exists to remove.
#[derive(Debug, thiserror::Error)]
pub enum PairError {
    /// The OS entropy source was unavailable.
    #[error("the operating system's entropy source is unavailable")]
    Entropy(#[source] getrandom::Error),
    /// The device could not be recorded durably.
    #[error("the device registry could not record the pairing")]
    Registry(#[source] PortError),
}

/// Mints a device id for a freshly paired device: a ULID timestamped `now`, with 80 random bits
/// drawn from the same OS entropy the token took. Unique per pairing; the cloud's approved-device
/// registry (propose→approve) is a separate identity this local id does not claim to be.
fn mint_device_id(now: Timestamp, randomness: &[u8]) -> DeviceId {
    let ms = u64::try_from(now.as_milliseconds_since_epoch()).unwrap_or(0);
    let random = randomness
        .iter()
        .take(10)
        .fold(0_u128, |acc, &byte| (acc << 8) | u128::from(byte));
    DeviceId::new(Ulid::from_parts(ms, random))
}

#[cfg(test)]
mod tests;
