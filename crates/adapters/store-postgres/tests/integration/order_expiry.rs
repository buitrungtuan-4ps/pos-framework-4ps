// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A queued order is handed to its store or expires, never both (migration 0133, ADR-0348 decisions 2,
//! 3 and 5).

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
