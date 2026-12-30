// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use std::sync::Mutex;

use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;

use super::{
    NewScheduledPublish, ReleasePair, ScheduledPublish, ScheduledPublishError,
    ScheduledPublishStatus, ScheduledPublishStore,
};
use crate::config_tree::ConfigTreeStore;
use crate::releases::{
    NewRelease, Release, ReleaseMoment, ReleaseStatus, ReleaseStore, ReleaseStoreError,
};

#[derive(Default)]
pub(super) struct FakeReleases {
    rows: Mutex<Vec<Release>>,
}

impl FakeReleases {
    /// A release already scheduled, so the roll-up has something in flight to settle.
    fn scheduled(id: &str, tenant_id: TenantId) -> Self {
        Self {
            rows: Mutex::new(vec![Release {
                id: id.to_owned(),
                tenant_id,
                name: "Tết".to_owned(),
                status: ReleaseStatus::Scheduled,
                target_group_id: None,
                moment: Some(ReleaseMoment::Instant(5_000)),
                created_by: "admin".to_owned(),
                created_at_ms: 0,
                updated_at_ms: 0,
            }]),
        }
    }

    fn status_of(&self, id: &str) -> Option<ReleaseStatus> {
        self.rows
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.status)
    }
}

impl ReleaseStore for FakeReleases {
    async fn create(&self, release: &NewRelease) -> Result<(), ReleaseStoreError> {
        self.rows.lock().expect("lock").push(Release {
            id: release.id.clone(),
            tenant_id: release.tenant_id,
            name: release.name.clone(),
            status: ReleaseStatus::Draft,
            target_group_id: release.target_group_id.clone(),
            moment: release.moment.clone(),
            created_by: release.created_by.clone(),
            created_at_ms: 0,
            updated_at_ms: 0,
        });
        Ok(())
    }

    async fn list_for_tenant(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Release>, ReleaseStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn fetch_one(
        &self,
        tenant_id: TenantId,
        id: &str,
    ) -> Result<Option<Release>, ReleaseStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.tenant_id == tenant_id && row.id == id)
            .cloned())
    }

    async fn set_status(
        &self,
        tenant_id: TenantId,
        id: &str,
        status: ReleaseStatus,
    ) -> Result<bool, ReleaseStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        let Some(row) = rows
            .iter_mut()
            .find(|row| row.tenant_id == tenant_id && row.id == id)
        else {
            return Ok(false);
        };
        row.status = status;
        Ok(true)
    }

    async fn in_flight(&self) -> Result<Vec<Release>, ReleaseStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| {
                matches!(
                    row.status,
                    ReleaseStatus::Scheduled | ReleaseStatus::Applying
                )
            })
            .cloned()
            .collect())
    }
}

#[derive(Default)]
pub(super) struct FakeScheduled {
    rows: Mutex<Vec<ScheduledPublish>>,
}

impl ScheduledPublishStore for FakeScheduled {
    async fn schedule(&self, publish: &NewScheduledPublish) -> Result<(), ScheduledPublishError> {
        self.rows.lock().expect("lock").push(ScheduledPublish {
            id: publish.id.clone(),
            tenant_id: publish.tenant_id,
            store_id: publish.store_id,
            node_key: publish.node_key.clone(),
            node_value: publish.node_value.clone(),
            effective_at_ms: publish.effective_at_ms,
            status: ScheduledPublishStatus::Pending,
            created_at_ms: 0,
            applied_version_id: None,
            release_id: publish.release_id.clone(),
            failure: None,
            resolved_timezone: publish.resolved_timezone.clone(),
        });
        Ok(())
    }

    async fn came_due(&self, since_ms: i64, now_ms: i64) -> Result<bool, ScheduledPublishError> {
        Ok(self.rows.lock().expect("lock").iter().any(|row| {
            row.status == ScheduledPublishStatus::Pending
                && row.effective_at_ms > since_ms
                && row.effective_at_ms <= now_ms
        }))
    }

    async fn due_stores(
        &self,
        now_ms: i64,
    ) -> Result<Vec<(TenantId, StoreId)>, ScheduledPublishError> {
        let mut stores = Vec::new();
        for row in self.rows.lock().expect("lock").iter() {
            let store = (row.tenant_id, row.store_id);
            let ripe =
                row.status == ScheduledPublishStatus::Pending && row.effective_at_ms <= now_ms;
            if ripe && !stores.contains(&store) {
                stores.push(store);
            }
        }
        Ok(stores)
    }

    async fn due(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        now_ms: i64,
    ) -> Result<Vec<ScheduledPublish>, ScheduledPublishError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| {
                (row.tenant_id, row.store_id) == (tenant_id, store_id)
                    && row.status == ScheduledPublishStatus::Pending
                    && row.effective_at_ms <= now_ms
            })
            .cloned()
            .collect())
    }

    async fn list_for_store(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
    ) -> Result<Vec<ScheduledPublish>, ScheduledPublishError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| {
                row.tenant_id == tenant_id
                    && row.store_id == store_id
                    && row.status == ScheduledPublishStatus::Pending
            })
            .cloned()
            .collect())
    }

    async fn cancel(&self, tenant_id: TenantId, id: &str) -> Result<bool, ScheduledPublishError> {
        let mut rows = self.rows.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.tenant_id == tenant_id
                && row.id == id
                && row.status == ScheduledPublishStatus::Pending
            {
                row.status = ScheduledPublishStatus::Cancelled;
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn mark_applied(&self, id: &str, version_id: &str) -> Result<(), ScheduledPublishError> {
        let mut rows = self.rows.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.id == id && row.status == ScheduledPublishStatus::Pending {
                row.status = ScheduledPublishStatus::Applied;
                row.applied_version_id = Some(version_id.to_owned());
                // The real adapter clears the column on success, so a row that failed once and
                // then landed does not keep explaining itself. A fake that only set it would let
                // a stale-reason bug pass.
                row.failure = None;
            }
        }
        Ok(())
    }

    async fn mark_failed(&self, id: &str, failure: &str) -> Result<(), ScheduledPublishError> {
        let mut rows = self.rows.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.id == id && row.status == ScheduledPublishStatus::Pending {
                row.failure = Some(failure.to_owned());
            }
        }
        Ok(())
    }

    async fn list_for_release(
        &self,
        tenant_id: TenantId,
        release_id: &str,
    ) -> Result<Vec<ReleasePair>, ScheduledPublishError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| {
                row.tenant_id == tenant_id && row.release_id.as_deref() == Some(release_id)
            })
            .map(ReleasePair::from)
            .collect())
    }
}

pub(super) fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(1))
}

pub(super) fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(2))
}

pub(super) fn new_publish(id: &str, effective_at_ms: i64) -> NewScheduledPublish {
    NewScheduledPublish {
        id: id.to_owned(),
        tenant_id: tenant(),
        store_id: store(),
        node_key: "inventory".to_owned(),
        node_value: serde_json::json!({ "ingredients": [] }),
        effective_at_ms,
        created_by: "admin-1".to_owned(),
        release_id: None,
        resolved_timezone: None,
    }
}

#[tokio::test]
async fn due_returns_only_ripe_pending_rows_and_cancel_withdraws() {
    let store_seam = FakeScheduled::default();
    store_seam
        .schedule(&new_publish("past", 1_000))
        .await
        .expect("schedule past");
    store_seam
        .schedule(&new_publish("future", 9_999_999))
        .await
        .expect("schedule future");

    // Only the ripe one is due at t=5000.
    let due = store_seam.due(tenant(), store(), 5_000).await.expect("due");
    assert_eq!(due.len(), 1);
    assert_eq!(due.first().expect("row").id, "past");

    // Applying it removes it from due and records the version.
    store_seam
        .mark_applied("past", "ver-1")
        .await
        .expect("apply");
    assert!(
        store_seam
            .due(tenant(), store(), 5_000)
            .await
            .expect("due again")
            .is_empty()
    );

    // The future one lists for the store and can be cancelled.
    assert_eq!(
        store_seam
            .list_for_store(tenant(), store())
            .await
            .expect("list")
            .len(),
        1
    );
    assert!(store_seam.cancel(tenant(), "future").await.expect("cancel"));
    assert!(
        store_seam
            .list_for_store(tenant(), store())
            .await
            .expect("list after cancel")
            .is_empty()
    );
    // Cancelling an unknown id is a no-op, not an error.
    assert!(
        !store_seam
            .cancel(tenant(), "nope")
            .await
            .expect("cancel nope")
    );
}

/// An in-memory `ConfigTreeStore` for the activator's pass test.
#[derive(Default)]
pub(super) struct FakeConfigTrees {
    states: Mutex<Vec<(TenantId, StoreId, crate::config_tree::ConfigTreeState)>>,
    /// When set, every `save` reports a lost race. That is the shape of a real failure the
    /// activator is built to survive — the row stays pending and the next pass retries — and it
    /// is the one a test can produce without a broken snapshot.
    refuse_saves: bool,
}

impl FakeConfigTrees {
    /// A tree store whose every write loses the race.
    pub(super) fn failing() -> Self {
        Self {
            states: Mutex::default(),
            refuse_saves: true,
        }
    }
}

impl ConfigTreeStore for FakeConfigTrees {
    async fn load(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<
        Option<crate::version::Versioned<crate::config_tree::ConfigTreeState>>,
        crate::config_tree::ConfigStoreError,
    > {
        Ok(self
            .states
            .lock()
            .expect("lock")
            .iter()
            .find(|(t, s, _)| *t == tenant && *s == store)
            .map(|(_, _, state)| {
                crate::version::Versioned::new(state.clone(), crate::version::Version::new("1"))
            }))
    }

    async fn save(
        &self,
        tenant: TenantId,
        store: StoreId,
        state: &crate::config_tree::ConfigTreeState,
        _expected: Option<&crate::version::Version>,
    ) -> Result<crate::version::UpdateOutcome, crate::config_tree::ConfigStoreError> {
        if self.refuse_saves {
            return Ok(crate::version::UpdateOutcome::VersionMismatch);
        }
        let mut states = self.states.lock().expect("lock");
        states.retain(|(t, s, _)| !(*t == tenant && *s == store));
        states.push((tenant, store, state.clone()));
        Ok(crate::version::UpdateOutcome::Updated(
            crate::version::Version::new("1"),
        ))
    }

    async fn record_store_seen(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        _held_version: Option<pos_proto::ids::ConfigVersionId>,
        _seen_at: pos_proto::time::Timestamp,
    ) -> Result<(), crate::config_tree::ConfigStoreError> {
        Ok(())
    }

    async fn record_store_heartbeat(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        _seen_at: pos_proto::time::Timestamp,
        _outbox_depth: Option<u64>,
        _lease_generation: Option<u64>,
        _print_agents: Option<Vec<crate::fleet::PrintAgentStanding>>,
    ) -> Result<(), crate::config_tree::ConfigStoreError> {
        Ok(())
    }
}

#[tokio::test]
async fn a_pass_applies_a_due_publish_to_the_config_tree_and_marks_it_applied() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::default();
    scheduled
        .schedule(&new_publish("due-1", 1_000))
        .await
        .expect("schedule");

    // Run one pass at a time past the effective instant.
    let applied = super::pass(&scheduled, &config_trees, &FakeReleases::default(), 5_000)
        .await
        .expect("pass");
    assert_eq!(applied, 1);

    // The config tree now carries the `inventory` key on the Store layer (index 2).
    let state = config_trees
        .load(tenant(), store())
        .await
        .expect("load")
        .expect("a tree was saved");
    assert!(
        state.record.layers[2]
            .as_object()
            .is_some_and(|map| map.contains_key("inventory")),
        "the scheduled inventory node was published onto the Store layer"
    );

    // The row is now applied and out of the due set, so a second pass is a no-op.
    assert!(scheduled.due_stores(5_000).await.expect("due").is_empty());
    assert_eq!(
        super::pass(&scheduled, &config_trees, &FakeReleases::default(), 5_000)
            .await
            .expect("second pass"),
        0
    );
}

/// A scheduled channel list is composed with the store's QR ordering switch when it comes due,
/// as an immediate publish of it is (ADR-0160 decision 5).
#[tokio::test]
async fn a_scheduled_channel_list_follows_the_store_s_qr_switch() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::default();
    scheduled
        .schedule(&NewScheduledPublish {
            node_key: "channels".to_owned(),
            node_value: serde_json::json!({
                "enabled": ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_QR"],
            }),
            ..new_publish("channels-1", 1_000)
        })
        .await
        .expect("schedule");

    let applied = super::pass(&scheduled, &config_trees, &FakeReleases::default(), 5_000)
        .await
        .expect("pass");
    assert_eq!(applied, 1);

    let state = config_trees
        .load(tenant(), store())
        .await
        .expect("load")
        .expect("a tree was saved")
        .record;
    // The store never turned QR ordering on, so the list it runs leaves QR out, and
    // `qr.enabled` says so too.
    assert_eq!(
        state.layers[2]["channels"]["enabled"],
        serde_json::json!(["SALES_CHANNEL_DINE_IN"])
    );
    assert_eq!(
        state.layers[2]["qr"],
        serde_json::json!({ "enabled": false })
    );
    assert_eq!(
        state.history.last().map(|version| version.nodes.clone()),
        Some(vec!["channels".to_owned(), "qr".to_owned()]),
        "the version names every node it set"
    );
}

/// A release pair, for the ordering tests. Same instant for every node, which is the case that
/// makes ordering load-bearing: `due` sorts by effective time and a release gives them all one.
fn release_row(node: &str, release: Option<&str>, store_seed: u128) -> ScheduledPublish {
    ScheduledPublish {
        id: format!("{}-{node}", release.unwrap_or("solo")),
        tenant_id: tenant(),
        store_id: StoreId::new(Ulid::from_u128(store_seed)),
        node_key: node.to_owned(),
        node_value: serde_json::json!({}),
        effective_at_ms: 1_000,
        status: ScheduledPublishStatus::Pending,
        created_at_ms: 0,
        applied_version_id: None,
        release_id: release.map(str::to_owned),
        failure: None,
        resolved_timezone: None,
    }
}

#[test]
fn a_pass_applies_a_release_tax_before_its_menu() {
    // The failure: `due` sorts by effective time, a release gives every pair the same instant,
    // and the menu therefore lands whenever it happened to be typed — against last year's tax
    // table until the next write.
    let due = vec![
        release_row("menu", Some("tet"), 2),
        release_row("tax", Some("tet"), 2),
    ];
    let ordered = super::in_dependency_order(due);
    let nodes: Vec<&str> = ordered.iter().map(|row| row.node_key.as_str()).collect();
    assert_eq!(nodes, vec!["tax", "menu"]);
}

#[test]
fn a_group_naming_one_node_twice_keeps_both_rows() {
    // Not a shape the schedule route can produce — a release writes one row per (node, store) —
    // but the ordering must not be the thing that loses a row if one ever arrives.
    let due = vec![
        release_row("tax", Some("tet"), 2),
        ScheduledPublish {
            id: "tet-tax-again".to_owned(),
            ..release_row("tax", Some("tet"), 2)
        },
    ];
    let ordered = super::in_dependency_order(due);
    let ids: Vec<&str> = ordered.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, vec!["tet-tax", "tet-tax-again"]);
}

#[test]
fn the_prerequisite_is_per_store_not_per_release() {
    // Ginza's menu waits on Ginza's tax, not on Hanoi's: the prerequisite is a fact about one
    // store's config tree. Grouping by release alone would let one store's tax satisfy another
    // store's menu and publish a menu against a table that shop does not hold.
    let due = vec![
        release_row("menu", Some("tet"), 2),
        release_row("tax", Some("tet"), 3),
    ];
    let ordered = super::in_dependency_order(due);
    assert_eq!(ordered.len(), 2, "no pair is dropped");
    // Neither store carries both, so neither is held back — each applies on its own terms.
    for row in &ordered {
        assert_eq!(row.release_id.as_deref(), Some("tet"));
    }
}

#[test]
fn a_standalone_schedule_keeps_the_order_the_store_gave_it() {
    // ADR-0077's per-store schedule is one node at a time and has nothing to order against;
    // reordering it would be a behaviour change this slice has no reason to make.
    let due = vec![
        release_row("menu", None, 2),
        release_row("inventory", None, 2),
    ];
    let ordered = super::in_dependency_order(due);
    let nodes: Vec<&str> = ordered.iter().map(|row| row.node_key.as_str()).collect();
    assert_eq!(nodes, vec!["menu", "inventory"]);
}

#[tokio::test]
async fn a_publish_that_cannot_apply_records_why_on_its_own_row() {
    // A failure only the server log can see is a release that reports itself as still trying.
    // The row stays pending — the activator retries — but it now says what went wrong.
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::failing();
    scheduled
        .schedule(&new_publish("doomed-1", 1_000))
        .await
        .expect("schedule");

    let applied = super::pass(&scheduled, &config_trees, &FakeReleases::default(), 5_000)
        .await
        .expect("a pass whose writes all fail is not itself a failure");
    assert_eq!(applied, 0);

    let rows = scheduled
        .list_for_store(tenant(), store())
        .await
        .expect("list");
    let row = rows
        .first()
        .expect("the row is still pending, to be retried");
    assert_eq!(row.status, ScheduledPublishStatus::Pending);
    assert!(
        row.failure.is_some(),
        "the reason is on the row, where a release's report reads it"
    );
}

/// A pair belonging to a release: one node at one shop, which is the shape a release fans out to.
///
/// Each pair gets its own store, because that is what a release is — the same node at N shops —
/// and because two pairs naming one node at one store is a set a release cannot produce.
fn release_publish(
    id: &str,
    release: &str,
    store_seed: u128,
    effective_at_ms: i64,
) -> NewScheduledPublish {
    NewScheduledPublish {
        store_id: StoreId::new(Ulid::from_u128(store_seed)),
        release_id: Some(release.to_owned()),
        ..new_publish(id, effective_at_ms)
    }
}

#[tokio::test]
async fn a_release_reaches_applied_on_the_pass_that_lands_its_last_pair() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::default();
    let releases = FakeReleases::scheduled("tet", tenant());
    for (id, shop) in [("tet-ginza", 1_u128), ("tet-hanoi", 2)] {
        scheduled
            .schedule(&release_publish(id, "tet", shop, 1_000))
            .await
            .expect("schedule");
    }

    super::pass(&scheduled, &config_trees, &releases, 5_000)
        .await
        .expect("pass");

    assert_eq!(
        releases.status_of("tet"),
        Some(ReleaseStatus::Applied),
        "the roll-up is read after the writes, so a release settles in the same tick its last \
         pair lands rather than looking like it is still going until the next one"
    );
}

#[tokio::test]
async fn a_release_with_a_pair_still_waiting_is_applying_not_applied() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::default();
    let releases = FakeReleases::scheduled("tet", tenant());
    scheduled
        .schedule(&release_publish("tet-now", "tet", 1, 1_000))
        .await
        .expect("schedule the ripe pair");
    scheduled
        .schedule(&release_publish("tet-later", "tet", 2, 9_000))
        .await
        .expect("schedule the pair whose instant has not come");

    super::pass(&scheduled, &config_trees, &releases, 5_000)
        .await
        .expect("pass");

    // The distinction the state exists for: 360 writes are not instantaneous, and a console
    // showing `scheduled` while the activator is halfway through is lying to an operator who
    // may be watching a switchover (ADR-0125 §4).
    assert_eq!(releases.status_of("tet"), Some(ReleaseStatus::Applying));
}

#[tokio::test]
async fn a_release_whose_pair_was_cancelled_after_another_applied_is_partial() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::default();
    let releases = FakeReleases::scheduled("tet", tenant());
    scheduled
        .schedule(&release_publish("tet-ginza", "tet", 1, 1_000))
        .await
        .expect("schedule");
    scheduled
        .schedule(&release_publish("tet-hanoi", "tet", 2, 1_000))
        .await
        .expect("schedule");
    assert!(
        scheduled
            .cancel(tenant(), "tet-hanoi")
            .await
            .expect("cancel"),
        "one shop is pulled out before the release fires"
    );

    super::pass(&scheduled, &config_trees, &releases, 5_000)
        .await
        .expect("pass");

    // Not `applied`, which would hide the shop that did not take it, and not `failed`, which
    // would hide the one that did. At forty stores the operator needs the two that are missing.
    assert_eq!(releases.status_of("tet"), Some(ReleaseStatus::Partial));
}

#[tokio::test]
async fn a_failed_pair_keeps_its_release_going_rather_than_ending_it() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::failing();
    let releases = FakeReleases::scheduled("tet", tenant());
    scheduled
        .schedule(&release_publish("tet-a", "tet", 1, 1_000))
        .await
        .expect("schedule");

    super::pass(&scheduled, &config_trees, &releases, 5_000)
        .await
        .expect("pass");

    // A pair that could not apply stays pending and is retried, so the release is still
    // waiting — not `partial`. `partial` is terminal, and calling a retry terminal would tell
    // an operator to go and fix by hand something the next tick is about to do.
    assert_eq!(releases.status_of("tet"), Some(ReleaseStatus::Scheduled));
}

#[tokio::test]
async fn an_in_flight_release_with_no_pairs_keeps_the_state_it_was_given() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::default();
    let releases = FakeReleases::scheduled("tet", tenant());

    super::pass(&scheduled, &config_trees, &releases, 5_000)
        .await
        .expect("pass");

    // An empty tally derives as `draft`, and writing that back would un-schedule a release an
    // operator has already approved. The roll-up only moves a release forward.
    assert_eq!(releases.status_of("tet"), Some(ReleaseStatus::Scheduled));
}

/// A release of several nodes lands at each of its shops in one pass, though the rows are read a shop at a
/// time.
#[tokio::test]
async fn a_pass_applies_every_store_that_is_due() {
    let scheduled = FakeScheduled::default();
    let config_trees = FakeConfigTrees::default();
    let shops = [11, 12, 13].map(|seed| StoreId::new(Ulid::from_u128(seed)));
    for (n, shop) in shops.into_iter().enumerate() {
        for (node, node_value) in [
            ("inventory", serde_json::json!({ "ingredients": [] })),
            (
                "channels",
                serde_json::json!({ "enabled": ["SALES_CHANNEL_DINE_IN"] }),
            ),
        ] {
            let publish = NewScheduledPublish {
                store_id: shop,
                node_key: node.to_owned(),
                node_value,
                release_id: Some("tet".to_owned()),
                ..new_publish(&format!("{node}-{n}"), 1_000)
            };
            scheduled.schedule(&publish).await.expect("schedule");
        }
    }
    let applied = super::pass(&scheduled, &config_trees, &FakeReleases::default(), 5_000).await;
    assert_eq!(applied, Ok(6));
    for shop in shops {
        let tree = config_trees.load(tenant(), shop).await.expect("load");
        let layer = &tree.expect("a tree was saved").record.layers[2];
        assert!(layer.get("inventory").is_some() && layer.get("channels").is_some());
    }
}
