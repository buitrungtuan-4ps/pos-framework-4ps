// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What staff have done with each guest's QR order, `qr_order_progress` (migration 0126,
//! [ADR-0317](../../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
//! decision 2).

use super::{block_on, prepared};
use store_postgres::{ProgressStepKind, ProgressStepRow};

const TENANT: &str = "tenant-qr-order-progress";
const STORE: &str = "01STORE000000000000000OP01";

fn step(order: &str, step: ProgressStepKind, at_ms: i64) -> ProgressStepRow {
    ProgressStepRow {
        tenant_id: TENANT.to_owned(),
        store_id: STORE.to_owned(),
        order_id: order.to_owned(),
        step,
        at_ms,
    }
}

/// A row starts only at an opening; each step keeps its first value; a fire on the table's order
/// after the join sends the guest's order; the sweep deletes by age.
#[test]
fn a_guest_order_is_followed_from_opening_to_the_kitchen() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        admin
            .execute(
                "DELETE FROM qr_order_progress WHERE tenant_id = $1",
                &[&TENANT],
            )
            .await
            .expect("clean");
        let guest = store.qr_guest();
        guest
            .apply_progress(&[
                step("GUEST", ProgressStepKind::Opened, 1_000),
                step("OTHER", ProgressStepKind::Confirmed, 1_000),
                step("TABLE", ProgressStepKind::Fired, 1_500),
                step("GUEST", ProgressStepKind::Confirmed, 2_000),
                step("GUEST", ProgressStepKind::Confirmed, 9_000),
                step("GUEST", ProgressStepKind::Joined("TABLE".to_owned()), 2_000),
            ])
            .await
            .expect("apply");
        assert!(
            guest
                .progress(TENANT, STORE, "OTHER")
                .await
                .expect("read")
                .is_none()
        );
        let row = guest
            .progress(TENANT, STORE, "GUEST")
            .await
            .expect("read")
            .expect("a row");
        assert_eq!(row.confirmed_ms, Some(2_000), "the first confirmation");
        assert_eq!(
            row.sent_ms, None,
            "the table's fire before the join does not send it"
        );
        assert_eq!(row.joined_order_id.as_deref(), Some("TABLE"));
        guest
            .apply_progress(&[step("TABLE", ProgressStepKind::Fired, 3_000)])
            .await
            .expect("apply");
        let row = guest
            .progress(TENANT, STORE, "GUEST")
            .await
            .expect("read")
            .expect("a row");
        assert_eq!((row.sent_ms, row.updated_ms), (Some(3_000), 9_000));
        guest
            .apply_progress(&[step(
                "GUEST",
                ProgressStepKind::Refused("R1".to_owned()),
                9_500,
            )])
            .await
            .expect("apply");
        let row = guest
            .progress(TENANT, STORE, "GUEST")
            .await
            .expect("read")
            .expect("a row");
        assert_eq!(row.refused_reason.as_deref(), Some("R1"));
        assert_eq!(guest.prune_progress(9_000).await.expect("prune"), 0);
        assert_eq!(guest.prune_progress(10_000).await.expect("prune"), 1);
    });
}
