// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rows behind event retention (ADR-0308): partitions kept ahead, a month read out and taken
//! out of the log, the policy rows, the ledger and the receipt floor it keeps.

use super::{append_dated, block_on, prepared};
use pos_ports::{EventStore, Transactional, TxContext};
use pos_proto::envelope::{EventTypeRef, RawPayload};
use pos_proto::events::EventType;
use pos_proto::{BusinessDate, ErrorStatus, StoreId, Ulid};
use store_postgres::{
    ArchiveMonth, ArchiveRunRow, MonthTable, PartitionEnsured, PartitionState, RetentionPolicyRow,
};

fn month(year: u16, month: u8) -> ArchiveMonth {
    ArchiveMonth::new(year, month).expect("a month")
}

/// A month with nothing in the default partition gets its partition once; a month whose rows
/// already sit in the default partition is left there, because PostgreSQL would refuse the move.
#[test]
fn a_partition_is_made_ahead_unless_the_default_already_holds_the_month() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let store_id = StoreId::new(Ulid::from_u128(0xA1));
        admin
            .batch_execute(
                "DROP TABLE IF EXISTS events_p_2031_01; DROP TABLE IF EXISTS events_p_2031_02",
            )
            .await
            .expect("a clean slate");

        let january = month(2031, 1);
        assert_eq!(
            store
                .ensure_month_partition(january, 5_000)
                .await
                .expect("ensure"),
            PartitionEnsured::Created
        );
        assert_eq!(
            store
                .ensure_month_partition(january, 5_000)
                .await
                .expect("ensure"),
            PartitionEnsured::Present,
            "a second call is a no-op"
        );
        assert_eq!(
            store.month_partition_state(january).await.expect("state"),
            PartitionState::Attached
        );

        append_dated(&store, store_id, 1, 2031, 2, 3).await;
        assert!(
            store
                .default_holds_month(month(2031, 2))
                .await
                .expect("read")
        );
        assert_eq!(
            store
                .ensure_month_partition(month(2031, 2), 5_000)
                .await
                .expect("ensure"),
            PartitionEnsured::DefaultHoldsRows,
            "a month already in the default partition stays there"
        );
        assert_eq!(
            store.oldest_business_date().await.expect("read"),
            Some("2031-02-03".to_owned())
        );
        admin
            .batch_execute("DROP TABLE events_p_2031_01")
            .await
            .expect("tidy up");
    });
}

/// Making a partition gives up its place in the queue for the log's lock rather than hold every append behind
/// a long read, and the next run makes it.
#[test]
fn a_partition_does_not_wait_behind_a_long_read() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let march = month(2031, 3);
        admin
            .batch_execute("DROP TABLE IF EXISTS events_p_2031_03; BEGIN; SELECT 1 FROM events")
            .await
            .expect("a long read");
        let made = store.ensure_month_partition(march, 200);
        let made = tokio::time::timeout(std::time::Duration::from_secs(10), made)
            .await
            .expect("it gives up its wait");
        assert_eq!(
            made.map_err(|error| error.status()),
            Err(ErrorStatus::Unavailable)
        );
        admin.batch_execute("COMMIT").await.expect("the read ends");
        assert_eq!(
            store
                .ensure_month_partition(march, 200)
                .await
                .expect("ensure"),
            PartitionEnsured::Created
        );
        admin
            .batch_execute("DROP TABLE events_p_2031_03")
            .await
            .expect("tidy up");
    });
}

/// The reports have counted every event there is, and the next thousand.
async fn count_everything(admin: &tokio_postgres::Client) {
    admin
        .batch_execute(
            "INSERT INTO rollup_heads (tenant_id, store_id, cursor_position, cursor_event_id, head) \
             SELECT tenant_id, store_id, last_position + 1000, '', '{}' FROM store_log_heads",
        )
        .await
        .expect("move every cursor");
}

/// A detached month is read out by store in event order, can be dropped only once detached, and
/// late events for it land in the default partition, from which exactly the exported keys go.
#[test]
fn a_month_is_detached_read_out_and_dropped_and_late_rows_leave_by_exact_key() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let store_id = StoreId::new(Ulid::from_u128(0xA2));
        let other = StoreId::new(Ulid::from_u128(0xA3));
        let april = month(2031, 4);
        admin
            .batch_execute("DROP TABLE IF EXISTS events_p_2031_04")
            .await
            .expect("a clean slate");
        store
            .ensure_month_partition(april, 5_000)
            .await
            .expect("ensure");
        let first = append_dated(&store, store_id, 30, 2031, 4, 1).await;
        let second = append_dated(&store, store_id, 20, 2031, 4, 30).await;
        append_dated(&store, other, 10, 2031, 4, 15).await;

        let refused = store.drop_detached_partition(april).await;
        assert_eq!(
            refused.map_err(|error| error.status()),
            Err(ErrorStatus::FailedPrecondition),
            "an attached partition is never dropped"
        );

        let detach = async || store.detach_month_partition(april, 5_000).await;
        assert!(!detach().await.expect("asks"), "its events are to count");
        count_everything(&admin).await;
        assert!(detach().await.expect("detach"));
        assert_eq!(
            store.month_partition_state(april).await.expect("state"),
            PartitionState::Detached
        );
        assert!(
            store
                .detached_months()
                .await
                .expect("list")
                .contains(&april),
            "a detached month is found again by the next run"
        );
        assert_eq!(
            store
                .month_row_count(MonthTable::Partition(april))
                .await
                .expect("count"),
            3,
            "every store's rows of the month"
        );
        let page = store
            .month_events_page(
                MonthTable::Partition(april),
                &store_id.to_string(),
                None,
                10,
            )
            .await
            .expect("read the month");
        let mut expected = vec![first.clone(), second.clone()];
        expected.sort();
        assert_eq!(
            page.iter()
                .map(|event| event.event_id.clone())
                .collect::<Vec<_>>(),
            expected,
            "one store's events, in event order, from the detached table"
        );
        let next = store
            .month_events_page(
                MonthTable::Partition(april),
                &store_id.to_string(),
                page.first().map(|event| event.event_id.as_str()),
                10,
            )
            .await
            .expect("read on");
        assert_eq!(next.len(), 1, "a page continues after the cursor");

        // A late event for the detached month lands in the default partition.
        let late = append_dated(&store, store_id, 40, 2031, 4, 2).await;
        assert!(store.default_holds_month(april).await.expect("read"));
        store.drop_detached_partition(april).await.expect("drop");
        assert_eq!(
            store.month_partition_state(april).await.expect("state"),
            PartitionState::Absent
        );

        let in_default = store
            .month_events_page(MonthTable::Default(april), &store_id.to_string(), None, 10)
            .await
            .expect("read the default partition");
        assert_eq!(in_default.len(), 1);
        let removed = store
            .delete_archived_from_default(
                april,
                &[
                    ("2031-04-02".to_owned(), late.clone()),
                    ("2031-04-02".to_owned(), "not-exported".to_owned()),
                ],
            )
            .await
            .expect("delete");
        assert_eq!(removed, 1, "exactly the keys given, nothing else");
        assert!(!store.default_holds_month(april).await.expect("read"));
    });
}

/// A policy row per scope, replaced in place, and refused outside the bounds.
#[test]
fn a_policy_row_is_one_per_scope_and_bounded() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let row =
            |tenant: Option<&str>, country: Option<&str>, hot: Option<i32>| RetentionPolicyRow {
                tenant_id: tenant.map(str::to_owned),
                country_code: country.map(str::to_owned),
                hot_months: hot,
                archive_keep_months: None,
                updated_time_ms: 1,
                updated_by: "operator".to_owned(),
            };
        store
            .put_retention_policy(&row(None, None, Some(24)))
            .await
            .expect("cell");
        store
            .put_retention_policy(&row(None, Some("VN"), Some(36)))
            .await
            .expect("country");
        store
            .put_retention_policy(&row(Some("tenant-a"), Some("VN"), None))
            .await
            .expect("tenant in a country");
        store
            .put_retention_policy(&row(None, None, Some(12)))
            .await
            .expect("replace the cell");
        let rows = store.retention_policies().await.expect("list");
        assert_eq!(rows.len(), 3, "one row per scope");
        assert_eq!(
            rows.first().and_then(|row| row.hot_months),
            Some(12),
            "the cell's row was replaced"
        );

        let refused = store
            .put_retention_policy(&row(None, Some("JP"), Some(0)))
            .await;
        assert_eq!(
            refused.map_err(|error| error.status()),
            Err(ErrorStatus::InvalidArgument)
        );
        let refused = store
            .put_retention_policy(&row(None, Some("vn"), Some(1)))
            .await;
        assert_eq!(
            refused.map_err(|error| error.status()),
            Err(ErrorStatus::InvalidArgument),
            "a country is two capital letters"
        );
    });
}

/// The ledger lists live runs, forgets a deleted one, and keeps the receipt floor after a month
/// has left the log; a hold is kept per month.
#[test]
fn the_ledger_keeps_the_receipt_floor_and_holds_are_per_month() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let store_id = StoreId::new(Ulid::from_u128(0xA4));
        let trees = store.config_trees();

        let mut settled = pos_contract_tests::fixtures::activation(store_id, 1);
        settled.event_type = EventTypeRef::from_known(EventType::BillingBillSettled);
        settled.data =
            RawPayload::encode(&serde_json::json!({ "receipt_number": 7 })).expect("encode");
        settled.business_date = BusinessDate::from_ymd(2031, 6, 1).expect("date");
        let mut tx = store.begin().await.expect("begin");
        store
            .append(&mut tx, core::slice::from_ref(&settled))
            .await
            .expect("append");
        tx.commit().await.expect("commit");

        let run = ArchiveRunRow {
            run_id: "run-1".to_owned(),
            tenant_id: "tenant-a".to_owned(),
            store_id: store_id.to_string(),
            month: month(2030, 1),
            events: 3,
            parts: 1,
            manifest_key: "events/v1/x/manifest.json".to_owned(),
            max_receipt_number: Some(41),
            archived_time_ms: 5,
        };
        store.record_archive_run(&run).await.expect("record");
        store
            .record_archive_run(&run)
            .await
            .expect("a repeat is a no-op");
        assert_eq!(
            trees.highest_receipt_number(store_id).await.expect("read"),
            Some(41),
            "an archived month's receipt still sets the floor"
        );
        assert_eq!(store.live_archive_runs().await.expect("list"), vec![run]);
        store
            .mark_archive_run_deleted("run-1", 9)
            .await
            .expect("delete");
        assert!(store.live_archive_runs().await.expect("list").is_empty());
        assert_eq!(
            trees.highest_receipt_number(store_id).await.expect("read"),
            Some(41),
            "deleting the objects does not lower the floor"
        );

        assert_eq!(store.month_hold(month(2030, 1)).await.expect("read"), None);
        store
            .hold_month(month(2030, 1), "2031-01-31")
            .await
            .expect("hold");
        assert_eq!(
            store.month_hold(month(2030, 1)).await.expect("read"),
            Some("2031-01-31".to_owned())
        );
    });
}
