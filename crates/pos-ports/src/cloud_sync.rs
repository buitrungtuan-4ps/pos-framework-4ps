// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store's request/response channel to the cloud
//! ([ADR-0053](../../../docs/adr/0053-cloud-sync-port.md)).
//!
//! [`crate::MessageLink`] is outbound-only — the store pushes events and never waits on the cloud
//! (that is what lets it sell offline). But two flows genuinely need an answer back: exchanging a
//! single-use activation code for the machine's long-lived credential on first boot
//! ([ADR-0050](../../../docs/adr/0050-activation-code-exchange.md)), and fetching an update artifact
//! for an over-the-air rollout ([ADR-0048](../../../docs/adr/0048-ota-rollout-model.md)). `CloudSync`
//! is that channel — a small request/response port the edge calls and the cloud answers — kept
//! distinct from the event pipeline so the offline-first guarantee stays a property of `MessageLink`.
//!
//! # Compile-time selected, so no object-safe mirror
//!
//! One adapter per binary, chosen at startup like [`crate::MessageLink`] and [`crate::KeyVault`], so
//! this port has no `Dyn` mirror (`docs/adr/0013-async-strategy.md`).
//!
//! # `pos-core` names none of this
//!
//! The activation code arrives as a plain `&str` — the edge parses and normalises it with
//! `pos_core::activation::ActivationCode` before calling — and the credential comes back as a
//! [`crate::Secret`], ready to store in the [`crate::KeyVault`] under `SecretName::DeviceCredential`
//! and never a file.

use core::future::Future;

use pos_proto::ids::{DeviceId, StoreId};
use pos_proto::store_lan::StoreLanGrant;
use pos_proto::text::ReleaseTag;
use pos_proto::time::Timestamp;

use crate::error::PortError;
use crate::key_vault::Secret;
use crate::signer::Signature;

/// What the cloud returns when it redeems an activation code: the identity the machine now
/// authenticates as, and the credential to store.
#[derive(Debug)]
pub struct ActivationGrant {
    /// The device id the credential authenticates as.
    pub device_id: DeviceId,
    /// The long-lived device credential — redacted in [`core::fmt::Debug`]; store it in the
    /// [`crate::KeyVault`], never on disk.
    pub credential: Secret,
}

/// An update artifact and the detached signature that judges it, fetched together.
///
/// They arrive as one value on purpose. The alternative — bytes from one call, signature from
/// another — lets a caller hold tens of megabytes of executable code while holding nothing to
/// verify it with, and the type system has no objection: every such call site then depends on
/// somebody remembering the rule. Pairing them means the only way to obtain the bytes is to also be
/// handed the thing that judges them, so a caller who wants to skip verification has to visibly
/// discard it ([ADR-0092](../../../docs/adr/0092-artifact-trust-chain.md)).
///
/// This is the one boundary in the system where forgetting a step means installing someone else's
/// code, which is why it is worth a type rather than a comment.
///
/// Holding both is *not* verification. [`crate::Signer::verify`] against a key baked into this
/// binary is what makes the bytes trustworthy; a transport is never a trust boundary, and a
/// compromised cloud can supply a matched artifact-and-signature pair it forged for its own key.
/// That is exactly what the baked-in trusted keys refuse.
#[derive(Debug)]
pub struct SignedArtifact {
    /// The artifact bytes, exactly as the cloud served them — unverified until
    /// [`crate::Signer::verify`] says otherwise.
    pub bytes: Vec<u8>,
    /// The detached signature over [`Self::bytes`].
    pub signature: Signature,
}

/// What the edge tells the cloud after applying (or rolling back) an update: which store is
/// reporting, the version it is now running, and whether the post-install self-test passed.
///
/// This is how the cloud learns rollout-ring progress ([ADR-0078](../../../docs/adr/0078-sync-and-ota-closure.md)).
/// A report is pure telemetry — it never changes what the edge runs — and carries only ids the port
/// already names plus the two facts the cloud needs, never a customer identifier.
///
/// # No tenant, deliberately
///
/// A report names its **store** and stops there
/// ([ADR-0078](../../../docs/adr/0078-sync-and-ota-closure.md) Amendment 2). It used to carry a
/// `tenant` too, from the days of `POST /internal/ota/report` — a route that read the tenant out of
/// the request body, which is exactly what made a report un-attributable.
/// [ADR-0097](../../../docs/adr/0097-internal-route-authentication.md) replaced it with
/// `POST /sync/stores/{store_id}/report`, where the cloud takes the tenant from the **scoped API
/// key** and the store from the path, and the adapter stopped transmitting the field.
///
/// A self-reported tenant is a claim a store is not entitled to make, so the field is gone rather
/// than merely unused: a struct member every caller must fill in with a value it knows is
/// meaningless is an invitation for somebody to start believing it.
#[derive(Debug, Clone)]
pub struct UpdateReport {
    /// The store now running `installed`.
    pub store: StoreId,
    /// The release the store is running after the update cycle — the target on a successful install,
    /// the prior version on a rollback.
    pub installed: ReleaseTag,
    /// Whether the post-install self-test passed, or `None` when there has not been one.
    ///
    /// Three states, not two ([ADR-0078](../../../docs/adr/0078-sync-and-ota-closure.md)
    /// Amendment 1). `Some(false)` is a rollback the cloud should surface, not an error. `None` is a
    /// store that has never installed an update — most of a fleet, most of the time — and it matters
    /// that this is expressible: a report exists chiefly to say *which binary a store is running*,
    /// which is worth knowing from a store's first boot, and a two-state field would force the edge
    /// to invent a verdict. `Some(true)` would show a pass earned by nothing; `Some(false)` would
    /// show red on every healthy store in a fresh fleet, which teaches an operator to ignore the one
    /// column meant to warn them.
    pub self_test_passed: Option<bool>,
}

/// The store's request/response channel to the cloud
/// ([ADR-0053](../../../docs/adr/0053-cloud-sync-port.md)).
pub trait CloudSync: Send + Sync {
    /// Exchanges a single-use activation code for this machine's long-lived credential.
    ///
    /// # Errors
    ///
    /// [`PortError::permission_denied`] if the cloud refused the code — spent, revoked, or unknown;
    /// the cloud gives no oracle, so the three are indistinguishable here. [`PortError::invalid_argument`]
    /// if the code is malformed, and [`PortError::unavailable`] if the cloud could not be reached.
    fn activate(
        &self,
        activation_code: &str,
    ) -> impl Future<Output = Result<ActivationGrant, PortError>> + Send;

    /// [`Self::activate`], also sending the store server's store-LAN public key (the uncompressed
    /// P-256 point, base64) so the cloud can return its intermediate with the credential
    /// ([ADR-0281](../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
    /// decision 2). The grant is `None` when the cloud issued none, which never fails the
    /// activation: the store serves HTTP and asks again with
    /// [`Self::renew_store_lan_intermediate`].
    ///
    /// The default sends no key, for a channel that knows nothing of the store LAN.
    ///
    /// # Errors
    ///
    /// As [`Self::activate`].
    fn activate_with_store_lan(
        &self,
        activation_code: &str,
        store_lan_public_key: &str,
    ) -> impl Future<Output = Result<(ActivationGrant, Option<StoreLanGrant>), PortError>> + Send
    {
        let _ = store_lan_public_key;
        async move { Ok((self.activate(activation_code).await?, None)) }
    }

    /// Asks the cloud for a new store-LAN intermediate for `store_lan_public_key`, which the store
    /// server does when it has none or 60 days remain (ADR-0281 decision 2).
    ///
    /// The default answers [`PortError::unavailable`], for a channel that knows nothing of the
    /// store LAN.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the cloud could not be reached or has no store-LAN CA,
    /// [`PortError::permission_denied`] if this store's credential does not authorise it, and
    /// [`PortError::invalid_argument`] if the cloud refused the key.
    fn renew_store_lan_intermediate(
        &self,
        store: StoreId,
        store_lan_public_key: &str,
    ) -> impl Future<Output = Result<StoreLanGrant, PortError>> + Send {
        let _ = (store, store_lan_public_key);
        async {
            Err(PortError::unavailable(
                crate::PortName::CloudSync,
                "this channel cannot renew a store-LAN intermediate",
            ))
        }
    }

    /// Fetches the update artifact for `release` **with** its detached signature, to verify and
    /// stage.
    ///
    /// The caller verifies the signature with [`crate::Signer`] before trusting the bytes, because a
    /// transport is not a trust boundary — a compromised or spoofed cloud must not be able to install
    /// code. Returning the two together is what stops a caller obtaining the bytes alone; see
    /// [`SignedArtifact`].
    ///
    /// # Errors
    ///
    /// [`PortError::not_found`] if the cloud publishes no such release, and [`PortError::unavailable`]
    /// if the cloud could not be reached **or answered without a signature** — bytes with nothing to
    /// judge them are unusable, and the retryable status is right because a proxy stripping a header
    /// or a cloud mid-deploy is the likely cause. It must never be read as permission to install
    /// unverified code.
    fn fetch_update(
        &self,
        release: &ReleaseTag,
    ) -> impl Future<Output = Result<SignedArtifact, PortError>> + Send;

    /// Reports the outcome of an update the edge applied — the version now running and whether the
    /// self-test passed — so the cloud can track rollout-ring progress
    /// ([ADR-0078](../../../docs/adr/0078-sync-and-ota-closure.md)). Fire-and-forget from the edge's
    /// point of view: a report that does not reach the cloud is retried or dropped, never a reason to
    /// undo an install that already happened.
    ///
    /// # Errors
    ///
    /// [`PortError::invalid_argument`] if the cloud rejected the report as malformed, and
    /// [`PortError::unavailable`] if the cloud could not be reached.
    fn report(&self, report: &UpdateReport) -> impl Future<Output = Result<(), PortError>> + Send;

    /// The 64-character key this store seals its database archives with
    /// ([ADR-0124](../../../docs/adr/0124-a-store-that-can-be-restored.md)), minted by the cloud on
    /// the first ask and the same on every ask after.
    ///
    /// Fetched rather than generated locally, and fetched **before** every archive rather than once
    /// at provisioning, because the recovery story depends on somebody other than this box having
    /// the key: a store that minted its own would seal archives only the dead disk could open. The
    /// cloud keeps it wrapped under a secret that does not travel with its own backups (ADR-0124
    /// Amendment 1).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the cloud could not be reached or would not answer now.
    /// [`PortError::failed_precondition`] if the cloud answered and is configured without archive
    /// storage ([ADR-0185](../../../docs/adr/0185-the-cloud-says-when-it-keeps-no-archives.md)):
    /// there is no key because there is nowhere to put an archive. Either way the caller's right
    /// response is to skip this round rather than to seal with something it invented; only the
    /// first is a fault. [`PortError::permission_denied`] if this store's key does not authorise
    /// the ask.
    fn archive_key(&self, store: StoreId)
    -> impl Future<Output = Result<String, PortError>> + Send;

    /// Ships one sealed archive, taken at `taken_at`
    /// ([ADR-0124](../../../docs/adr/0124-a-store-that-can-be-restored.md)).
    ///
    /// `archive` is already sealed: the cloud is a sink for bytes it cannot read, and nothing on
    /// the far side of this call can open them. `taken_at` is when the **store** took the snapshot
    /// and not when the call is made — a shop that was offline for a day ships yesterday's archive
    /// today, and the recovery point is the former.
    ///
    /// Idempotent on `(store, taken_at)`: a retry after a timeout replaces the same archive rather
    /// than making a second one, so the edge may retry freely.
    ///
    /// # Errors
    ///
    /// [`PortError::invalid_argument`] if the cloud refused the bytes as not an archive, and
    /// [`PortError::unavailable`] if the cloud could not be reached or is configured without
    /// archive storage.
    fn upload_archive(
        &self,
        store: StoreId,
        taken_at: Timestamp,
        archive: &[u8],
    ) -> impl Future<Output = Result<(), PortError>> + Send;
}
