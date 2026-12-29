// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The webhook-endpoint store (ADR-0032): registration facts, the admin CRUD's
//! tenant-scoped listing, and the delivery task's fleet-wide enabled load.

use super::{block_on, prepared};
use pos_contract_tests::fixtures;
use pos_ports::event_store::LogPosition;
use pos_ports::{EventStore, Transactional, TxContext};
use pos_proto::StoreId;
use pos_proto::ids::EventId;
use pos_proto::ulid::Ulid;
use store_postgres::PostgresWebhooks;

// Obviously-fake, ULID-shaped identifiers for the fixture endpoints — never real key material.
const TENANT_A: &str = "TENANT000000000000000000AA";
const TENANT_B: &str = "TENANT000000000000000000BB";
const STORE_1: &str = "STORE0000000000000000000A1";
const STORE_2: &str = "STORE0000000000000000000B1";
const HOOK_A1: &str = "WEBHOOK00000000000000000A1";
const HOOK_A2: &str = "WEBHOOK00000000000000000A2";
const HOOK_B1: &str = "WEBHOOK00000000000000000B1";

/// Registers two endpoints for tenant A and one for tenant B — the fixture both cases start from.
async fn seed(hooks: &PostgresWebhooks) {
    hooks
        .create(
            HOOK_A1,
            TENANT_A,
            STORE_1,
            "https://a.example/hook1",
            "secret-a1",
            &[],
            None,
        )
        .await
        .expect("register A's first endpoint");
    hooks
        .create(
            HOOK_A2,
            TENANT_A,
            STORE_1,
            "https://a.example/hook2",
            "secret-a2",
            &[],
            None,
        )
        .await
        .expect("register A's second endpoint");
    hooks
        .create(
            HOOK_B1,
            TENANT_B,
            STORE_2,
            "https://b.example/hook",
            "secret-b1",
            &[
                "billing.payment.captured".to_owned(),
                "sales.order.opened".to_owned(),
            ],
            None,
        )
        .await
        .expect("register B's endpoint");
}

/// The tenant-scoped listing hides the secret and isolates by tenant; the fleet-wide enabled
/// load carries the secret; and a successful delivery advances the cursor.
#[test]
fn list_is_tenant_scoped_and_enabled_load_carries_the_secret() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let hooks = store.webhooks();
        seed(&hooks).await;

        // A sees its two, B sees its one, and the summary row has no secret field at all.
        let listed_a = hooks.list(TENANT_A).await.expect("list A");
        assert_eq!(listed_a.len(), 2, "tenant A sees its two endpoints");
        let mut a_ids: Vec<&str> = listed_a.iter().map(|row| row.id.as_str()).collect();
        a_ids.sort_unstable();
        assert_eq!(a_ids, vec![HOOK_A1, HOOK_A2]);
        assert!(
            listed_a
                .iter()
                .all(|row| row.cursor.is_none() && !row.disabled),
            "freshly-registered endpoints have no cursor and are enabled"
        );

        let listed_b = hooks.list(TENANT_B).await.expect("list B");
        assert_eq!(listed_b.len(), 1, "tenant B sees only its own endpoint");
        assert_eq!(
            listed_b.first().expect("one row").store_id,
            STORE_2,
            "and it is the store B registered against"
        );

        // The fleet-wide enabled load is what the delivery task uses: all three, each in full,
        // including the signing secret it must sign with. It is NOT tenant-scoped.
        let enabled = hooks.fetch_enabled().await.expect("fetch enabled");
        assert_eq!(enabled.len(), 3, "all three endpoints are enabled at first");
        let a1 = enabled
            .iter()
            .find(|row| row.id == HOOK_A1)
            .expect("A's first endpoint is in the enabled load");
        assert_eq!(a1.tenant_id, TENANT_A);
        assert_eq!(a1.secret, "secret-a1", "the secret is loaded for signing");
        assert!(a1.cursor.is_none(), "no cursor until the first delivery");
        assert!(a1.event_types.is_empty(), "no filter: every event");
        let b1 = enabled
            .iter()
            .find(|row| row.id == HOOK_B1)
            .expect("B's endpoint is in the enabled load");
        assert_eq!(
            b1.event_types,
            ["billing.payment.captured", "sales.order.opened"],
            "the event types it is sent are kept, in order (migration 0097)"
        );
        assert_eq!(
            listed_b.first().expect("one row").event_types,
            b1.event_types
        );

        // A successful delivery advances the cursor; the next enabled load reflects it.
        let delivered = LogPosition {
            position: 41,
            event_id: EventId::new(Ulid::from_u128(0x41)),
        };
        hooks
            .advance_cursor(HOOK_A1, delivered)
            .await
            .expect("advance A1's cursor");
        let enabled = hooks.fetch_enabled().await.expect("re-fetch enabled");
        let a1 = enabled
            .iter()
            .find(|row| row.id == HOOK_A1)
            .expect("still enabled");
        assert_eq!(
            a1.cursor,
            Some(delivered),
            "the cursor advanced to where the last delivered event stands"
        );
        let listed = hooks.list(TENANT_A).await.expect("list A");
        let a1 = listed.iter().find(|row| row.id == HOOK_A1).expect("listed");
        assert_eq!(a1.cursor, Some(delivered.event_id.to_string()));
    });
}

/// Disabling drops an endpoint from the enabled load but keeps it listed as disabled; delete is
/// tenant-scoped and a second delete of the same id removes nothing.
#[test]
fn disable_suppresses_and_delete_is_tenant_scoped() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let hooks = store.webhooks();
        seed(&hooks).await;

        // Disabling an endpoint (the breaker's 24-hour auto-disable) drops it from the enabled
        // load but keeps it in the tenant's listing, marked disabled.
        hooks
            .mark_disabled(HOOK_A2, true)
            .await
            .expect("disable A2");
        let enabled = hooks.fetch_enabled().await.expect("enabled after disable");
        assert_eq!(
            enabled.len(),
            2,
            "the disabled endpoint is not delivered to"
        );
        assert!(
            enabled.iter().all(|row| row.id != HOOK_A2),
            "A2 specifically is gone from the enabled load"
        );
        let listed_a = hooks.list(TENANT_A).await.expect("re-list A");
        let a2 = listed_a
            .iter()
            .find(|row| row.id == HOOK_A2)
            .expect("A2 still appears in the listing");
        assert!(a2.disabled, "and it reads disabled");

        // Delete is tenant-scoped: B cannot delete A's endpoint, A can, and a second delete of
        // the same id removes nothing.
        assert!(
            !hooks
                .remove(TENANT_B, HOOK_A1)
                .await
                .expect("B's delete of A's id"),
            "a tenant cannot delete another tenant's endpoint"
        );
        assert!(
            hooks
                .remove(TENANT_A, HOOK_A1)
                .await
                .expect("A deletes its own endpoint"),
            "the owning tenant removes its endpoint"
        );
        assert!(
            !hooks
                .remove(TENANT_A, HOOK_A1)
                .await
                .expect("second delete"),
            "deleting an already-removed endpoint removes nothing"
        );
        assert_eq!(
            hooks
                .list(TENANT_A)
                .await
                .expect("list A after delete")
                .len(),
            1,
            "one of A's two endpoints remains"
        );
    });
}

/// Where a store's log ends is the last event that arrived, whatever its id and whatever another
/// store's log holds; an endpoint registered there is loaded there, and is sent only what follows.
#[test]
fn an_endpoint_registered_at_the_end_of_the_log_reads_only_what_follows() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let hooks = store.webhooks();
        let here = StoreId::new(Ulid::from_u128(0x9061));
        let elsewhere = StoreId::new(Ulid::from_u128(0x9062));
        assert_eq!(
            hooks.last_event(&here.to_string()).await.expect("empty"),
            None
        );
        let past = [7, 9, 8].map(|seed| fixtures::activation(here, seed));
        let mut tx = store.begin().await.expect("begin");
        store.append(&mut tx, &past).await.expect("append");
        store
            .append(&mut tx, &[fixtures::activation(elsewhere, 30)])
            .await
            .expect("append elsewhere");
        tx.commit().await.expect("commit");

        let end = hooks
            .last_event(&here.to_string())
            .await
            .expect("read the end")
            .expect("an event");
        assert_eq!(end.event_id, past[2].event_id);
        hooks
            .create(
                HOOK_A1,
                TENANT_A,
                &here.to_string(),
                "https://a.example/hook1",
                "secret-a1",
                &[],
                Some(end),
            )
            .await
            .expect("register at the end");
        let loaded = hooks.fetch_enabled().await.expect("load");
        assert_eq!(loaded[0].cursor, Some(end));

        let next = fixtures::activation(here, 1);
        let mut tx = store.begin().await.expect("begin");
        store
            .append(&mut tx, core::slice::from_ref(&next))
            .await
            .expect("append the next");
        tx.commit().await.expect("commit");
        let page = store
            .read_committed(
                here,
                loaded[0].cursor,
                core::num::NonZeroU32::new(10).expect("ten"),
            )
            .await
            .expect("read on");
        let sent: Vec<_> = page.iter().map(|event| event.envelope.event_id).collect();
        assert_eq!(sent, [next.event_id]);
    });
}
