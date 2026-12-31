// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The hold on e-invoices after a recovery (ADR-0388 decision 8).

use super::{TENANT_A, block_on, prepared};

use pos_proto::ErrorStatus;
use store_postgres::{CorrectionNumberRow, EInvoiceSymbolRow, SubmissionRow};

fn correction(invoice: &str, number: &str) -> SubmissionRow {
    SubmissionRow {
        tenant_id: TENANT_A.to_owned(),
        invoice_id: invoice.to_owned(),
        store_id: "01J0000000000000000000STR1".to_owned(),
        bill_id: "01J00000000000000000000BL1".to_owned(),
        invoice_number: number.to_owned(),
        kind: "ADJUSTMENT".to_owned(),
        issued_on: "2026-11-25".to_owned(),
        total_minor: -165_000,
        currency: "VND".to_owned(),
        buyer_subject_id: None,
        connection_id: None,
        corrects_invoice_number: Some("1C26MAA/00000001".to_owned()),
        state: "PENDING".to_owned(),
        failed_attempts: 0,
        next_attempt_ms: 1,
        authority_reference: None,
        refusal: None,
        recorded_at_ms: 1,
        updated_at_ms: 1,
    }
}

fn symbol(symbol: &str) -> EInvoiceSymbolRow {
    EInvoiceSymbolRow {
        symbol: symbol.to_owned(),
        store_id: None,
        lease_generation: None,
        source: "ALLOCATED".to_owned(),
        recorded_at_ms: 1,
    }
}

/// The cloud numbered corrections 1 to 3, then was recovered to a minute when it knew only the first. Left
/// alone it gives number 2 again. Held, it submits nothing, numbers nothing and records no new symbol;
/// released with the provider's last number, it goes on after it.
#[test]
fn a_recovered_cloud_gives_no_number_twice() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let submissions = store.einvoice_submissions();
        let ledger = store.einvoice_symbols();
        let hold = store.einvoice_hold();
        ledger
            .record(TENANT_A, &symbol("1C26MAZ"))
            .await
            .expect("symbol");
        for n in 1..=3 {
            let row = correction(&format!("INV{n}"), &format!("1C26MAZ/{n:08}"));
            submissions.record(&row).await.expect("record");
        }
        // The recovery: the last two are not in the copy.
        admin
            .batch_execute("DELETE FROM einvoice_submissions WHERE invoice_id IN ('INV2', 'INV3')")
            .await
            .expect("lose two");
        let last = submissions.last_number(TENANT_A, "1C26MAZ").await;
        assert_eq!(
            last.expect("read").as_deref(),
            Some("1C26MAZ/00000001"),
            "without the hold the next correction would be a second number 2"
        );

        admin
            .batch_execute("INSERT INTO einvoice_hold (reason) VALUES ('recovered from a backup')")
            .await
            .expect("hold");
        assert_eq!(submissions.due(10, 10).await.expect("due"), Vec::new());
        let refused = submissions.last_number(TENANT_A, "1C26MAZ").await;
        assert_eq!(
            refused.map_err(|error| error.status()),
            Err(ErrorStatus::Unavailable)
        );
        let new = ledger.record(TENANT_A, &symbol("1C26MAY")).await;
        assert_eq!(
            new.map_err(|error| error.status()),
            Err(ErrorStatus::Unavailable)
        );
        let known = ledger.record(TENANT_A, &symbol("1C26MAZ")).await;
        assert!(known.is_ok(), "a symbol the ledger holds is still answered");
        let row = |number: &str| CorrectionNumberRow {
            tenant_id: TENANT_A.to_owned(),
            symbol: "1C26MAZ".to_owned(),
            last_number: Some(number.to_owned()),
        };
        assert_eq!(
            hold.reason().await.expect("reason").as_deref(),
            Some("recovered from a backup")
        );
        assert_eq!(
            hold.correction_numbers().await.expect("numbers"),
            vec![row("1C26MAZ/00000001")]
        );

        hold.release(&[row("1C26MAZ/00000003")])
            .await
            .expect("release");
        assert_eq!(hold.reason().await.expect("reason"), None);
        assert_eq!(submissions.due(10, 10).await.expect("due").len(), 1);
        let last = submissions.last_number(TENANT_A, "1C26MAZ").await;
        assert_eq!(last.expect("read").as_deref(), Some("1C26MAZ/00000003"));
        assert_eq!(
            hold.correction_numbers().await.expect("numbers"),
            vec![row("1C26MAZ/00000003")]
        );
    });
}
