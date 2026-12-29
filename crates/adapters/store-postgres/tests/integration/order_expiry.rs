// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A queued order is handed to its store or expires, never both (ADR-0348 decisions 2,
//! 3 and 5; ADR-0377 decisions 3 and 6).

use store_postgres::{ORDER_EXPIRED, OrderQueueRow, PostgresOrderQueue};

use super::{block_on, prepared};

const TENANT: &str = "TENANT000000000000000000AA";
const SHOP: &str = "STORE0000000000000000000AA";
const QR: &str = "SALES_CHANNEL_QR";

async fn send(
    queue: &PostgresOrderQueue,
    reference: &str,
    queued: &str,
    after: Option<u32>,
) -> OrderQueueRow {
    let payload = serde_json::json!({ "reference": reference });
    queue
        .enqueue(TENANT, SHOP, QR, reference, queued, &payload, after)
        .await
        .expect("enqueue")
}

async fn standing(queue: &PostgresOrderQueue, reference: &str) -> OrderQueueRow {
    queue
        .outcome(TENANT, SHOP, QR, reference)
        .await
        .expect("read")
        .expect("queued")
}

fn expired(row: &OrderQueueRow) -> bool {
    row.outcome
        .as_ref()
        .and_then(|outcome| outcome.get("status"))
        .is_some_and(|status| status == ORDER_EXPIRED)
}

/// Makes a row's time have passed.
async fn age(admin: &tokio_postgres::Client, reference: &str) {
    admin
        .execute(
            "UPDATE order_queue SET expires_at = now() - interval '1 second' \
             WHERE external_reference = $1",
            &[&reference],
        )
        .await
        .expect("age");
}

#[test]
fn an_overdue_order_expires_and_a_handed_one_never_does() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let queue = store.order_queue();
        send(&queue, "handed", "QUEUED00000000000000000001", Some(60)).await;
        send(&queue, "waits", "QUEUED00000000000000000002", None).await;
        let pulled = queue.pull_pending(TENANT, SHOP, 10).await.expect("pull");
        assert_eq!(pulled.len(), 2, "both are in time");

        send(&queue, "read", "QUEUED00000000000000000003", Some(60)).await;
        send(&queue, "pulled", "QUEUED00000000000000000004", Some(60)).await;
        for reference in ["handed", "read", "pulled"] {
            age(&admin, reference).await;
        }
        assert!(expired(&standing(&queue, "read").await), "by a read");
        let pulled = queue.pull_pending(TENANT, SHOP, 10).await.expect("pull");
        let late: Vec<_> = pulled.iter().map(|row| row.late).collect();
        assert_eq!(late, [true, false], "handed before, and overdue since");
        let again: Vec<_> = pulled
            .into_iter()
            .filter_map(|row| row.payload.get("reference").cloned())
            .collect();
        assert_eq!(again, ["handed", "waits"], "never the overdue one");
        assert!(expired(&standing(&queue, "pulled").await), "by a pull");
        assert_eq!(standing(&queue, "handed").await.status, "pending");

        // Sent again, it is a new order under the same reference; the handed one is not touched.
        let row = send(&queue, "read", "QUEUED00000000000000000005", Some(60)).await;
        assert_eq!((row.status.as_str(), row.outcome), ("pending", None));
        send(&queue, "handed", "QUEUED00000000000000000006", Some(60)).await;
        let last = queue.pull_pending(TENANT, SHOP, 10).await.expect("pull");
        assert_eq!(last.len(), 3);

        // The store looked, holds no such order, and says so: the guest may send it again.
        let refusal =
            serde_json::json!({ "outcome": "rejected", "status": ORDER_EXPIRED, "message": "" });
        assert!(
            queue
                .record_outcome(TENANT, SHOP, "QUEUED00000000000000000001", &refusal)
                .await
                .expect("report")
        );
        let row = send(&queue, "handed", "QUEUED00000000000000000007", Some(60)).await;
        assert_eq!(row.status, "pending");
    });
}

/// The job expires what nobody reads, and only what is overdue and was never handed over. For a vendor or a
/// partner that is final: the same reference sent again is the same refusal.
#[test]
fn the_job_expires_what_nobody_reads_and_a_vendors_order_stays_expired() {
    const DELIVERY: &str = "SALES_CHANNEL_DELIVERY";
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let queue = store.order_queue();
        let offer = |reference: &'static str, queued: &'static str| {
            let queue = queue.clone();
            async move {
                let payload = serde_json::json!({ "reference": reference });
                queue
                    .enqueue(
                        TENANT,
                        SHOP,
                        DELIVERY,
                        reference,
                        queued,
                        &payload,
                        Some(600),
                    )
                    .await
                    .expect("enqueue")
            }
        };
        offer("handed", "QUEUED00000000000000000001").await;
        queue.pull_pending(TENANT, SHOP, 10).await.expect("pull");
        offer("one", "QUEUED00000000000000000002").await;
        offer("two", "QUEUED00000000000000000003").await;
        offer("in time", "QUEUED00000000000000000004").await;
        for reference in ["handed", "one", "two"] {
            age(&admin, reference).await;
        }

        assert_eq!(queue.expire_overdue(1).await.expect("a page"), 1);
        assert_eq!(queue.expire_overdue(10).await.expect("the rest"), 1);
        assert_eq!(queue.expire_overdue(10).await.expect("nothing left"), 0);
        for (reference, over) in [
            ("handed", false),
            ("one", true),
            ("two", true),
            ("in time", false),
        ] {
            let row = queue
                .outcome(TENANT, SHOP, DELIVERY, reference)
                .await
                .expect("read")
                .expect("queued");
            assert_eq!(expired(&row), over, "{reference}");
        }
        assert_eq!(content(&admin, "one").await, serde_json::json!({}));

        let again = offer("one", "QUEUED00000000000000000005").await;
        assert!(expired(&again), "{again:?}");
        let pulled = queue.pull_pending(TENANT, SHOP, 10).await.expect("pull");
        assert_eq!(pulled.len(), 2, "the handed one and the one in time");
    });
}

/// Whoever refuses a vendor's order, its vendor is due an answer until it is told, and a partner's is due
/// none (ADR-0377 decision 4).
#[test]
fn every_refusal_of_a_vendors_order_is_due_until_it_is_told() {
    const DELIVERY: &str = "SALES_CHANNEL_DELIVERY";
    const VENDOR: &str = "VENDOR00000000000000000AA";
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let queue = store.order_queue();
        let offers = [
            ("read", "QUEUED00000000000000000001", Some(VENDOR)),
            ("job", "QUEUED00000000000000000002", Some(VENDOR)),
            ("refused", "QUEUED00000000000000000003", Some(VENDOR)),
            ("taken", "QUEUED00000000000000000004", Some(VENDOR)),
            ("partner", "QUEUED00000000000000000005", None),
        ];
        for (reference, queued, vendor) in offers {
            let payload = serde_json::json!({ "vendor_id": vendor });
            queue
                .enqueue(
                    TENANT,
                    SHOP,
                    DELIVERY,
                    reference,
                    queued,
                    &payload,
                    Some(600),
                )
                .await
                .expect("enqueue");
        }
        let refused = serde_json::json!({ "outcome": "rejected", "status": "not_found" });
        let taken = serde_json::json!({ "outcome": "accepted" });
        for (queued, outcome) in [(offers[2].1, &refused), (offers[3].1, &taken)] {
            queue
                .record_outcome(TENANT, SHOP, queued, outcome)
                .await
                .expect("report");
        }
        for reference in ["read", "job", "partner"] {
            age(&admin, reference).await;
        }
        queue
            .outcome(TENANT, SHOP, DELIVERY, "read")
            .await
            .expect("read");
        assert_eq!(queue.expire_overdue(10).await.expect("expire"), 2);

        let due = || async {
            let rows = queue.refusals_due(600, 10).await.expect("due");
            let mut rows: Vec<_> = rows
                .into_iter()
                .map(|row| {
                    assert_eq!(row.vendor_id, VENDOR);
                    (row.external_reference, row.expired)
                })
                .collect();
            rows.sort();
            rows
        };
        let named = |reference: &str, expired| (reference.to_owned(), expired);
        assert_eq!(
            due().await,
            [
                named("job", true),
                named("read", true),
                named("refused", false)
            ]
        );
        queue.refusal_told(TENANT, offers[0].1).await.expect("told");
        assert_eq!(due().await, [named("job", true), named("refused", false)]);
        admin
            .batch_execute(
                "UPDATE order_queue SET refusal_due_at = now() - interval '11 minutes' \
                 WHERE refusal_due_at IS NOT NULL",
            )
            .await
            .expect("age");
        assert_eq!(due().await, [], "past the ten minutes nobody tries again");

        // What HQ is told: the three that expired, the partner's among them, and the two never told.
        let now: i64 = admin
            .query_one("SELECT (extract(epoch FROM now()) * 1000)::bigint", &[])
            .await
            .expect("the time")
            .get(0);
        let counts = async |since: i64| {
            let rows = queue.expired_since(since, 600).await.expect("counts");
            let count = |row: &store_postgres::ExpiredOrdersRow| (row.expired, row.untold);
            rows.iter().map(count).collect::<Vec<_>>()
        };
        assert_eq!(counts(now - 3_600_000).await, [(3, 2)]);
        assert_eq!(
            counts(now + 60_000).await,
            [],
            "a day later nothing is left to say"
        );
        let guest = send(&queue, "guest", "QUEUED00000000000000000009", Some(60)).await;
        assert_eq!(guest.status, "pending");
        age(&admin, "guest").await;
        assert!(expired(&standing(&queue, "guest").await));
        assert_eq!(
            counts(now - 3_600_000).await,
            [(3, 2)],
            "a guest's is not counted"
        );
    });
}

/// A read that expires an order and a pull that hands it over at the same moment: one of them wins.
#[test]
fn an_order_is_expired_or_handed_over_never_both() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        for round in 0..40 {
            let reference = format!("race-{round}");
            let queue = store.order_queue();
            send(&queue, &reference, &format!("QUEUED{round:020}"), Some(60)).await;
            // Due within the round, so either may come first.
            admin
                .execute(
                    "UPDATE order_queue SET expires_at = clock_timestamp() + interval '2 ms' \
                     WHERE external_reference = $1",
                    &[&reference],
                )
                .await
                .expect("due");
            let reader = {
                let (queue, reference) = (store.order_queue(), reference.clone());
                tokio::spawn(async move {
                    for _ in 0..6 {
                        standing(&queue, &reference).await;
                    }
                })
            };
            let mut handed = false;
            for _ in 0..6 {
                handed |= queue
                    .pull_pending(TENANT, SHOP, 100)
                    .await
                    .expect("pull")
                    .iter()
                    .any(|row| {
                        row.payload
                            .get("reference")
                            .is_some_and(|sent| *sent == *reference)
                    });
            }
            reader.await.expect("reads");
            let row = standing(&queue, &reference).await;
            assert_ne!(handed, expired(&row), "round {round}: {row:?}");
        }
    });
}

/// What the queue holds of an order's content.
async fn content(admin: &tokio_postgres::Client, reference: &str) -> serde_json::Value {
    let row = admin
        .query_one(
            "SELECT payload::text FROM order_queue WHERE external_reference = $1",
            &[&reference],
        )
        .await
        .expect("the row");
    serde_json::from_str(row.get(0)).expect("json")
}

/// An order's content goes with its answer, the store's or an expiry's, and stays while it waits (ADR-0367
/// decision 1). Sent again after it expired, it brings its content again.
#[test]
fn an_answered_order_keeps_no_content() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let queue = store.order_queue();
        let nothing = serde_json::json!({});
        send(&queue, "taken", "QUEUED00000000000000000001", None).await;
        assert_ne!(content(&admin, "taken").await, nothing);
        let accepted = serde_json::json!({ "outcome": "accepted" });
        queue
            .record_outcome(TENANT, SHOP, "QUEUED00000000000000000001", &accepted)
            .await
            .expect("report");
        assert_eq!(content(&admin, "taken").await, nothing);

        for (reference, id) in [
            ("read", "QUEUED00000000000000000002"),
            ("pulled", "QUEUED00000000000000000003"),
        ] {
            send(&queue, reference, id, Some(60)).await;
            age(&admin, reference).await;
        }
        assert!(expired(&standing(&queue, "read").await));
        queue.pull_pending(TENANT, SHOP, 10).await.expect("pull");
        for reference in ["read", "pulled"] {
            assert_eq!(content(&admin, reference).await, nothing, "{reference}");
        }
        send(&queue, "read", "QUEUED00000000000000000004", Some(60)).await;
        assert_ne!(content(&admin, "read").await, nothing);
    });
}

/// The sweep takes every order queued before the cutoff, and notes against its store the ones still waiting,
/// but not one that expired unread (ADR-0367 decision 2).
#[test]
fn the_sweep_takes_old_orders_and_notes_the_ones_nobody_served() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let queue = store.order_queue();
        for (reference, id, expires) in [
            ("answered", "QUEUED00000000000000000001", None),
            ("waiting", "QUEUED00000000000000000002", None),
            ("overdue", "QUEUED00000000000000000003", Some(60)),
        ] {
            send(&queue, reference, id, expires).await;
        }
        age(&admin, "overdue").await;
        let accepted = serde_json::json!({ "outcome": "accepted" });
        queue
            .record_outcome(TENANT, SHOP, "QUEUED00000000000000000001", &accepted)
            .await
            .expect("report");
        admin
            .batch_execute("UPDATE order_queue SET created_at = now() - interval '91 days'")
            .await
            .expect("age them all");
        send(&queue, "recent", "QUEUED00000000000000000004", None).await;

        let now: i64 = admin
            .query_one("SELECT (extract(epoch FROM now()) * 1000)::bigint", &[])
            .await
            .expect("the time")
            .get(0);
        let pruned = queue.prune(now - 90 * 86_400_000).await.expect("prune");
        assert_eq!((pruned.answered, pruned.unserved), (2, 1));
        assert_eq!(pruned.unserved_ids, ["QUEUED00000000000000000002"]);
        let noted = queue.unserved_since(now - 60_000).await.expect("noted");
        let noted: Vec<_> = noted
            .iter()
            .map(|row| (row.store_id.as_str(), row.orders))
            .collect();
        assert_eq!(noted, [(SHOP, 1)]);
        let left = queue.pull_pending(TENANT, SHOP, 10).await.expect("pull");
        assert_eq!(left.len(), 1, "the recent one waits on");
    });
}
