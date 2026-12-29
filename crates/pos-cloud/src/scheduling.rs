// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Scheduled, effective-dated config publishes (Track M3, [ADR-0077](../../../docs/adr/0077-campaigns-and-scheduling.md)).
//!
//! Every other publish is immediate: a handler compiles a node and versions it *now*. A Tết menu, or a
//! midnight price change, needs it to switch on *then* — without a human awake at 00:00. This module is
//! that mechanism: a **snapshot** of a node value, its target `(store, node key)`, and an `effective_at`
//! sit in a table until a background **activator** applies them at their time, through the same config
//! tree the immediate publishes use.
//!
//! Snapshot-at-schedule, not recompute-at-fire: the value stored is what was authored and reviewed when
//! the publish was scheduled, so later edits never leak into a publish nobody looked at again. The
//! mechanism is node-agnostic — the activator writes whatever `node_key`/`node_value` a row carries onto
//! the Store layer — so menu, tax, and campaign publishes can all be future-dated; this track wires the
//! campaign schedule route, the rest reuse the same store and activator.

use core::future::Future;
use core::time::Duration;

use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
use pos_proto::ulid::Ulid;

use pos_proto::ClockSource;
use pos_proto::settings::Setting;

use crate::config_tree::{
    CapabilityValidator, ConfigError, ConfigLevel, ConfigTree, ConfigTreeStore,
};
use crate::health::{TaskHealthStore, tick_detail};
use crate::releases::{PairTally, ReleaseStatus, ReleaseStore, status_from_tally};
use crate::version::UpdateOutcome;

mod confirm;
mod withdrawn;

pub use confirm::check_confirmations;

/// The canonical name of the scheduled-publish activator loop, for task-health reporting.
pub const SCHEDULED_PUBLISH_ACTIVATOR: &str = "scheduled_publish_activator";

/// A scheduled publish's lifecycle status.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ScheduledPublishStatus {
    /// Waiting for its effective time; the activator will apply it.
    Pending,
    /// Applied — its node was published as a config version.
    Applied,
    /// Cancelled by an operator before it fired; never applied.
    Cancelled,
}

impl ScheduledPublishStatus {
    /// The stored token.
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Applied => "APPLIED",
            Self::Cancelled => "CANCELLED",
        }
    }

    /// Parses a stored token, defaulting an unknown one to [`Pending`](ScheduledPublishStatus::Pending).
    #[must_use]
    pub fn from_wire(token: &str) -> Self {
        match token {
            "APPLIED" => Self::Applied,
            "CANCELLED" => Self::Cancelled,
            _ => Self::Pending,
        }
    }
}

/// A publish to schedule: the snapshot and when to apply it.
#[derive(Debug, Clone)]
pub struct NewScheduledPublish {
    /// The row's id (a ULID string), server-minted.
    pub id: String,
    /// The tenant the store belongs to.
    pub tenant_id: TenantId,
    /// The store to publish to.
    pub store_id: StoreId,
    /// The Store-layer key to write (`campaigns`, `menu`, `tax`, …).
    pub node_key: String,
    /// The snapshotted node value, as it was compiled at schedule time.
    pub node_value: serde_json::Value,
    /// When to apply it, Unix milliseconds.
    pub effective_at_ms: i64,
    /// The admin who scheduled it (id string), for the audit trail.
    pub created_by: String,
    /// The release this pair belongs to, or `None` for a standalone schedule.
    ///
    /// `None` is ADR-0077's original shape and stays exactly as it was: the per-store campaign
    /// schedule is not a release and does not become one
    /// ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md)).
    pub release_id: Option<String>,
    /// The IANA zone this row's instant was resolved against, or `None`.
    ///
    /// Written beside the instant rather than derived from the store later, because it describes a
    /// decision an operator approved: "04:00 at Ginza" and the same moment read elsewhere are one
    /// number and two sentences, and
    /// [ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md) §26 rejected
    /// fire-time conversion so the operator could be shown the first. A store whose published zone
    /// changes afterwards must not silently re-describe a schedule that was already signed off.
    ///
    /// `None` for a release timed as a plain UTC instant, which needs no zone, for ADR-0077's
    /// standalone schedules, which are not releases, and for any row written before the column
    /// existed. All three mean the same thing to a reader: this row cannot name its clock.
    pub resolved_timezone: Option<String>,
}

/// A stored scheduled publish.
#[derive(Debug, Clone)]
pub struct ScheduledPublish {
    /// The row's id.
    pub id: String,
    /// The tenant.
    pub tenant_id: TenantId,
    /// The store.
    pub store_id: StoreId,
    /// The Store-layer key.
    pub node_key: String,
    /// The snapshotted node value.
    pub node_value: serde_json::Value,
    /// When it applies, Unix milliseconds.
    pub effective_at_ms: i64,
    /// Its status.
    pub status: ScheduledPublishStatus,
    /// When it was scheduled, Unix milliseconds.
    pub created_at_ms: i64,
    /// The config version it published as, once applied.
    pub applied_version_id: Option<String>,
    /// The release this pair belongs to, or `None` for a standalone schedule.
    pub release_id: Option<String>,
    /// Why it last failed to apply, or `None`.
    ///
    /// Recorded on the row rather than only logged, because a release's `partial` is *derived* from
    /// its pairs (ADR-0125 §4) and a failure nobody can read is a release that reports itself as
    /// still trying. A row that fails stays `Pending` and is retried; the text is the most recent
    /// reason, not a history.
    pub failure: Option<String>,
    /// The IANA zone this row's instant was resolved against, or `None`.
    ///
    /// The read side of [`NewScheduledPublish::resolved_timezone`], and what lets the console print
    /// "04:00 Asia/Tokyo" where it could previously only print an instant in whatever clock the
    /// reader's browser was in.
    pub resolved_timezone: Option<String>,
}

/// One pair of a release as its report reads it: which node, at which store, and how it stands. The node's
/// value is left out: a release holds one for every store it goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasePair {
    /// The row's id.
    pub id: String,
    /// The store.
    pub store_id: StoreId,
    /// The Store-layer key.
    pub node_key: String,
    /// When it applies, Unix milliseconds.
    pub effective_at_ms: i64,
    /// Its status.
    pub status: ScheduledPublishStatus,
    /// The config version it published as, once applied.
    pub applied_version_id: Option<String>,
    /// Why it last failed to apply, or `None` ([`ScheduledPublish::failure`]).
    pub failure: Option<String>,
    /// The IANA zone its instant was resolved against ([`ScheduledPublish::resolved_timezone`]).
    pub resolved_timezone: Option<String>,
}

impl From<&ScheduledPublish> for ReleasePair {
    fn from(publish: &ScheduledPublish) -> Self {
        Self {
            id: publish.id.clone(),
            store_id: publish.store_id,
            node_key: publish.node_key.clone(),
            effective_at_ms: publish.effective_at_ms,
            status: publish.status,
            applied_version_id: publish.applied_version_id.clone(),
            failure: publish.failure.clone(),
            resolved_timezone: publish.resolved_timezone.clone(),
        }
    }
}

/// Persists and reads scheduled publishes.
///
/// `schedule` inserts a pending row; `due_stores` and `due` read the pending rows whose time has come (across
/// all tenants — the activator is fleet-wide, read as the trusted owner); `list_for_store` reads a store's
/// pending publishes for the console; `cancel` withdraws one; `mark_applied` records that a row
/// published as a given version. Writes and per-store reads are tenant-scoped.
pub trait ScheduledPublishStore {
    /// Schedules a publish.
    fn schedule(
        &self,
        publish: &NewScheduledPublish,
    ) -> impl Future<Output = Result<(), ScheduledPublishError>> + Send;

    /// The stores with a pending publish whose `effective_at` is at or before `now_ms`, across all tenants,
    /// the one waiting longest first.
    fn due_stores(
        &self,
        now_ms: i64,
    ) -> impl Future<Output = Result<Vec<(TenantId, StoreId)>, ScheduledPublishError>> + Send;

    /// One store's pending publishes whose `effective_at` is at or before `now_ms`, soonest first. Each holds
    /// its whole node, so a pass reads one store's at a time and a fleet's release is never in memory at once.
    fn due(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        now_ms: i64,
    ) -> impl Future<Output = Result<Vec<ScheduledPublish>, ScheduledPublishError>> + Send;

    /// A store's pending publishes, soonest first, for the console.
    fn list_for_store(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<Vec<ScheduledPublish>, ScheduledPublishError>> + Send;

    /// Cancels a pending publish. Returns whether a pending row with that id existed.
    fn cancel(
        &self,
        tenant_id: TenantId,
        id: &str,
    ) -> impl Future<Output = Result<bool, ScheduledPublishError>> + Send;

    /// Marks a publish applied, recording the config version it produced. Only a still-pending row is
    /// moved, so a row cannot be applied twice.
    fn mark_applied(
        &self,
        id: &str,
        version_id: &str,
    ) -> impl Future<Output = Result<(), ScheduledPublishError>> + Send;

    /// Records why a publish last failed. The row stays pending and is retried on the next pass.
    ///
    /// Separate from [`mark_applied`](ScheduledPublishStore::mark_applied) because a failure is not
    /// a terminal state here: the activator retries, and what an operator needs meanwhile is the
    /// reason, on the row, where the release's report reads it.
    fn mark_failed(
        &self,
        id: &str,
        failure: &str,
    ) -> impl Future<Output = Result<(), ScheduledPublishError>> + Send;

    /// Every pair of one release, for the node × store report and the release's own state, without the nodes
    /// they publish.
    fn list_for_release(
        &self,
        tenant_id: TenantId,
        release_id: &str,
    ) -> impl Future<Output = Result<Vec<ReleasePair>, ScheduledPublishError>> + Send;
}

/// A failure of the scheduled-publish store itself.
#[derive(Debug, thiserror::Error)]
#[error("the scheduled-publish store failed: {0}")]
pub struct ScheduledPublishError(String);

impl ScheduledPublishError {
    /// Wraps a message (for the server's log).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// A fresh config version id from `now_ms` plus OS entropy, or `None` if entropy is unavailable — the
/// same shape the immediate-publish handlers use.
fn mint_version_id(now_ms: i64) -> Option<ConfigVersionId> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    let ms = u64::try_from(now_ms.max(0)).unwrap_or(0);
    Some(ConfigVersionId::new(Ulid::from_parts(
        ms,
        u128::from_le_bytes(bytes),
    )))
}

/// Applies one scheduled publish: sets its snapshotted node on the store's Store layer and versions it
/// through the config tree — the same load→merge→publish→save shape the immediate publishes use.
/// Returns the new config version id.
///
/// A node that would make the store run a value that needs a recorded confirmation, which it did not
/// run before, is not applied, and is reported as a node that no longer validates
/// ([`check_confirmations`]). Nothing is saved for it.
async fn apply_one<Cfg>(
    config_trees: &Cfg,
    register: &[Setting],
    publish: &ScheduledPublish,
    now_ms: i64,
) -> Result<ConfigVersionId, String>
where
    Cfg: ConfigTreeStore,
{
    let loaded = config_trees
        .load(publish.tenant_id, publish.store_id)
        .await
        .map_err(|error| error.to_string())?;
    let (state_before, row_version) = match loaded {
        Some(versioned) => (Some(versioned.record), Some(versioned.etag)),
        None => (None, None),
    };
    let (store_layer, node_keys) = confirm::composed(register, state_before.as_ref(), publish)?;
    let mut tree = match state_before {
        Some(existing) => ConfigTree::from_state(publish.store_id, CapabilityValidator, existing),
        None => ConfigTree::new(publish.store_id, CapabilityValidator),
    };
    let version_id = mint_version_id(now_ms).ok_or_else(|| "OS entropy unavailable".to_owned())?;
    match tree.publish(ConfigLevel::Store, store_layer, version_id, node_keys) {
        Ok(id) => {
            // The activator has no operator and no `If-Match`, but it still composes on what it
            // read, so it takes the same precondition every console write does
            // ([ADR-0095](../../../docs/adr/0095-conditional-writes-for-collections.md)). Losing the
            // race is not an error: the row stays pending and the next tick re-reads and retries,
            // which is exactly what `pass` already does for every other failure.
            match config_trees
                .save(
                    publish.tenant_id,
                    publish.store_id,
                    &tree.state(),
                    row_version.as_ref(),
                )
                .await
                .map_err(|error| error.to_string())?
            {
                UpdateOutcome::Updated(_) => Ok(id),
                UpdateOutcome::VersionMismatch | UpdateOutcome::NotFound => Err(
                    "the store's configuration changed while this scheduled publish was being \
                     applied; it stays pending and the next pass will retry it"
                        .to_owned(),
                ),
            }
        }
        Err(ConfigError::Invalid(violations)) => {
            Err(format!("the scheduled node is invalid: {violations:?}"))
        }
    }
}

/// Due rows, reordered so each `(release, store)` group applies in dependency order.
///
/// The store's `due` read sorts by effective time, which is the right order for unrelated rows and
/// the wrong one within a release: a Tết release carrying both `tax` and `menu` gives them the same
/// instant, and applying them as they were typed publishes the menu against last year's tax table
/// until the next write lands ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md)
/// §6).
///
/// Grouped by `(release, store)` rather than by release alone, because the prerequisite is a fact
/// about one store's config tree: Ginza's `menu` waits on Ginza's `tax`, not on Hanoi's. Rows with no
/// release keep their `due` order untouched — ADR-0077's standalone schedules are one node each and
/// have nothing to order against.
fn in_dependency_order(due: Vec<ScheduledPublish>) -> Vec<ScheduledPublish> {
    let mut standalone: Vec<ScheduledPublish> = Vec::new();
    // Insertion-ordered, so groups keep the `due` order they arrived in and the pass stays
    // deterministic for a reader comparing two runs.
    let mut groups: Vec<((String, StoreId), Vec<ScheduledPublish>)> = Vec::new();
    for row in due {
        let Some(release_id) = row.release_id.clone() else {
            standalone.push(row);
            continue;
        };
        let key = (release_id, row.store_id);
        if let Some((_, rows)) = groups.iter_mut().find(|(existing, _)| *existing == key) {
            rows.push(row);
        } else {
            groups.push((key, vec![row]));
        }
    }
    let mut ordered = standalone;
    for (_, rows) in groups {
        let nodes: Vec<String> = rows.iter().map(|row| row.node_key.clone()).collect();
        // Each ordered name takes a row that has not been placed yet. Matching on the node alone
        // would hand the same row back for a group naming one node twice — one row applied twice
        // and the other silently dropped — which is a shape the ordering must not be able to
        // create, however unreachable the schedule route makes it.
        let mut placed = vec![false; rows.len()];
        for node in crate::releases::order_for_release(&nodes) {
            if let Some(at) = rows
                .iter()
                .enumerate()
                .position(|(at, row)| !placed[at] && row.node_key == node)
            {
                placed[at] = true;
                ordered.push(rows[at].clone());
            }
        }
    }
    ordered
}

/// How one release's pairs stand, counted from their rows.
///
/// A pair that *failed* to apply is still `Pending` — the activator retries it, and the reason sits
/// in `failure` for the report to read — so it is counted as pending here, not as a loss. What
/// counts against a release is a pair that will never publish, which is a cancelled one
/// ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md) §5: cancelling
/// withdraws the still-pending rows and leaves the applied ones alone, and that shape is a
/// `partial`).
fn tally_pairs(pairs: &[ReleasePair]) -> PairTally {
    let mut tally = PairTally {
        pending: 0,
        applied: 0,
        failed: 0,
    };
    for pair in pairs {
        match pair.status {
            ScheduledPublishStatus::Pending => tally.pending += 1,
            ScheduledPublishStatus::Applied => tally.applied += 1,
            ScheduledPublishStatus::Cancelled => tally.failed += 1,
        }
    }
    tally
}

/// Re-derives every in-flight release's state from its own pairs, and records the ones that moved.
///
/// The release row's `status` is a stored roll-up, not a second source of truth: it exists so the
/// console's list does not have to aggregate N × M pair rows per release, and this is the one writer
/// that keeps it honest. Derived rather than asserted, so a release cannot claim `applied` while a
/// pair of its own says otherwise ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md)
/// §4).
///
/// Only forward. A release `in_flight` with no pairs at all derives as `draft`, and writing that back
/// would un-schedule a release an operator has already approved — it is a bug in whatever emptied the
/// pairs, so it is logged and the row is left alone rather than quietly rewound.
///
/// A release whose roll-up cannot be read or written is logged and skipped, not propagated: the pass
/// that applied the publishes has already succeeded, and failing it here would re-apply nothing and
/// report the activator as broken.
async fn settle_releases<S, R>(scheduled: &S, releases: &R) -> Result<usize, String>
where
    S: ScheduledPublishStore,
    R: ReleaseStore,
{
    let in_flight = releases
        .in_flight()
        .await
        .map_err(|error| error.to_string())?;
    let mut moved = 0_usize;
    for release in in_flight {
        let pairs = match scheduled
            .list_for_release(release.tenant_id, &release.id)
            .await
        {
            Ok(pairs) => pairs,
            Err(error) => {
                tracing::error!(%error, release = %release.id, "could not read a release's pairs to settle it");
                continue;
            }
        };
        let derived = status_from_tally(tally_pairs(&pairs));
        if derived == release.status {
            continue;
        }
        if derived == ReleaseStatus::Draft {
            tracing::error!(
                release = %release.id,
                "an in-flight release has no pairs; leaving its recorded state alone"
            );
            continue;
        }
        match releases
            .set_status(release.tenant_id, &release.id, derived)
            .await
        {
            Ok(true) => {
                tracing::info!(release = %release.id, status = derived.as_wire(), "a release moved state");
                moved += 1;
            }
            Ok(false) => {
                tracing::warn!(release = %release.id, "a release vanished while being settled");
            }
            Err(error) => {
                tracing::error!(%error, release = %release.id, "could not record a release's new state");
            }
        }
    }
    Ok(moved)
}

/// Applies one store's due publishes, answering how many landed.
async fn apply_store<S, Cfg>(
    scheduled: &S,
    config_trees: &Cfg,
    register: &[Setting],
    due: Vec<ScheduledPublish>,
    now_ms: i64,
) -> usize
where
    S: ScheduledPublishStore,
    Cfg: ConfigTreeStore,
{
    let mut applied = 0_usize;
    for publish in in_dependency_order(withdrawn::set_aside(scheduled, due).await) {
        match apply_one(config_trees, register, &publish, now_ms).await {
            Ok(version_id) => {
                if let Err(error) = scheduled
                    .mark_applied(&publish.id, &version_id.to_string())
                    .await
                {
                    // The node published but the row did not flip: log it. Next tick re-applies the
                    // same snapshot (idempotent — it just versions the identical node again) and
                    // retries the mark, rather than losing the publish.
                    tracing::error!(%error, id = %publish.id, "scheduled publish applied but could not be marked");
                } else {
                    applied += 1;
                }
            }
            Err(error) => {
                tracing::error!(%error, id = %publish.id, node = %publish.node_key, "a scheduled publish failed to apply; left pending to retry");
                // The reason goes on the row as well as into the log, because a release's report is
                // read from its pairs and a failure only the server can see is a release that looks
                // like it is still trying.
                if let Err(recording) = scheduled.mark_failed(&publish.id, &error).await {
                    tracing::error!(error = %recording, id = %publish.id, "could not record why a scheduled publish failed");
                }
            }
        }
    }
    applied
}

/// One activator pass: applies every publish whose time has come. A row that fails to apply records
/// why on itself and is left pending to retry on the next tick, so one bad snapshot never blocks the
/// others. Returns how many were applied.
async fn pass<S, Cfg, R>(
    scheduled: &S,
    config_trees: &Cfg,
    releases: &R,
    now_ms: i64,
) -> Result<usize, String>
where
    S: ScheduledPublishStore,
    Cfg: ConfigTreeStore,
    R: ReleaseStore,
{
    let register = pos_proto::settings::register();
    pass_against(scheduled, config_trees, releases, &register, now_ms).await
}

/// [`pass`] against `register`, which a test passes its own of.
async fn pass_against<S, Cfg, R>(
    scheduled: &S,
    config_trees: &Cfg,
    releases: &R,
    register: &[Setting],
    now_ms: i64,
) -> Result<usize, String>
where
    S: ScheduledPublishStore,
    Cfg: ConfigTreeStore,
    R: ReleaseStore,
{
    let stores = scheduled
        .due_stores(now_ms)
        .await
        .map_err(|error| error.to_string())?;
    let mut applied = 0_usize;
    for (tenant, store) in stores {
        match scheduled.due(tenant, store, now_ms).await {
            Ok(due) => {
                applied += apply_store(scheduled, config_trees, register, due, now_ms).await;
            }
            Err(error) => {
                tracing::error!(%error, %store, "a store's scheduled publishes could not be read; left pending to retry");
            }
        }
    }
    // After the writes, not before: a release's state is derived from its pairs, so it is read once
    // they have settled. A release whose last pair applied on this very pass reaches `applied` in
    // the same tick rather than looking like it is still going until the next one.
    settle_releases(scheduled, releases).await?;
    Ok(applied)
}

/// Runs the scheduled-publish activator until `shutdown` resolves. Each tick applies every publish
/// whose effective time has arrived, re-derives every in-flight release's state from its pairs, and
/// records its own health — the same supervised-loop shape as the retention and alert loops.
///
/// It stays one loop. A release is bookkeeping over rows this activator already walks
/// ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md) §1), so a second
/// loop would only add a way for the two to disagree about what has published.
pub async fn run<S, Cfg, R, Th, C>(
    scheduled: S,
    config_trees: Cfg,
    releases: R,
    task_health: Th,
    clock: C,
    interval: Duration,
    shutdown: impl Future<Output = ()>,
) where
    S: ScheduledPublishStore + Sync,
    Cfg: ConfigTreeStore + Sync,
    R: ReleaseStore + Sync,
    Th: TaskHealthStore + Sync,
    C: ClockSource,
{
    tokio::pin!(shutdown);
    loop {
        let now = clock.now();
        let detail = match pass(
            &scheduled,
            &config_trees,
            &releases,
            now.as_milliseconds_since_epoch(),
        )
        .await
        {
            Ok(applied) => {
                if applied > 0 {
                    tracing::info!(applied, "scheduled-publish activator applied due publishes");
                }
                tick_detail(
                    true,
                    interval.as_secs(),
                    serde_json::json!({ "applied": applied }),
                )
            }
            Err(error) => {
                tracing::error!(%error, "scheduled-publish activator pass failed; will retry");
                tick_detail(false, interval.as_secs(), serde_json::json!({}))
            }
        };
        if let Err(error) = task_health
            .record_tick(SCHEDULED_PUBLISH_ACTIVATOR, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording scheduled-publish-activator task health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => {
                tracing::info!("scheduled-publish activator shutting down");
                return;
            }
            () = tokio::time::sleep(interval) => {}
        }
    }
}

#[cfg(test)]
mod tests;
