// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The e-invoice submissions and the feed's cursors (ADR-0241).

use super::{TENANT_A, TENANT_B, block_on, prepared};

use pos_ports::event_store::LogPosition;
use pos_proto::Ulid;
use pos_proto::ids::{EventId, StoreId, TenantId};
use store_postgres::{HeldVoidRow, OverdueStore, RecordOutcome, SubmissionRow};

const STORE: &str = "01J0000000000000000000STR1";

fn row(invoice: &str, next_attempt_ms: i64) -> SubmissionRow {
    SubmissionRow {
        tenant_id: TENANT_A.to_owned(),
        invoice_id: invoice.to_owned(),
        store_id: STORE.to_owned(),
        bill_id: "01J00000000000000000000BL1".to_owned(),
        invoice_number: format!("1C26MAA/{invoice}"),
        kind: "ORIGINAL".to_owned(),
        issued_on: "2026-11-25".to_owned(),
        total_minor: 165_000,
        currency: "VND".to_owned(),
        buyer_subject_id: None,
        connection_id: None,
        corrects_invoice_number: None,
        state: "PENDING".to_owned(),
        failed_attempts: 0,
        next_attempt_ms,
        authority_reference: None,
        refusal: None,
        recorded_at_ms: next_attempt_ms,
        updated_at_ms: next_attempt_ms,
    }
}

/// An invoice is recorded once; the due read and the outcome write move it through its states; the
/// list reads one tenant only; the cursor is per store.
#[test]
fn a_submission_is_recorded_once_and_moves_through_its_states() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        assert_eq!(
            submissions.record(&row("I1", 10)).await.expect("record"),
            RecordOutcome::New
        );
        assert_eq!(
            submissions.record(&row("I1", 99)).await.expect("record"),
            RecordOutcome::Known
        );
        assert_eq!(
            submissions.record(&row("I2", 20)).await.expect("record"),
            RecordOutcome::New
        );
        let due = submissions.due(15, 10).await.expect("due");
        assert_eq!(
            due.iter()
                .map(|row| row.invoice_id.as_str())
                .collect::<Vec<_>>(),
            ["I1"]
        );

        let mut submitted = due.first().expect("one invoice is due").clone();
        submitted.state = "SUBMITTED".to_owned();
        submitted.authority_reference = Some("SANDBOX-1".to_owned());
        submissions.settle(&submitted).await.expect("settle");
        assert_eq!(
            submissions.get(TENANT_A, "I1").await.expect("get"),
            Some(submitted)
        );
        let open = submissions
            .list(TENANT_A, Some(STORE), true, 10)
            .await
            .expect("list");
        assert_eq!(
            open.iter()
                .map(|row| row.invoice_id.as_str())
                .collect::<Vec<_>>(),
            ["I2"]
        );
        assert!(
            submissions
                .list(TENANT_B, None, false, 10)
                .await
                .expect("list")
                .is_empty()
        );

        assert_eq!(
            submissions.cursor(TENANT_A, STORE).await.expect("cursor"),
            None
        );
        submissions
            .advance(TENANT_A, STORE, at(1))
            .await
            .expect("advance");
        submissions
            .advance(TENANT_A, STORE, at(2))
            .await
            .expect("advance");
        assert_eq!(
            submissions.cursor(TENANT_A, STORE).await.expect("cursor"),
            Some(at(2))
        );
    });
}

/// Where the event `n` stands in the log.
fn at(n: u32) -> LogPosition {
    LogPosition {
        position: u64::from(n),
        event_id: EventId::new(Ulid::from_u128(u128::from(n))),
    }
}

/// A held void is kept as it was first held, read by its bill in its tenant only, and let go of.
#[test]
fn a_held_void_waits_for_its_bill_and_is_let_go_of() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let voids = store.einvoice_held_voids();
        let row = HeldVoidRow {
            tenant_id: TENANT_A.to_owned(),
            store_id: STORE.to_owned(),
            bill_id: "B1".to_owned(),
            void_event_id: "E1".to_owned(),
            applied_kind: Some("REPLACEMENT".to_owned()),
            held_at_ms: 10,
            waits_for_number: false,
        };
        voids.hold(&row).await.expect("hold");
        let later = HeldVoidRow {
            void_event_id: "E2".to_owned(),
            ..row.clone()
        };
        voids.hold(&later).await.expect("hold again");
        for (tenant, bill, held) in [
            (TENANT_A, "B1", Some(row)),
            (TENANT_A, "B2", None),
            (TENANT_B, "B1", None),
        ] {
            let read = voids.held(tenant, STORE, bill).await.expect("held");
            assert_eq!(read, held, "{tenant} {bill}");
        }
        voids.release(TENANT_A, STORE, "B1").await.expect("release");
        let read = voids.held(TENANT_A, STORE, "B1").await.expect("held");
        assert_eq!(read, None);
    });
}

/// A void that waits for its invoice's number is read once the vendor gives it, or refuses the invoice, and
/// not before. One held before its invoice arrived may start to wait, and keeps the void it was held for.
#[test]
fn a_held_void_is_read_once_its_invoice_has_a_number() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let (voids, submissions) = (store.einvoice_held_voids(), store.einvoice_submissions());
        let held = |bill: &str, waits_for_number| HeldVoidRow {
            tenant_id: TENANT_A.to_owned(),
            store_id: STORE.to_owned(),
            bill_id: bill.to_owned(),
            void_event_id: format!("V-{bill}"),
            applied_kind: None,
            held_at_ms: 10,
            waits_for_number,
        };
        // B1 is numbered below, B2 refused, B3 never answered, and B4 never had an invoice.
        for void in [
            held("B1", false),
            held("B1", true),
            held("B2", true),
            held("B3", true),
            held("B4", false),
        ] {
            voids.hold(&void).await.expect("hold");
        }
        let pending = |bill: &str| SubmissionRow {
            bill_id: bill.to_owned(),
            invoice_number: format!("PENDING/I-{bill}"),
            ..row(&format!("I-{bill}"), 10)
        };
        for bill in ["B1", "B2", "B3"] {
            submissions.record(&pending(bill)).await.expect("record");
        }
        let numbered = async |tenant| {
            let read = voids.numbered(tenant, STORE).await.expect("numbered");
            read.into_iter()
                .map(|void| void.bill_id)
                .collect::<Vec<_>>()
        };
        assert!(numbered(TENANT_A).await.is_empty(), "none has a number");

        let given = SubmissionRow {
            invoice_number: "V/00000001".to_owned(),
            state: "SUBMITTED".to_owned(),
            ..pending("B1")
        };
        let refused = SubmissionRow {
            state: "REJECTED".to_owned(),
            ..pending("B2")
        };
        submissions.settle(&given).await.expect("settle");
        submissions.settle(&refused).await.expect("settle");
        assert_eq!(numbered(TENANT_A).await, ["B1", "B2"]);
        assert!(numbered(TENANT_B).await.is_empty(), "its tenant only");
    });
}

/// The corrections of one invoice are read oldest first, then by number, and of its tenant only.
#[test]
fn the_corrections_of_an_invoice_are_read_in_order() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        submissions
            .record(&row("00000001", 10))
            .await
            .expect("records");
        for (id, number, at, kind) in [
            ("00000003", "1C26MAB/00000002", 30, "ADJUSTMENT"),
            ("00000002", "1C26MAB/00000001", 30, "REPLACEMENT"),
            ("00000004", "1C26MAB/00000003", 20, "ADJUSTMENT"),
        ] {
            let correction = SubmissionRow {
                invoice_number: number.to_owned(),
                kind: kind.to_owned(),
                corrects_invoice_number: Some("1C26MAA/00000001".to_owned()),
                ..row(id, at)
            };
            submissions.record(&correction).await.expect("records");
        }
        let read = submissions
            .corrections_of(TENANT_A, "1C26MAA/00000001")
            .await
            .expect("reads");
        let numbers: Vec<&str> = read.iter().map(|row| row.invoice_number.as_str()).collect();
        assert_eq!(
            numbers,
            ["1C26MAB/00000003", "1C26MAB/00000001", "1C26MAB/00000002"]
        );
        let other = submissions
            .corrections_of(TENANT_B, "1C26MAA/00000001")
            .await
            .expect("reads");
        assert!(other.is_empty(), "another tenant's are not read");
    });
}

/// A bill's original invoice is found by its bill, never a correction of it, and in its store only
/// (ADR-0245).
#[test]
fn a_bills_original_invoice_is_found_by_its_bill() {
    // Its own store and late due times, since the other tests here read the same table.
    const OWN_STORE: &str = "01J0000000000000000000STR3";
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        let bill = "01J00000000000000000000BL1";
        assert_eq!(
            submissions
                .original_for_bill(TENANT_A, OWN_STORE, bill)
                .await
                .expect("reads"),
            None
        );
        let correction = SubmissionRow {
            invoice_number: "1K26TAA/00000001".to_owned(),
            kind: "ADJUSTMENT".to_owned(),
            corrects_invoice_number: Some("1C26MAA/00000007".to_owned()),
            store_id: OWN_STORE.to_owned(),
            ..row("00000008", 9_000_000_005)
        };
        submissions.record(&correction).await.expect("records");
        submissions
            .record(&SubmissionRow {
                store_id: OWN_STORE.to_owned(),
                ..row("00000007", 9_000_000_010)
            })
            .await
            .expect("records");
        let found = submissions
            .original_for_bill(TENANT_A, OWN_STORE, bill)
            .await
            .expect("reads");
        assert_eq!(
            found.map(|row| row.invoice_number),
            Some("1C26MAA/00000007".to_owned())
        );
        for (tenant, store_id) in [(TENANT_B, OWN_STORE), (TENANT_A, STORE)] {
            assert_eq!(
                submissions
                    .original_for_bill(tenant, store_id, bill)
                    .await
                    .expect("reads"),
                None
            );
        }
    });
}

/// A second invoice with a number already recorded is told apart from one sent twice, and nothing of it is
/// recorded; another tenant's same number is no clash.
#[test]
fn a_number_another_invoice_holds_is_said_and_not_recorded() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        let first = row("I1", 10);
        let repeats = SubmissionRow {
            invoice_id: "I2".to_owned(),
            ..first.clone()
        };
        let elsewhere = SubmissionRow {
            tenant_id: TENANT_B.to_owned(),
            ..repeats.clone()
        };
        for (row, expected) in [
            (&first, RecordOutcome::New),
            (&repeats, RecordOutcome::NumberTaken),
            (&first, RecordOutcome::Known),
            (&elsewhere, RecordOutcome::New),
        ] {
            assert_eq!(submissions.record(row).await.expect("record"), expected);
        }
        assert_eq!(submissions.get(TENANT_A, "I2").await.expect("get"), None);
    });
}

/// The overdue read counts every late invoice of the tenant by store, those past their deadline apart, and
/// leaves out what is submitted or not yet near.
#[test]
fn the_late_invoices_are_counted_by_store_and_date() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        let of = |invoice: &str, store_id: &str, issued_on: &str, state: &str| SubmissionRow {
            store_id: store_id.to_owned(),
            issued_on: issued_on.to_owned(),
            state: state.to_owned(),
            ..row(invoice, 10)
        };
        let other = "01J0000000000000000000STR2";
        for late in [
            of("I1", STORE, "2026-11-23", "REJECTED"),
            of("I2", STORE, "2026-11-24", "RETRYING"),
            of("I3", STORE, "2026-11-25", "PENDING"),
            of("I4", STORE, "2026-11-20", "SUBMITTED"),
            of("I5", other, "2026-11-24", "PENDING"),
        ] {
            submissions.record(&late).await.expect("record");
        }
        let read = submissions
            .overdue(TENANT_A, "2026-11-24", "2026-11-23")
            .await
            .expect("overdue");
        let store = |store_id: &str, near, past, earliest: &str| OverdueStore {
            store_id: store_id.to_owned(),
            near,
            past,
            earliest_issued_on: earliest.to_owned(),
        };
        assert_eq!(
            read,
            [
                store(STORE, 2, 1, "2026-11-23"),
                store(other, 1, 0, "2026-11-24")
            ]
        );
    });
}

/// A correction is due only once the invoice it corrects is settled one way or the other.
#[test]
fn a_correction_is_not_due_while_its_invoice_is_open() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        let mut original = row("I1", 10);
        let correction = SubmissionRow {
            corrects_invoice_number: Some(original.invoice_number.clone()),
            kind: "ADJUSTMENT".to_owned(),
            ..row("I2", 5)
        };
        for row in [&original, &correction] {
            submissions.record(row).await.expect("record");
        }
        assert_eq!(
            submissions.due(20, 10).await.expect("due"),
            [original.clone()]
        );
        original.state = "SUBMITTED".to_owned();
        submissions.settle(&original).await.expect("settle");
        assert_eq!(submissions.due(20, 10).await.expect("due"), [correction]);
    });
}

/// An invoice the store issued "number pending" takes the vendor's number with its outcome
/// (ADR-0251 decision 3).
#[test]
fn a_pending_invoice_takes_the_vendors_number_when_it_is_settled() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        let mut pending = row("I9", 10);
        pending.invoice_number = "PENDING/I9".to_owned();
        assert_eq!(
            submissions.record(&pending).await.expect("record"),
            RecordOutcome::New
        );
        pending.state = "SUBMITTED".to_owned();
        pending.invoice_number = "1C26MAA/00000077".to_owned();
        submissions.settle(&pending).await.expect("settle");
        assert_eq!(
            submissions
                .get(TENANT_A, "I9")
                .await
                .expect("get")
                .map(|read| read.invoice_number),
            Some("1C26MAA/00000077".to_owned())
        );
    });
}

/// A store is listed while the feed has not read its log to the end, or while a void of it waits for a number,
/// though it is archived in the registry and its reports have counted everything.
#[test]
fn an_archived_store_is_listed_until_its_invoices_are_read() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let (tenant, of) = (
            TenantId::new(Ulid::from_u128(1)),
            StoreId::new(Ulid::from_u128(2)),
        );
        admin
            .batch_execute(&format!(
                "INSERT INTO stores (store_id, tenant_id, name, status) \
                     VALUES ('{of}', '{tenant}', 'Closed', 'archived'); \
                 INSERT INTO store_log_heads (store_id, tenant_id, last_position) \
                     VALUES ('{of}', '{tenant}', 7); \
                 INSERT INTO rollup_heads (tenant_id, store_id, cursor_position, cursor_event_id, head) \
                     VALUES ('{tenant}', '{of}', 7, '', '{{}}')"
            ))
            .await
            .expect("an archived store whose events are counted");
        let listed = async || store.list_stores_to_invoice().await.expect("list");
        assert!(store.list_active_stores().await.expect("list").is_empty());
        assert!(store.list_stores_to_count().await.expect("list").is_empty());
        assert_eq!(listed().await, [(tenant, of)]);
        let last = LogPosition {
            position: 7,
            event_id: EventId::new(Ulid::from_u128(9)),
        };
        store
            .einvoice_submissions()
            .advance(&tenant.to_string(), &of.to_string(), last)
            .await
            .expect("read to the end");
        assert!(listed().await.is_empty());
        admin
            .batch_execute(&format!(
                "INSERT INTO einvoice_held_voids \
                     (tenant_id, store_id, bill_id, void_event_id, held_at_ms, waits_for_number) \
                 VALUES ('{tenant}', '{of}', 'b', 'e', 1, true)"
            ))
            .await
            .expect("a void that waits");
        assert_eq!(listed().await, [(tenant, of)]);
    });
}
