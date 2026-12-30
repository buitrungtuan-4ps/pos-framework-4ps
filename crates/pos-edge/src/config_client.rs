// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The edge config-pull loop and live session rebuild
//! ([ADR-0004](../../../docs/adr/0004-cloud-owned-configuration.md),
//! [ADR-0033](../../../docs/adr/0033-config-tree.md), [ADR-0039](../../../docs/adr/0039-config-delivery.md)).
//!
//! Configuration is cloud-owned (ADR-0004): the store never edits its menu, tax table, or capability
//! flags — it *receives* them. This is the receiver. A background loop pulls the store's effective
//! config document from the cloud, rebuilds an [`EdgeSession`] from it, and swaps that session into
//! the running [`Edge`] with [`Edge::apply_session`] — so a menu published from the dashboard reaches
//! the counter without a restart, and a command already in flight keeps the session it started with.
//!
//! The document→session step ([`session_from_config`]) is pure and forgiving: it reads the compiled
//! `menu` node the catalog publish writes (ADR-0066), and an absent or unparseable node leaves that
//! part of the session unchanged rather than blanking the menu — a bad publish must never take a
//! trading store's price book away. The HTTP is a seam ([`ConfigTransport`]), so the loop is tested
//! with no socket.
//!
//! Each applied document is also written to the edge's local
//! [`ConfigStore`](pos_ports::ConfigStore), and [`restore_session_from_store`] reads it back at boot
//! before anything binds. That is what makes a store that reboots with its WAN down still able to
//! sell on its real menu: without it every restart came up on [`EdgeSession::bootstrap`] — an empty
//! catalog, an empty roster, an empty floor — and stayed there until the cloud answered, which for
//! an OTA install (which restarts the edge deliberately) or a broadband outage is exactly when it
//! cannot.
//!
//! Scope: the delta form of a config update is still the cloud's to send as a snapshot — this loop
//! pulls whole documents (ADR-0039) and stores them as [`ConfigUpdate::Snapshot`].

use crate::config_changes::AppliedDocument;
use core::future::Future;
use core::time::Duration;
use pos_edge_app::store::EdgeStore;
use std::sync::{Arc, Mutex};

use pos_core::business_date::{CutoffHour, StoreTimeZone};
use pos_core::capability::{Capability, CapabilityContext};
use pos_core::channels::{accepted_tender, enabled_channels};
use pos_core::inventory::from_published as inventory_from_published;
use pos_core::lease::LeaseConfig;
use pos_core::ota::{DeviceOtaConfig, FleetUpdateConfig};
use pos_core::permission::{Permission, PermissionSet};
use pos_ports::config_store::{ConfigDocument, ConfigSnapshot, ConfigStore, ConfigUpdate};
use pos_ports::error::PortError;
use pos_ports::tx::TxContext;
use pos_proto::SalesChannel;
use pos_proto::backup::PublishedBackup;
use pos_proto::channels::{PublishedChannels, PublishedTender};
use pos_proto::counter::PublishedCounter;
use pos_proto::devices::PublishedDevices;
use pos_proto::display::LayoutBook;
use pos_proto::fees::PublishedFees;
use pos_proto::floor::{FloorPlan, StationPlan};
use pos_proto::ids::ConfigVersionId;
use pos_proto::integrations::PublishedIntegrations;
use pos_proto::inventory::PublishedInventory;
use pos_proto::locale::{LocaleSettings, PublishedLocale, PublishedNumberFormat, TaxRateTable};
use pos_proto::menu::{ChannelCatalog, MenuBook};
use pos_proto::money::CurrencyCode;
use pos_proto::money::Money;
use pos_proto::people::{PublishedPermissions, PublishedStaffMember};
use pos_proto::printing::PublishedPrinting;
use pos_proto::qr::PublishedQr;
use pos_proto::reason_codes::PublishedReasonCodes;
use pos_proto::retention::PublishedRetention;
use pos_proto::session::PublishedSession;
use pos_proto::shift::PublishedShift;
use pos_proto::store_profile::StoreProfile;
use pos_proto::tender_keys::PublishedTenderKeys;

use crate::app::{Edge, EdgeSession, RoleIds, StaffAuth, StaffRoster};
use crate::device_revocations::DeviceRevocations;
use crate::lease_state::LeaseWatch;
use crate::origins::Origins;

mod apply;
pub mod erasures;
mod package;
mod wake;

pub use package::{PackageRefusal, PackageStanding, RefusedPackage, checked_package};
pub use wake::{WAKE_PULL_SPACING, WAKE_PULL_SPREAD, WAKE_RETRY};

/// How long the loop waits after a transport error before retrying — the store trades locally with
/// its last-known-good session while the cloud link is down, so this is a background reconnect.
const RETRY_BACKOFF: Duration = Duration::from_secs(5);

/// Maps published permission-id strings to a [`PermissionSet`], dropping any id the running
/// `pos-core` catalogue (§9) does not know — an older edge simply ignores a permission it predates
/// rather than failing to apply the whole node.
fn permission_set_from_ids(ids: &[String]) -> PermissionSet {
    ids.iter()
        .filter_map(|id| Permission::ALL.iter().copied().find(|p| p.meta().id == id))
        .collect()
}

/// The staff roster a published `staff` list makes, the one the edge authorises sign-ins against
/// (ADR-0070), with each discount ceiling in the store's `currency`.
fn roster_from(staff: Vec<PublishedStaffMember>, currency: CurrencyCode) -> StaffRoster {
    let mut roster = StaffRoster::new();
    for member in staff {
        let permissions = permission_set_from_ids(&member.permissions);
        // Held directly wins: a permission listed both ways is one the person acts on alone, so the
        // with-approval set never overlaps it.
        let listed_with_approval = permission_set_from_ids(&member.permissions_with_approval);
        let with_approval: PermissionSet = Permission::ALL
            .iter()
            .copied()
            .filter(|permission| {
                listed_with_approval.contains(*permission) && !permissions.contains(*permission)
            })
            .collect();
        roster.insert_with_roles(
            member.code,
            StaffAuth {
                // The employee a sign-in under this code acts as (S0b/ADR-0084). A missing or
                // malformed id leaves it `None`, and the roster then refuses to sign that code in
                // rather than acting as a fabricated identity.
                employee_id: member
                    .id
                    .as_deref()
                    .and_then(|id| id.parse::<pos_proto::ids::EmployeeId>().ok()),
                permissions,
                permissions_with_approval: with_approval,
                // Given the store's own currency here rather than carried as one: a role is a
                // tenant's and has no currency, a store has exactly one (its `locale` node), and the
                // only thing this figure is ever compared against is a bill in that currency. A
                // negative figure is refused at the cloud's route and by the column, so it cannot
                // arrive; if one somehow did, dropping it is the safe reading — the ceiling goes back
                // to being absent, which needs a manager.
                discount_ceiling: member
                    .discount_ceiling_minor
                    .filter(|minor| *minor >= 0)
                    .map(|minor| Money::new(currency, minor)),
                pin_phc: member.pin_phc,
            },
            RoleIds::from_published(&member.role_ids),
        );
    }
    roster
}

/// `book` with every channel's names resolved to `language` (ADR-0074), as
/// [`MenuCatalog::localized`](pos_proto::menu::MenuCatalog::localized) resolves one catalogue's.
fn localized_book(book: &MenuBook, language: &str) -> MenuBook {
    MenuBook::from_channels(
        book.channels()
            .iter()
            .map(|row| ChannelCatalog {
                sales_channel: row.sales_channel.clone(),
                catalog: row.catalog.localized(language),
            })
            .collect(),
    )
    .with_fallback(book.fallback().localized(language))
}

/// Rebuilds an [`EdgeSession`] from a synced config document, on top of a base session.
///
/// Reads the compiled `menu` node (a [`MenuBook`], ADR-0066) and installs the whole book, with the
/// catalog for the session's channel as its menu, and the `permissions` node (ADR-0070) into the
/// staff roster the edge authorises against. Any node that is absent or does not parse is left as
/// the base has it — a bad or partial publish never blanks a field, it just does not change it. The
/// exceptions are a node of settings (ADR-0160), such as `shift`, and the `fees` node (ADR-0159):
/// absent, each means its defaults, which for fees is none.
#[must_use]
pub fn session_from_config(base: &EdgeSession, document: &serde_json::Value) -> EdgeSession {
    let channel = base.sales_channel;
    let mut session = base.clone();
    apply::apply_menu(&mut session, document, channel);
    apply::apply_permissions(&mut session, document);
    apply::apply_capabilities(&mut session, document);
    apply::apply_floor(&mut session, document, channel);
    apply::apply_store_identity(&mut session, document);
    apply::apply_settings(&mut session, document);
    apply::apply_pricing(&mut session, document);
    apply::apply_bill_rules(&mut session, document);
    apply::apply_till_settings(&mut session, document);
    apply::apply_store_lan_tls(&mut session, document);
    apply::apply_qr_and_retention(&mut session, document);
    apply::apply_locale(&mut session, document);
    apply::apply_updates(&mut session, document);
    package::apply_package(&mut session, document);
    session
}

/// Restores the live session from the configuration this store last synced, so a box that reboots
/// with its WAN down still trades on its real menu ([ADR-0004](../../../docs/adr/0004-cloud-owned-configuration.md)).
///
/// Reads the local [`ConfigStore`]: [`ConfigStore::current`] first, then falling back to
/// [`ConfigStore::last_known_good`] — the two differ only after a rejected version, and the version
/// that validated is the right thing to come back on. Returns the version now live, or `None` when
/// this box has never synced (a first boot, which trades on [`EdgeSession::bootstrap`] until the
/// first pull answers) — which is also what the config-pull loop should start out holding, so a
/// restart does not re-pull a document it already has.
///
/// The highest receipt number the cloud has seen from this store, from the document's
/// `receipt_floor` node (`{ "number": M }`, ADR-0149), or `None` when the node is absent or is not a
/// whole number.
#[must_use]
pub fn receipt_floor(document: &serde_json::Value) -> Option<u64> {
    document
        .get("receipt_floor")
        .and_then(|node| node.get("number"))
        .and_then(serde_json::Value::as_u64)
}

/// Never fails the boot: a stored document that will not parse is logged and skipped, because a
/// store that will not start is worse than a store on a stale menu.
///
/// # Errors
///
/// [`PortError`] if the local store cannot be read at all — which is the same fault that would stop
/// the event log opening, so the caller treats it as one.
pub async fn restore_session_from_store<S>(edge: &Edge<S>) -> Result<Option<String>, PortError>
where
    S: EdgeStore + ConfigStore,
{
    let Some((version, document)) = stored_document(edge).await? else {
        return Ok(None);
    };
    let rebuilt = session_from_config(&edge.session(), &document);
    edge.apply_session(rebuilt);
    tracing::info!(%version, "restored the last synced configuration from local storage");
    Ok(Some(version))
}

/// The last document this store applied, as its version and its parsed JSON, or `None` if there is
/// none to read or it will not parse.
///
/// Shared by the two boot restores, which read the same document for two different readers — the
/// session, and the device deny-list — and must not disagree about which document that is. Both
/// log-and-continue rather than failing the boot: a store that will not start is worse than a store
/// on a stale menu.
///
/// # Errors
///
/// [`PortError`] if the local store cannot be read at all.
async fn stored_document<S>(
    edge: &Edge<S>,
) -> Result<Option<(String, serde_json::Value)>, PortError>
where
    S: EdgeStore + ConfigStore,
{
    let store_id = edge.store_id();
    let store = edge.store();
    let stored = match store.current(store_id).await? {
        Some(snapshot) => Some(snapshot),
        None => store.last_known_good(store_id).await?,
    };
    let Some(stored) = stored else {
        tracing::info!(
            "no configuration has been synced to this store yet: the staff roster and the menu are \
             both empty, so no sign-in will succeed and nothing is priced until the console \
             publishes them"
        );
        return Ok(None);
    };
    let version = stored.config_version_id.to_string();
    let Ok(document) = serde_json::from_str::<serde_json::Value>(stored.document.as_json()) else {
        // Unreachable through the port (a `ConfigDocument` holds validated JSON), so this is the
        // hand-edited-database case. Logged without the document: config carries no personal data,
        // but a whole document in a log line is noise nobody reads.
        tracing::warn!(
            %version,
            "the stored configuration is not JSON, so this store is starting as though it had never \
             synced: empty roster, empty menu, no sign-in and no prices until the next successful pull"
        );
        return Ok(None);
    };
    Ok(Some((version, document)))
}

/// Carries out any device revocation the stored document still names that this box has not already
/// carried out ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §6).
///
/// # Why boot needs its own call, and why it runs *after* the pairing table loads
///
/// `apply_origins` has a hole this deliberately does not copy: it runs only inside `pump_once`, so a
/// box that boots with its broadband down comes up with an empty allow-list until the first
/// successful pull. Here that would be worse than cosmetic — a store that reboots after the console
/// retires a till would have to reach the cloud before the retirement took effect.
///
/// It is a separate call rather than a branch of [`restore_session_from_store`] because of an
/// ordering fact in `compose`: the session restore runs before `Pairing::load()`, and the
/// blast-radius cap cannot be evaluated before the pairing table is in memory — it would read every
/// store as having nothing admitted, and the "would leave this store with no admitted device" rule
/// would never fire. So `compose` calls this one after the load, with the same document.
///
/// **This is not what makes a revocation survive the boot.** `Pairing::revoke` deletes the
/// `paired_devices` row and `Pairing::load()` cannot resurrect it, so a device already retired stays
/// retired with or without this call. What this closes is the window where the console published
/// while the box was down.
///
/// # Errors
///
/// [`PortError`] if the local store cannot be read at all — the same fault that would stop the event
/// log opening, so the caller treats it as one.
pub async fn restore_device_revocations<S>(
    edge: &Edge<S>,
    revocations: &DeviceRevocations,
) -> Result<usize, PortError>
where
    S: EdgeStore + ConfigStore,
{
    let Some((version, document)) = stored_document(edge).await? else {
        return Ok(0);
    };
    let retired = revocations.apply(&document).await?;
    if retired > 0 {
        tracing::warn!(
            %version,
            retired,
            "retired devices the console had revoked while this store was down, from the stored \
             configuration"
        );
    }
    Ok(retired)
}

/// A store's effective config as pulled from the cloud: its version and the document itself.
#[derive(Debug, Clone)]
pub struct SyncedConfig {
    /// The config version this document is, echoed back on the next pull so the cloud can answer
    /// "up to date" without resending.
    pub config_version_id: String,
    /// The effective config document (the merged Tenant→Brand→Store→Device tree).
    pub document: serde_json::Value,
}

/// A failure of the config transport itself — the cloud is unreachable or answered unparseably.
#[derive(Debug, thiserror::Error)]
#[error("the config transport failed: {0}")]
pub struct ConfigTransportError(String);

impl ConfigTransportError {
    /// Wraps a reason (for the store's log — configuration carries no personal data).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// The config pull the loop rides ([ADR-0039](../../../docs/adr/0039-config-delivery.md)): fetch the
/// store's effective document, given the version the store already holds. A seam, so the loop is
/// tested without a socket; the field implementation is an HTTPS client authenticated with the
/// store's scoped API key.
pub trait ConfigTransport: Send + Sync {
    /// Fetches the effective config, or `None` if `held_version` is already current — the pull the
    /// store initiates ([ADR-0039](../../../docs/adr/0039-config-delivery.md)).
    ///
    /// # Errors
    ///
    /// [`ConfigTransportError`] if the cloud could not be reached or its answer did not parse.
    fn fetch(
        &self,
        held_version: Option<&str>,
    ) -> impl Future<Output = Result<Option<SyncedConfig>, ConfigTransportError>> + Send;
}

/// The config-pull client: a transport to the cloud, the running edge to swap into, and the version
/// the store currently holds.
#[derive(Debug)]
pub struct ConfigClient<T, S> {
    transport: T,
    edge: Arc<Edge<S>>,
    held_version: Mutex<Option<String>>,
    /// The document this client last applied, so the next one can say which nodes it changed.
    applied: AppliedDocument,
    /// The same `Arc<Origins>` the CORS layer reads, or `None` on a client built without one — the
    /// on-fakes example and most tests, which serve no cross-origin caller.
    origins: Option<Arc<Origins>>,
    /// The pairing state and applied-revocation record the cloud's device deny-list is carried into
    /// ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §6), or
    /// `None` on a client built without one.
    revocations: Option<Arc<DeviceRevocations>>,
    /// The edge the `erasures` node is carried into (ADR-0206 decision 4), or `None`.
    erasures: Option<Arc<dyn erasures::SubjectErasure>>,
    /// This box's own lease and the shared standing a pull settles
    /// ([ADR-0123](../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)), or `None` on a
    /// client built without one — the on-fakes example and the tests, which have no lease.
    ///
    /// Here and not on the OTA tick or the heartbeat, though both already hold a `LeaseAuthority`:
    /// this loop is the one thing that learns the *authoritative* generation, a box with no rollout
    /// published never runs an OTA decision, and a heartbeat is a reporter. Hanging a store's
    /// trading posture off a loop that can legitimately be idle is how a gate becomes decorative.
    lease: Option<Arc<LeaseWatch>>,
}

impl<T, S> ConfigClient<T, S>
where
    T: ConfigTransport,
    S: EdgeStore + ConfigStore,
{
    /// Builds a client over a transport and the edge whose session it keeps current.
    ///
    /// `held_version` is what the store already has on disk — the value
    /// [`restore_session_from_store`] returned at boot — so the first pull asks for a *change*
    /// rather than re-fetching a document the store is already running. `None` on a box that has
    /// never synced.
    pub fn new(transport: T, edge: Arc<Edge<S>>, held_version: Option<String>) -> Self {
        Self {
            transport,
            edge,
            held_version: Mutex::new(held_version),
            applied: AppliedDocument::default(),
            origins: None,
            revocations: None,
            erasures: None,
            lease: None,
        }
    }

    /// Shares the allow-list this loop keeps current
    /// ([ADR-0111](../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)).
    ///
    /// `compose` hands over the same `Arc` the CORS layer holds, so a published `origins` node
    /// reaches the request path without a restart — the property every other config node already
    /// has.
    #[must_use]
    pub fn with_origins(mut self, origins: Arc<Origins>) -> Self {
        self.origins = Some(origins);
        self
    }

    /// Shares the pairing state and the applied-revocation record this loop carries the cloud's
    /// deny-list into ([ADR-0118](../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §6).
    ///
    /// Optional for the same reason `origins` is: the examples and the tests compose a loop with no
    /// pairing state, and a store whose console never revoked a device is unaffected either way.
    #[must_use]
    pub fn with_device_revocations(mut self, revocations: Arc<DeviceRevocations>) -> Self {
        self.revocations = Some(revocations);
        self
    }

    /// Shares this box's lease, so a pull settles whether a replacement has taken the store
    /// ([ADR-0123](../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)).
    ///
    /// Optional for the same reason `origins` and `revocations` are: the example and the tests
    /// compose a loop over a store that is not a `LeaseAuthority`, and a store the cloud has never
    /// issued a lease to reads `Active` either way.
    #[must_use]
    pub fn with_lease(mut self, lease: Arc<LeaseWatch>) -> Self {
        self.lease = Some(lease);
        self
    }

    /// The version the store currently holds, for the next pull.
    fn held(&self) -> Option<String> {
        self.held_version.lock().expect("held-version lock").clone()
    }

    /// Pulls once; if the cloud has a newer document, rebuilds the session and swaps it into the live
    /// edge, and records the new version. Returns the version applied, or `None` if already current.
    ///
    /// # Errors
    ///
    /// [`ConfigTransportError`] only for a transport failure. A document that does not change the
    /// session still counts as applied (its version is recorded), so the store stops re-pulling it.
    ///
    /// # Panics
    ///
    /// If the held-version lock is poisoned — unreachable, as its critical section only reads or
    /// writes a `String` and cannot itself panic.
    pub async fn pump_once(&self) -> Result<Option<String>, ConfigTransportError> {
        let Some(synced) = self.transport.fetch(self.held().as_deref()).await? else {
            return Ok(None);
        };
        // A package this edge cannot run refuses the whole document (ADR-0189 decision 6). The
        // version is held, as for any refusal, so it is not pulled again every interval.
        if package::refuses(self.edge.package_standing(), &synced) {
            *self.held_version.lock().expect("held-version lock") =
                Some(synced.config_version_id.clone());
            return Ok(None);
        }
        // The receipt floor first, before anything else in the document takes effect (ADR-0149): a
        // replacement box learns it is the store from this same document, and its first receipt
        // must already be above every number the cloud has seen. A floor that could not be written
        // holds the version back below, so the next pull tries again.
        let floor_applied = self.apply_receipt_floor(&synced).await;
        let base = self.edge.session();
        let rebuilt = session_from_config(&base, &synced.document);
        self.edge.apply_session(rebuilt);
        // The `lease` node is now live on the session, so weigh it: the generation the cloud
        // published against the one this box holds (ADR-0123). After the swap, because the
        // authoritative generation it reads is the one this document just carried; and awaited
        // rather than spawned, because the very next command may be the one that seats a table.
        if let Some(lease) = &self.lease {
            lease.settle(self.edge.session().lease_generation).await;
        }
        // Beside the session swap, not inside it: a different reader on a different carrier.
        if let Some(origins) = &self.origins {
            apply::apply_origins(origins, &synced.document);
        }
        // And the same again for the device deny-list, which additionally has to `await` a durable
        // write — something the pure `session_from_config` could not do even if it wanted to. The
        // session is already swapped and the counter is already selling on it, so a failure here
        // does not refuse the document; what it does is hold the version back (below), because an
        // unapplied revocation must not be forgotten.
        let revocations_applied = match &self.revocations {
            None => true,
            Some(revocations) => match revocations.apply(&synced.document).await {
                Ok(_) => true,
                Err(error) => {
                    tracing::warn!(
                        %error,
                        version = %synced.config_version_id,
                        "could not read which device revocations this store has already carried out; holding this config version back so the next pull re-fetches it and the published deny-list is applied then"
                    );
                    false
                }
            },
        };
        let erasures_applied = erasures::apply(self.erasures.as_deref(), &synced.document).await;
        // The session, the lease and the origins are all live now, so tell the open tills: each one
        // reloads what it draws from configuration without a new sign-in (ADR-0160 item 7).
        let changed = self.applied.replace(&synced.document);
        self.edge
            .announce_config(&synced.config_version_id, changed);
        // Store it before recording the version: the live session is already swapped either way, and
        // what this buys is the *next* boot. A failure here is a degradation (the box will re-pull
        // after a restart), not a reason to refuse a document the counter is already selling on.
        self.persist(&synced).await;
        // The held version is what the *next* pull sends, and the cloud answers "already current"
        // to it — so recording a version whose deny-list did not apply would mean the store never
        // sees that document again, and the revocation would be lost until somebody published a
        // newer version for an unrelated reason. Holding it back costs one repeated pull per
        // interval and buys a security directive that keeps being attempted until it lands.
        //
        // A *refusal* is deliberately not retried this way: the caps returned `Ok`, the document is
        // as applied as it is ever going to be, and re-deciding it every interval would produce the
        // same refusal and the same log line for ever. The escape hatch there is a corrected
        // publish or a rollback, not a retry.
        if revocations_applied && floor_applied && erasures_applied {
            *self.held_version.lock().expect("held-version lock") =
                Some(synced.config_version_id.clone());
        }
        tracing::info!(version = %synced.config_version_id, "applied a new store config");
        Ok(Some(synced.config_version_id))
    }

    /// Raises the receipt counter to the document's `receipt_floor`, if it carries one
    /// ([ADR-0149](../../../docs/adr/0149-a-replacement-box-numbers-above-what-the-cloud-has-seen.md)).
    /// Returns whether the document is done with: `true` with no floor or a floor written, `false`
    /// when the write failed and the version must be pulled again.
    async fn apply_receipt_floor(&self, synced: &SyncedConfig) -> bool {
        let Some(floor) = receipt_floor(&synced.document) else {
            return true;
        };
        match self.edge.raise_receipt_floor(floor).await {
            Ok(()) => {
                tracing::info!(
                    floor,
                    "receipt numbers continue above what the cloud has seen"
                );
                true
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    floor,
                    version = %synced.config_version_id,
                    "could not raise the receipt counter to the published floor; holding this config version back so the next pull tries again"
                );
                false
            }
        }
    }

    /// Writes an applied document to the store's local [`ConfigStore`], so the next boot restores it
    /// instead of coming up on defaults.
    ///
    /// Every failure is logged and swallowed. The document has already been applied to the live
    /// session, so the only thing lost is the offline restart, and losing that quietly beats a
    /// transport error that would make the loop back off and stop pulling.
    async fn persist(&self, synced: &SyncedConfig) {
        let Ok(config_version_id) = synced.config_version_id.parse::<ConfigVersionId>() else {
            tracing::warn!(
                version = %synced.config_version_id,
                "the cloud's config version is not a ULID; applied but not stored, so a restart re-pulls it"
            );
            return;
        };
        let document = match serde_json::value::to_raw_value(&synced.document) {
            Ok(raw) => ConfigDocument::new(raw),
            Err(error) => {
                tracing::warn!(%error, "the applied config document could not be re-encoded to store");
                return;
            }
        };
        let update = ConfigUpdate::Snapshot(ConfigSnapshot {
            config_version_id,
            store_id: self.edge.store_id(),
            document,
        });
        let store = self.edge.store();
        let stored = async {
            let mut tx = store.begin().await?;
            store.apply(&mut tx, &update).await?;
            tx.commit().await
        }
        .await;
        if let Err(error) = stored {
            tracing::warn!(
                %error,
                version = %synced.config_version_id,
                "applied the new config but could not store it; a restart will re-pull it"
            );
        }
    }

    /// Runs the config-pull loop until `shutdown` resolves: pull, apply anything new, wait
    /// `poll_interval`, repeat. A transport error is logged and retried after a shorter backoff
    /// instead — the store keeps trading on its last-known-good session while the link is down.
    ///
    /// The cloud answers a pull immediately (it does not yet park the connection until the config
    /// changes), so the loop paces itself with `poll_interval` rather than pulling in a tight spin;
    /// a published change reaches the counter within one interval. Server-side long-poll is a later
    /// optimisation ([ADR-0039](../../../docs/adr/0039-config-delivery.md)); the seam does not change
    /// when it lands. Both the interval wait and the error backoff are cut short by `shutdown`, so a
    /// stop drains promptly.
    pub async fn run<F>(self, poll_interval: Duration, shutdown: F)
    where
        F: Future<Output = ()> + Send,
    {
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                result = self.pump_once() => {
                    let wait = match result {
                        Ok(_) => poll_interval,
                        Err(error) => {
                            tracing::warn!(%error, "config pull failed; backing off");
                            RETRY_BACKOFF
                        }
                    };
                    tokio::select! {
                        () = &mut shutdown => break,
                        () = tokio::time::sleep(wait) => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod paper_dates_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod origins_node_tests;
