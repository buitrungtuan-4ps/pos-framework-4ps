// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The infrastructure fakes: link, blobs, metrics, signing, secrets, the device registry.

use pos_proto::store_lan::StoreLanGrant;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use pos_ports::blob_store::{BlobKey, BlobStore};
use pos_ports::cloud_sync::{ActivationGrant, CloudSync, SignedArtifact, UpdateReport};
use pos_ports::device_registry::{DeviceRegistry, DeviceSession, PairedDevice, TokenDigest};
use pos_ports::key_keeper::{KeyKeeper, WrappedKey};
use pos_ports::key_vault::{KeyVault, Secret, SecretName};
use pos_ports::message_link::{LinkCapacity, MessageLink, PublishOutcome};
use pos_ports::metrics_sink::{MetricSample, MetricsSink};
use pos_ports::signer::{KeyId, PublicKey, Signature, Signer};
use pos_ports::{PortError, PortName};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{DeviceId, StoreId};
use pos_proto::protocol::{Hello, HelloOutcome, MIN_SUPPORTED_PROTOCOL_VERSION, negotiate};
use pos_proto::text::ReleaseTag;
use pos_proto::time::Timestamp;
use pos_proto::{PROTOCOL_VERSION, Ulid};

use crate::lock;

/// How many events a fake cloud accepts before reporting itself full.
///
/// Bounded so the harness has something to fill and the back-pressure case has something to check.
/// An unbounded fake would pass every case about back-pressure by never exercising it.
pub const LINK_CAPACITY_MESSAGES: u64 = 1_000;

/// How many samples a fake sink holds before dropping.
pub const METRICS_CAPACITY: usize = 1_000;

// -----------------------------------------------------------------------------------------------
// MessageLink
// -----------------------------------------------------------------------------------------------

#[derive(Debug, Default)]
struct LinkState {
    negotiated: Option<u32>,
    severed: bool,
    published: Vec<EventEnvelope<RawPayload>>,
    /// Set by the harness to simulate a full JetStream stream, independently of what was actually
    /// published — a suite should not have to publish a thousand events to check back-pressure.
    forced_messages: Option<u64>,
}

/// An in-memory `MessageLink`.
#[derive(Debug, Clone, Default)]
pub struct FakeLink {
    state: Arc<Mutex<LinkState>>,
}

impl FakeLink {
    /// A link with no handshake completed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the far side unreachable.
    pub fn sever(&self) {
        lock(&self.state).severed = true;
    }

    /// Fills the far side to its stated limit.
    pub fn fill(&self) {
        lock(&self.state).forced_messages = Some(LINK_CAPACITY_MESSAGES);
    }

    /// Everything the far side has accepted.
    #[must_use]
    pub fn published(&self) -> Vec<EventEnvelope<RawPayload>> {
        lock(&self.state).published.clone()
    }
}

impl MessageLink for FakeLink {
    async fn handshake(&self, hello: &Hello) -> Result<HelloOutcome, PortError> {
        if lock(&self.state).severed {
            return Err(PortError::unavailable(
                PortName::MessageLink,
                "the link is severed",
            ));
        }
        // The real negotiation function from pos-proto, not a reimplementation. A fake that decided
        // its own version overlap would pass the handshake case while telling us nothing about the
        // rule ADR-0024 actually specifies.
        let outcome = negotiate(hello, MIN_SUPPORTED_PROTOCOL_VERSION, PROTOCOL_VERSION);
        if let HelloOutcome::Accepted { protocol_version } = outcome {
            lock(&self.state).negotiated = Some(protocol_version);
        }
        Ok(outcome)
    }

    async fn publish(
        &self,
        events: &[EventEnvelope<RawPayload>],
    ) -> Result<PublishOutcome, PortError> {
        let mut state = lock(&self.state);
        if state.negotiated.is_none() {
            return Err(PortError::failed_precondition(
                PortName::MessageLink,
                "no handshake has succeeded on this connection",
            ));
        }
        if state.severed {
            return Err(PortError::unavailable(
                PortName::MessageLink,
                "the link is severed",
            ));
        }
        let held = state
            .forced_messages
            .unwrap_or_else(|| u64::try_from(state.published.len()).unwrap_or(u64::MAX));
        if held >= LINK_CAPACITY_MESSAGES {
            return Err(PortError::resource_exhausted(
                PortName::MessageLink,
                "the stream is at capacity",
            ));
        }

        let room =
            usize::try_from(LINK_CAPACITY_MESSAGES.saturating_sub(held)).unwrap_or(usize::MAX);
        // Capped by the declared batch size as well as by the remaining room. The suite caught this
        // too: without the second cap the fake accepted 257 events from a link that advertises 256,
        // which would make a caller size its outbox reads by a number the link does not honour.
        let batch_limit = usize::try_from(self.max_batch_size().get()).unwrap_or(usize::MAX);
        let accepted = events.len().min(room).min(batch_limit);
        // A prefix, which is what the port promises. Taking an arbitrary subset would satisfy the
        // count and corrupt the caller's cursor.
        state
            .published
            .extend(events.iter().take(accepted).cloned());
        Ok(PublishOutcome {
            accepted: u32::try_from(accepted).unwrap_or(u32::MAX),
        })
    }

    async fn capacity(&self) -> Result<LinkCapacity, PortError> {
        let state = lock(&self.state);
        if state.severed {
            return Err(PortError::unavailable(
                PortName::MessageLink,
                "the link is severed",
            ));
        }
        let messages = state
            .forced_messages
            .unwrap_or_else(|| u64::try_from(state.published.len()).unwrap_or(u64::MAX));
        Ok(LinkCapacity {
            messages,
            message_limit: Some(LINK_CAPACITY_MESSAGES),
            bytes: messages.saturating_mul(512),
            byte_limit: Some(LINK_CAPACITY_MESSAGES.saturating_mul(512)),
        })
    }

    fn max_batch_size(&self) -> core::num::NonZeroU32 {
        core::num::NonZeroU32::new(256).unwrap_or(core::num::NonZeroU32::MIN)
    }
}

// -----------------------------------------------------------------------------------------------
// BlobStore
// -----------------------------------------------------------------------------------------------

/// An in-memory `BlobStore`.
#[derive(Debug, Clone, Default)]
pub struct FakeBlobStore {
    objects: Arc<Mutex<BTreeMap<BlobKey, Vec<u8>>>>,
}

impl FakeBlobStore {
    /// A store with no objects.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl BlobStore for FakeBlobStore {
    async fn put(&self, key: &BlobKey, body: &[u8]) -> Result<(), PortError> {
        lock(&self.objects).insert(key.clone(), body.to_vec());
        Ok(())
    }

    async fn get(&self, key: &BlobKey) -> Result<Option<Vec<u8>>, PortError> {
        Ok(lock(&self.objects).get(key).cloned())
    }

    async fn delete(&self, key: &BlobKey) -> Result<(), PortError> {
        lock(&self.objects).remove(key);
        Ok(())
    }

    async fn list(&self, prefix: &BlobKey) -> Result<Vec<BlobKey>, PortError> {
        // `is_under` rather than `starts_with`, which is the whole point of that method: listing
        // `stores/1` must not return `stores/10`.
        Ok(lock(&self.objects)
            .keys()
            .filter(|key| key.is_under(prefix))
            .cloned()
            .collect())
    }
}

// -----------------------------------------------------------------------------------------------
// MetricsSink
// -----------------------------------------------------------------------------------------------

#[derive(Debug, Default)]
struct SinkState {
    samples: Vec<MetricSample>,
    saturated: bool,
}

/// An in-memory `MetricsSink`.
#[derive(Debug, Clone, Default)]
pub struct FakeMetricsSink {
    state: Arc<Mutex<SinkState>>,
}

impl FakeMetricsSink {
    /// A sink with nothing recorded.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Everything recorded, in arrival order.
    #[must_use]
    pub fn recorded(&self) -> Vec<MetricSample> {
        lock(&self.state).samples.clone()
    }

    /// Fills the sink, so the back-pressure case has something to check.
    pub fn saturate(&self) {
        lock(&self.state).saturated = true;
    }
}

impl MetricsSink for FakeMetricsSink {
    async fn record(&self, samples: &[MetricSample]) -> Result<(), PortError> {
        let mut state = lock(&self.state);
        if state.saturated || state.samples.len().saturating_add(samples.len()) > METRICS_CAPACITY {
            // Dropped, and reported as success. Telemetry sits off the sales path, so the caller has
            // nothing useful to do about it and must not be given a `?` to propagate.
            return Ok(());
        }
        state.samples.extend_from_slice(samples);
        Ok(())
    }
}

// -----------------------------------------------------------------------------------------------
// Signer
// -----------------------------------------------------------------------------------------------

/// How long a fake signature is: eight bytes of key id, eight of tag.
const SIGNATURE_LEN: usize = 16;

/// An in-memory `Signer`.
///
/// # This is not cryptography
///
/// The tag is an FNV-1a hash of the key bytes followed by the artifact. It has the *shape* a
/// signature scheme has — a key id a verifier can read before trusting anything, rejection of a
/// modified artifact, and a different answer for the wrong key — and none of the security. Real
/// verification is minisign over a vetted Ed25519 crate
/// ([ADR-0007](../../../docs/adr/0007-in-house-vs-dependency.md)); it will pass the same suite.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeSigner;

impl FakeSigner {
    /// A signer.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// A key pair's public half, derived from `seed` so a harness can produce two distinct keys.
    #[must_use]
    pub fn key(seed: u8) -> PublicKey {
        PublicKey::new(KeyId::new([seed; 8]), vec![seed; 32])
    }

    /// Signs `artifact` with `key`. Test-only, and the reason it lives on the fake rather than on the
    /// port: `docs/architecture.md` §4 keeps signing offline, so no port may ever sign.
    #[must_use]
    pub fn sign(artifact: &[u8], key: &PublicKey) -> Signature {
        let mut bytes = key.key_id().as_bytes().to_vec();
        bytes.extend_from_slice(&Self::tag(artifact, key).to_be_bytes());
        Signature::new(bytes)
    }

    /// FNV-1a over the key bytes then the artifact.
    fn tag(artifact: &[u8], key: &PublicKey) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in key.as_bytes().iter().chain(artifact.iter()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    }

    /// Splits a signature into its key id and tag.
    fn parse(signature: &Signature) -> Result<(KeyId, u64), PortError> {
        let bytes = signature.as_bytes();
        if bytes.len() != SIGNATURE_LEN {
            return Err(PortError::invalid_argument(
                PortName::Signer,
                "a signature is sixteen bytes",
            ));
        }
        let (id, tag) = bytes.split_at(8);
        let id: [u8; 8] = id.try_into().map_err(|_| {
            PortError::invalid_argument(PortName::Signer, "malformed signature key id")
        })?;
        let tag: [u8; 8] = tag.try_into().map_err(|_| {
            PortError::invalid_argument(PortName::Signer, "malformed signature tag")
        })?;
        Ok((KeyId::new(id), u64::from_be_bytes(tag)))
    }
}

impl Signer for FakeSigner {
    fn verify(
        &self,
        artifact: &[u8],
        signature: &Signature,
        key: &PublicKey,
    ) -> Result<(), PortError> {
        let (claimed, tag) = Self::parse(signature)?;
        if claimed != key.key_id() {
            // Invalid argument, not permission denied: this says "try the other baked-in key", and
            // collapsing the two makes a two-key rollout look like an attack.
            return Err(PortError::invalid_argument(
                PortName::Signer,
                "the signature names a different key",
            ));
        }
        if tag != Self::tag(artifact, key) {
            return Err(PortError::permission_denied(
                PortName::Signer,
                "the signature does not verify",
            ));
        }
        Ok(())
    }

    fn key_id_of(&self, signature: &Signature) -> Result<KeyId, PortError> {
        Self::parse(signature).map(|(key_id, _)| key_id)
    }
}

// -----------------------------------------------------------------------------------------------
// KeyVault
// -----------------------------------------------------------------------------------------------

/// An in-memory `KeyVault`.
#[derive(Debug, Clone, Default)]
pub struct FakeKeyVault {
    secrets: Arc<Mutex<BTreeMap<SecretName, Vec<u8>>>>,
}

impl FakeKeyVault {
    /// A vault holding nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeyVault for FakeKeyVault {
    async fn store(&self, name: SecretName, secret: &Secret) -> Result<(), PortError> {
        lock(&self.secrets).insert(name, secret.expose().to_vec());
        Ok(())
    }

    async fn load(&self, name: SecretName) -> Result<Option<Secret>, PortError> {
        Ok(lock(&self.secrets)
            .get(&name)
            .map(|bytes| Secret::new(bytes.clone())))
    }

    async fn delete(&self, name: SecretName) -> Result<(), PortError> {
        lock(&self.secrets).remove(&name);
        Ok(())
    }
}

// -----------------------------------------------------------------------------------------------
// KeyKeeper
// -----------------------------------------------------------------------------------------------

/// An in-memory `KeyKeeper` (ADR-0217): no cryptography, only what the contract can see. A wrap is
/// a counter, the key masked by a stream drawn from the environment and the counter, and a
/// checksum over all three, so a changed byte or another environment's wrap is refused.
#[derive(Debug)]
pub struct FakeKeyKeeper {
    environment: u8,
    wraps: std::sync::atomic::AtomicU64,
}

impl FakeKeyKeeper {
    /// The one version a fake keeper holds.
    pub const VERSION: u32 = 1;

    /// A keeper for the environment `environment`: two keepers with different values are two
    /// environments.
    #[must_use]
    pub const fn new(environment: u8) -> Self {
        Self {
            environment,
            wraps: std::sync::atomic::AtomicU64::new(0),
        }
    }

    fn mask(&self, nonce: u64, at: usize, byte: u8) -> u8 {
        let at = u8::try_from(at % 251).unwrap_or(0);
        let stream = self.environment.wrapping_add(at).wrapping_mul(31)
            ^ nonce.to_le_bytes().first().copied().unwrap_or(0)
            ^ 0x5A;
        byte ^ stream
    }

    fn checksum(&self, nonce: u64, key: &[u8]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in core::iter::once(self.environment)
            .chain(nonce.to_le_bytes())
            .chain(key.iter().copied())
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        hash
    }
}

impl KeyKeeper for FakeKeyKeeper {
    async fn wrap(&self, key: &Secret) -> Result<WrappedKey, PortError> {
        let nonce = self
            .wraps
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut bytes = nonce.to_le_bytes().to_vec();
        bytes.extend(
            key.expose()
                .iter()
                .enumerate()
                .map(|(at, byte)| self.mask(nonce, at, *byte)),
        );
        bytes.extend(self.checksum(nonce, key.expose()).to_le_bytes());
        Ok(WrappedKey {
            keeper_version: Self::VERSION,
            bytes,
        })
    }

    async fn unwrap(&self, wrapped: &WrappedKey) -> Result<Secret, PortError> {
        if wrapped.keeper_version != Self::VERSION {
            return Err(PortError::not_found(
                PortName::KeyKeeper,
                format!(
                    "this keeper holds no environment key v{}",
                    wrapped.keeper_version
                ),
            ));
        }
        let refused =
            || PortError::permission_denied(PortName::KeyKeeper, "the wrapped key does not open");
        let bytes = &wrapped.bytes;
        let body_end = bytes
            .len()
            .checked_sub(8)
            .filter(|end| *end >= 8)
            .ok_or_else(refused)?;
        let nonce = u64::from_le_bytes(
            bytes
                .get(..8)
                .and_then(|n| n.try_into().ok())
                .ok_or_else(refused)?,
        );
        let tag = u64::from_le_bytes(
            bytes
                .get(body_end..)
                .and_then(|t| t.try_into().ok())
                .ok_or_else(refused)?,
        );
        let key: Vec<u8> = bytes
            .get(8..body_end)
            .ok_or_else(refused)?
            .iter()
            .enumerate()
            .map(|(at, byte)| self.mask(nonce, at, *byte))
            .collect();
        if self.checksum(nonce, &key) == tag {
            Ok(Secret::new(key))
        } else {
            Err(refused())
        }
    }
}

// -----------------------------------------------------------------------------------------------
// DeviceRegistry
// -----------------------------------------------------------------------------------------------

/// An in-memory `DeviceRegistry` (ADR-0091).
///
/// Two maps rather than one, mirroring the two tables a real adapter keeps, so that the contract
/// case which matters most here — revoking a device must clear its sign-in — has something real to
/// get wrong. A single map keyed by device would make that case pass by construction and prove
/// nothing.
#[derive(Debug, Clone, Default)]
pub struct FakeDeviceRegistry {
    paired: Arc<Mutex<BTreeMap<DeviceId, PairedDevice>>>,
    sessions: Arc<Mutex<BTreeMap<DeviceId, DeviceSession>>>,
    /// A third map, and deliberately not a field on `paired`: the applied-revocation record has to
    /// outlive the pairing row it names (ADR-0118 §6), and a flag on the row would be destroyed by
    /// the very deletion it records. A `BTreeSet` because the record is a set with no payload —
    /// there is nothing to remember about an applied revocation except that it happened.
    revocations_applied: Arc<Mutex<BTreeSet<DeviceId>>>,
}

impl FakeDeviceRegistry {
    /// A registry with nothing paired and nobody signed in — a store's first boot.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl DeviceRegistry for FakeDeviceRegistry {
    async fn record_pairing(&self, device: PairedDevice) -> Result<(), PortError> {
        lock(&self.paired).insert(device.device_id, device);
        Ok(())
    }

    async fn device_for_token(&self, digest: TokenDigest) -> Result<Option<DeviceId>, PortError> {
        Ok(lock(&self.paired)
            .values()
            .find(|device| device.token_digest == digest)
            .map(|device| device.device_id))
    }

    async fn paired_devices(&self) -> Result<Vec<PairedDevice>, PortError> {
        Ok(lock(&self.paired).values().copied().collect())
    }

    async fn revoke_device(&self, device_id: DeviceId) -> Result<(), PortError> {
        lock(&self.paired).remove(&device_id);
        // Both tables, always: a session belonging to no paired device is unreachable state.
        lock(&self.sessions).remove(&device_id);
        Ok(())
    }

    async fn revoke_all_devices(&self) -> Result<(), PortError> {
        lock(&self.paired).clear();
        lock(&self.sessions).clear();
        Ok(())
    }

    async fn record_revocation_applied(&self, device_id: DeviceId) -> Result<(), PortError> {
        // A set insert, so recording the same id twice succeeds and changes nothing — the
        // idempotence the contract requires, for free.
        lock(&self.revocations_applied).insert(device_id);
        Ok(())
    }

    async fn revocations_applied(&self) -> Result<Vec<DeviceId>, PortError> {
        Ok(lock(&self.revocations_applied).iter().copied().collect())
    }

    async fn record_sign_in(&self, session: DeviceSession) -> Result<(), PortError> {
        lock(&self.sessions).insert(session.device_id, session);
        Ok(())
    }

    async fn sign_in_for(&self, device_id: DeviceId) -> Result<Option<DeviceSession>, PortError> {
        Ok(lock(&self.sessions).get(&device_id).copied())
    }

    async fn sign_ins(&self) -> Result<Vec<DeviceSession>, PortError> {
        Ok(lock(&self.sessions).values().copied().collect())
    }

    async fn touch_session(&self, device_id: DeviceId, now: Timestamp) -> Result<(), PortError> {
        // Only an existing session moves. Touching must never *create* one, or a touch would be a
        // way to sign a device in.
        if let Some(session) = lock(&self.sessions).get_mut(&device_id) {
            session.last_seen_at = now;
        }
        Ok(())
    }

    async fn clear_sign_in(&self, device_id: DeviceId) -> Result<(), PortError> {
        lock(&self.sessions).remove(&device_id);
        Ok(())
    }
}

// -----------------------------------------------------------------------------------------------
// CloudSync
// -----------------------------------------------------------------------------------------------

/// An in-memory `CloudSync`: one recognised activation code and one published release, served with
/// a detached signature.
///
/// Its state is the signature it serves and whether it keeps store archives
/// ([`Self::without_archives`]). [`Self::new`] keeps them, and serves one that genuinely verifies
/// against [`FakeSigner::key(1)`](FakeSigner::key), because an artifact and its signature now arrive
/// together ([ADR-0092](../../../docs/adr/0092-artifact-trust-chain.md)) and the faithful default is
/// a cloud whose artifact passes. [`Self::serving_signature`] is how a test builds a cloud that
/// serves the wrong one — which is the interesting case, and one a caller can no longer construct by
/// simply omitting the signature.
#[derive(Debug, Clone)]
pub struct FakeCloudSync {
    signature: Signature,
    /// Whether this cloud keeps store archives; `false` is one configured without archive storage
    /// ([ADR-0185](../../../docs/adr/0185-the-cloud-says-when-it-keeps-no-archives.md)).
    keeps_archives: bool,
    /// What this cloud issues a store server for its store-LAN key (ADR-0281); `None` is a cloud
    /// with no store-LAN CA, which issues nothing and answers a renewal as unavailable.
    store_lan: Option<StoreLanGrant>,
}

impl Default for FakeCloudSync {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeCloudSync {
    /// The one activation code this channel accepts; anything else is refused.
    pub const VALID_CODE: &'static str = "AAAA-AAAA-AAAA";
    /// The one release this channel publishes; anything else is not found.
    ///
    /// **Bare, with no leading `v`.** It carried one until R5 wired up the first real caller, and
    /// that would have made the fake hide the very drift
    /// [ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md) Amendment 2 exists to prevent: the
    /// edge asks for a release by the bare version a rollout publishes and a binary reports, so a
    /// fixture spelled `v1.2.3` answers every wiring test with "no such release" — a `404` whose
    /// only meaning is "install nothing", and which is silent by design.
    pub const KNOWN_RELEASE: &'static str = "1.2.3";

    /// A channel with the fixed fixtures, serving a signature that verifies.
    #[must_use]
    pub fn new() -> Self {
        Self {
            signature: Self::artifact_signature(),
            keeps_archives: true,
            store_lan: None,
        }
    }

    /// A channel to a cloud that issues `grant` for any store-LAN key, at activation and on a
    /// renewal (ADR-0281 decision 2).
    #[must_use]
    pub fn issuing_store_lan(grant: StoreLanGrant) -> Self {
        Self {
            store_lan: Some(grant),
            ..Self::new()
        }
    }

    /// A channel to a cloud configured without archive storage: it refuses every archive key as
    /// [`PortError::failed_precondition`]
    /// ([ADR-0185](../../../docs/adr/0185-the-cloud-says-when-it-keeps-no-archives.md)).
    #[must_use]
    pub fn without_archives() -> Self {
        Self {
            keeps_archives: false,
            ..Self::new()
        }
    }

    /// A channel that serves `signature` for [`Self::KNOWN_RELEASE`], whatever it is.
    ///
    /// For the two cases worth testing on the edge side: a signature by an untrusted key, and one
    /// over different bytes than the artifact. Both must be refused before anything reaches the
    /// disk, and neither is reachable by accident — a cloud serving *no* signature is not a state
    /// this type can be in.
    #[must_use]
    pub fn serving_signature(signature: Signature) -> Self {
        Self {
            signature,
            ..Self::new()
        }
    }

    /// The device [`Self::VALID_CODE`] grants.
    #[must_use]
    pub fn granted_device() -> DeviceId {
        DeviceId::new(Ulid::from_u128(0x0DE7))
    }

    /// The credential bytes [`Self::VALID_CODE`] grants.
    #[must_use]
    pub fn credential_bytes() -> Vec<u8> {
        b"fake-device-credential".to_vec()
    }

    /// The artifact bytes [`Self::KNOWN_RELEASE`] returns.
    ///
    /// A **runnable program**, not a placeholder string. The point of an update artifact is that a
    /// store installs it and then runs it, and the real installer's pre-commit smoke test does
    /// exactly that — execs the staged file as `pos-edge --self-test`
    /// ([ADR-0055](../../../docs/adr/0055-edge-ota-updater.md) Amendment 1). Bytes that cannot be
    /// executed make every install-path test come back as a rollback, which is the correct answer to
    /// the wrong question: the fake would be proving that a truncated download is caught rather than
    /// that a good release installs.
    #[must_use]
    pub fn artifact_bytes() -> Vec<u8> {
        b"#!/bin/sh\nexit 0\n".to_vec()
    }

    /// The detached signature [`Self::KNOWN_RELEASE`] returns beside [`Self::artifact_bytes`].
    ///
    /// Not minisign — [`FakeSigner`]'s own scheme — but genuinely *valid under it*, over these exact
    /// bytes and by the key the edge's tests trust. That matters: the faithful default for a cloud
    /// is one whose artifact verifies, so a test asserting the install path does not have to arrange
    /// the signature itself, and a test asserting refusal has to say out loud that its cloud is
    /// serving the wrong one.
    #[must_use]
    pub fn artifact_signature() -> Signature {
        FakeSigner::sign(&Self::artifact_bytes(), &FakeSigner::key(1))
    }

    /// The archive key this fake hands every store
    /// ([ADR-0124](../../../docs/adr/0124-a-store-that-can-be-restored.md)): 64 hexadecimal
    /// characters, the same on every ask.
    pub const ARCHIVE_KEY: &'static str =
        "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// A well-formed update report the channel accepts — a store on [`Self::KNOWN_RELEASE`] whose
    /// self-test passed.
    #[must_use]
    pub fn sample_report() -> UpdateReport {
        UpdateReport {
            store: StoreId::new(Ulid::from_u128(0x570E)),
            installed: ReleaseTag::new(Self::KNOWN_RELEASE),
            self_test_passed: Some(true),
        }
    }
}

impl CloudSync for FakeCloudSync {
    async fn activate(&self, activation_code: &str) -> Result<ActivationGrant, PortError> {
        if activation_code == Self::VALID_CODE {
            Ok(ActivationGrant {
                device_id: Self::granted_device(),
                credential: Secret::new(Self::credential_bytes()),
            })
        } else {
            // No oracle: a spent, revoked, or unknown code are all one refusal.
            Err(PortError::permission_denied(
                PortName::CloudSync,
                "activation refused",
            ))
        }
    }

    async fn activate_with_store_lan(
        &self,
        activation_code: &str,
        _store_lan_public_key: &str,
    ) -> Result<(ActivationGrant, Option<StoreLanGrant>), PortError> {
        Ok((
            self.activate(activation_code).await?,
            self.store_lan.clone(),
        ))
    }

    async fn renew_store_lan_intermediate(
        &self,
        _store: StoreId,
        _store_lan_public_key: &str,
    ) -> Result<StoreLanGrant, PortError> {
        self.store_lan.clone().ok_or_else(|| {
            PortError::unavailable(PortName::CloudSync, "this cloud has no store-LAN CA")
        })
    }

    async fn fetch_update(&self, release: &ReleaseTag) -> Result<SignedArtifact, PortError> {
        if release.as_str() == Self::KNOWN_RELEASE {
            Ok(SignedArtifact {
                bytes: Self::artifact_bytes(),
                signature: self.signature.clone(),
            })
        } else {
            Err(PortError::not_found(
                PortName::CloudSync,
                "no such release is published",
            ))
        }
    }

    async fn report(&self, _report: &UpdateReport) -> Result<(), PortError> {
        // A faithful sink: a well-formed report is accepted. The fake has no read model to inspect;
        // the cloud adapter's contract test exercises the wire, and the store adapter its persistence.
        Ok(())
    }

    async fn archive_key(&self, _store: StoreId) -> Result<String, PortError> {
        if !self.keeps_archives {
            return Err(PortError::failed_precondition(
                PortName::CloudSync,
                "the cloud keeps no store archives: its archive storage is not configured",
            ));
        }
        // The same key on every ask, which is the property that matters: a store sealing under two
        // different keys has archives it cannot open
        // ([ADR-0124](../../../docs/adr/0124-a-store-that-can-be-restored.md)). A fixed value
        // rather than a minted one keeps the fake deterministic, and a caller that wants to see a
        // *changed* key has to arrange it visibly.
        Ok(Self::ARCHIVE_KEY.to_owned())
    }

    async fn upload_archive(
        &self,
        _store: StoreId,
        _taken_at: Timestamp,
        archive: &[u8],
    ) -> Result<(), PortError> {
        // The one check a faithful cloud makes, and the only one it *can* make: the archive's
        // magic. Beyond that the cloud cannot read an archive, so neither does this.
        if archive.starts_with(b"P4PSTORE") {
            Ok(())
        } else {
            Err(PortError::invalid_argument(
                PortName::CloudSync,
                "these bytes are not a store archive",
            ))
        }
    }
}
