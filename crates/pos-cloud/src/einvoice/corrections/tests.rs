// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use pos_core::business_date::StoreTimeZone;
use pos_proto::CountryCode;
use pos_proto::einvoice::EInvoiceKind;
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use store_postgres::{RecordOutcome, SubmissionRow};

use super::{Correction, CorrectionError, record_correction, utc_date, void_correction};
use crate::einvoice::feed::{InMemorySubmissions, SubmissionStore as _};
use crate::einvoice::store_date::StorePlace;
use crate::einvoice::symbols::InMemorySymbolLedger;

fn an_invoice() -> SubmissionRow {
    let id = |n| Ulid::from_u128(n).to_string();
    SubmissionRow {
        tenant_id: id(1),
        invoice_id: id(2),
        store_id: id(3),
        bill_id: id(4),
        invoice_number: "1C23MAA/00000001".to_owned(),
        kind: "ORIGINAL".to_owned(),
        issued_on: "2023-11-14".to_owned(),
        total_minor: 165_000,
        currency: "VND".to_owned(),
        buyer_subject_id: None,
        connection_id: None,
        corrects_invoice_number: None,
        state: "SUBMITTED".to_owned(),
        failed_attempts: 0,
        next_attempt_ms: 0,
        authority_reference: None,
        refusal: None,
        recorded_at_ms: 1,
        updated_at_ms: 1,
    }
}

fn vietnam() -> StorePlace {
    StorePlace {
        country: CountryCode::parse("VN").ok(),
        zone: StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").ok(),
    }
}

/// ADR-0391 decision 2: a correction carries the store's own date, and its symbol that date's year. In
/// UTC, one recorded before 07:00 in Vietnam carried the day before, and on 1 January last year's symbol.
#[tokio::test]
async fn a_correction_is_dated_and_numbered_on_the_stores_own_calendar() {
    // Half past midnight in Vietnam on 15 June 2026, and on 1 January 2027.
    for (now, date, year) in [
        (1_781_458_200_000, "2026-06-15", "26"),
        (1_798_738_200_000, "2027-01-01", "27"),
    ] {
        let submissions = InMemorySubmissions::default();
        let ledger = InMemorySymbolLedger::default();
        let original = an_invoice();
        submissions.record(original.clone()).await.expect("records");
        let now = Timestamp::from_milliseconds_since_epoch(now).expect("an instant");
        let adjustment = Correction {
            kind: EInvoiceKind::Adjustment,
            total_minor: -165_000,
        };
        let ask = |place: StorePlace, id: u128| {
            let (submissions, ledger, original) = (&submissions, &ledger, &original);
            async move {
                record_correction(
                    submissions,
                    ledger,
                    &place,
                    original,
                    adjustment,
                    Ulid::from_u128(id),
                    now,
                )
                .await
            }
        };
        let nowhere = StorePlace {
            zone: None,
            ..vietnam()
        };
        assert_eq!(ask(nowhere, 8).await, Err(CorrectionError::NoTimezone));
        let (row, _) = ask(vietnam(), 9).await.expect("records");
        assert_eq!(row.issued_on, date);
        assert_eq!(
            row.invoice_number.get(2..4),
            Some(year),
            "{}",
            row.invoice_number
        );
    }
}

/// Two requests with one id that both pass the check before either is recorded: the second is answered
/// with the first's row, said not to be new, and is not refused for the first's amount.
#[tokio::test]
async fn a_correction_recorded_twice_at_once_is_one_row() {
    let submissions = InMemorySubmissions::default();
    let ledger = InMemorySymbolLedger::default();
    let vietnam = vietnam();
    let original = an_invoice();
    assert_eq!(
        submissions.record(original.clone()).await,
        Ok(RecordOutcome::New)
    );
    let to_nothing = Correction {
        kind: EInvoiceKind::Adjustment,
        total_minor: -165_000,
    };
    let ask = || {
        record_correction(
            &submissions,
            &ledger,
            &vietnam,
            &original,
            to_nothing,
            Ulid::from_u128(9),
            Timestamp::from_milliseconds_since_epoch(1_700_000_000_000).expect("an instant"),
        )
    };
    let (first, new) = ask().await.expect("records");
    assert!(new);
    let (again, new) = ask().await.expect("answers the one recorded");
    assert!(!new);
    assert_eq!(again.invoice_number, first.invoice_number);
    assert!(to_nothing.is_recorded_as(&original, &again));
}

#[test]
fn a_utc_date_is_written_as_the_calendar_writes_it() {
    assert_eq!(utc_date(0), "1970-01-01");
    assert_eq!(utc_date(1_795_564_800_000), "2026-11-25");
    assert_eq!(utc_date(1_798_761_599_999), "2026-12-31");
    assert_eq!(utc_date(1_772_323_200_000), "2026-03-01");
}

#[test]
fn a_void_takes_the_standing_total_to_zero_and_never_below() {
    assert_eq!(
        void_correction(EInvoiceKind::Adjustment, 165_000),
        Some(Correction {
            kind: EInvoiceKind::Adjustment,
            total_minor: -165_000
        })
    );
    assert_eq!(
        void_correction(EInvoiceKind::Replacement, 165_000),
        Some(Correction {
            kind: EInvoiceKind::Replacement,
            total_minor: 0
        })
    );
    assert_eq!(
        void_correction(EInvoiceKind::Original, 10),
        Some(Correction {
            kind: EInvoiceKind::Adjustment,
            total_minor: -10
        })
    );
    for kind in [EInvoiceKind::Adjustment, EInvoiceKind::Replacement] {
        assert_eq!(void_correction(kind, 0), None, "already at zero");
        assert_eq!(void_correction(kind, -5), None);
    }
}
