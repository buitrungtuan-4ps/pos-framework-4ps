// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use core::num::NonZeroUsize;

use pos_contract_tests::fixtures;
use pos_fakes::FakeStore;
use pos_ports::event_store::EventStore as _;
use pos_ports::fiscalization::{
    Fiscalization, InvoiceNumber, InvoiceRange, InvoiceRequest, IssuedInvoice, ReconciliationReport,
};
use pos_ports::{PortError, PortName, Transactional as _, TxContext as _};
use std::sync::Arc;

use pos_proto::einvoice::{
    EInvoiceKind, EInvoiceNumberSource, FiscalInvoice, InvoiceSymbol, PublishedEInvoice,
    VendorNumber,
};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{BillingBillVoided, EventType, FiscalInvoiceIssued};
use pos_proto::ids::{BillId, StoreId, TenantId};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::time::{CalendarDate, Timestamp};
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use super::{
    InMemorySubmissions, STATE_PENDING, STATE_REJECTED, STATE_RETRYING, STATE_SUBMITTED,
    SubmissionStore, feed_store, is_taken, pass, pass_detail,
};
use crate::dashboard::projector::StoreCatalog;
use crate::einvoice::corrections::{Corrector, StoreEInvoice};
use crate::einvoice::due::{SubmitReport, submit_due};
use crate::einvoice::feed::FeedFuture;
use crate::einvoice::held_voids::{HeldVoids, InMemoryHeldVoids};
use crate::einvoice::requests::{CorrectionRequests as _, InMemoryCorrectionRequests};
use crate::einvoice::sandbox::{SandboxEInvoice, SandboxMode};
use crate::einvoice::store_date::StorePlace;
use crate::einvoice::symbols::{
    InMemorySymbolLedger, SymbolLedger as _, SymbolRecord, SymbolSource,
};
use crate::einvoice::vendor_numbers::{Recorded, VendorNumbers, is_pending};

/// One invoice of a connection at a time.
const ONE: NonZeroUsize = NonZeroUsize::MIN;

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x0ADA))
}

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(0x7E11A))
}

/// `count` activations, then one issued invoice per `sequences`, all in `store()`'s log.
fn log(count: u32, sequences: &[u32]) -> Vec<EventEnvelope<RawPayload>> {
    let mut events = fixtures::activations(
        store(),
        1,
        count + u32::try_from(sequences.len()).unwrap_or(0),
    );
    let mut invoices = events.split_off(usize::try_from(count).unwrap_or(0));
    for (event, &sequence) in invoices.iter_mut().zip(sequences) {
        event.event_type = EventType::FiscalInvoiceIssued.into();
        event.data = RawPayload::encode(&FiscalInvoiceIssued {
            bill_id: BillId::new(Ulid::from_u128(u128::from(sequence))),
            invoice: FiscalInvoice {
                kind: Open::from_known(EInvoiceKind::Original),
                invoice_symbol: InvoiceSymbol::parse("1C26MAA").expect("a symbol"),
                invoice_sequence: sequence,
                issued_on: CalendarDate::from_ymd(2026, 11, 25).expect("a date"),
                total: Money::new(CurrencyCode::parse("VND").expect("VND"), 165_000),
                buyer_subject_id: None,
                connection_id: None,
                number_source: Open::default(),
            },
        })
        .expect("a payload");
    }
    events.extend(invoices);
    events
}

async fn append(events: &FakeStore, batch: &[EventEnvelope<RawPayload>]) {
    let mut tx = events.begin().await.expect("begin");
    events.append(&mut tx, batch).await.expect("append");
    tx.commit().await.expect("commit");
}

struct Catalog;

/// A store whose `einvoice` node says `correction_kind`, in no country.
#[derive(Debug)]
struct Node(&'static str);

impl StoreEInvoice for Node {
    fn read(
        &self,
        _tenant: TenantId,
        _store: StoreId,
    ) -> FeedFuture<'_, (PublishedEInvoice, StorePlace)> {
        let node = serde_json::from_value(serde_json::json!({ "correction_kind": self.0 }))
            .unwrap_or_default();
        let place = StorePlace {
            country: None,
            zone: pos_core::business_date::StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").ok(),
        };
        Box::pin(async move { Ok((node, place)) })
    }
}

/// A corrector under `kind`, whose tenant holds the correction symbol `1K26TAA`.
async fn corrector(kind: &'static str) -> Corrector {
    let ledger = InMemorySymbolLedger::default();
    ledger
        .record(
            tenant(),
            SymbolRecord {
                symbol: "1K26TAA".to_owned(),
                store_id: None,
                lease_generation: None,
                source: SymbolSource::Manual,
                recorded_at_ms: 0,
            },
        )
        .await
        .expect("a symbol");
    Corrector {
        settings: Arc::new(Node(kind)),
        ledger: Arc::new(ledger),
        requests: Arc::new(InMemoryCorrectionRequests::default()),
        voids: Arc::new(InMemoryHeldVoids::default()),
        numbers: Arc::new(Recorded::default()),
    }
}

/// `billing.bill.voided` of the bill whose invoice is `sequence` in [`log`], as event `id`.
fn voided(sequence: u32, id: u128) -> EventEnvelope<RawPayload> {
    let mut event = fixtures::activations(store(), 1, 1).remove(0);
    event.event_id = pos_proto::ids::EventId::new(Ulid::from_u128(id));
    event.event_type = EventType::BillingBillVoided.into();
    event.data = RawPayload::encode(&BillingBillVoided {
        bill_id: BillId::new(Ulid::from_u128(u128::from(sequence))),
        reason_code_id: pos_proto::ids::ReasonCodeId::new(Ulid::from_u128(0x5EA)),
        correction_kind: None,
    })
    .expect("a payload");
    event
}

/// `fiscal.correction.requested` for the bill whose invoice is `sequence`, by employee `0xE1`.
fn requested(sequence: u32, id: u128) -> EventEnvelope<RawPayload> {
    let mut event = fixtures::activations(store(), 1, 1).remove(0);
    event.event_id = pos_proto::ids::EventId::new(Ulid::from_u128(id));
    event.employee_id = Some(pos_proto::ids::EmployeeId::new(Ulid::from_u128(0xE1)));
    event.event_type = EventType::FiscalCorrectionRequested.into();
    event.data = RawPayload::encode(&pos_proto::events::FiscalCorrectionRequested {
        request: pos_proto::einvoice::CorrectionRequest {
            bill_id: BillId::new(Ulid::from_u128(u128::from(sequence))),
            amount: Money::new(CurrencyCode::parse("VND").expect("VND"), 165_000),
            kind: Open::from_known(EInvoiceKind::Replacement),
            reason_code_id: Some(pos_proto::ids::ReasonCodeId::new(Ulid::from_u128(0x5EA))),
        },
    })
    .expect("a payload");
    event
}

#[tokio::test]
async fn a_correction_request_is_queued_once_for_hq_and_issues_nothing() {
    let events = FakeStore::new();
    let mut batch = log(0, &[1]);
    batch.push(requested(1, u128::MAX));
    append(&events, &batch).await;
    let submissions = InMemorySubmissions::default();
    let queue = InMemoryCorrectionRequests::default();
    let mut corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    corrector.requests = Arc::new(queue.clone());
    assert_eq!(
        feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
        Ok(1),
        "the original alone: a request issues nothing"
    );
    let queued = queue.list(tenant(), None).await.expect("list");
    assert_eq!(queued.len(), 1);
    let row = &queued[0];
    assert_eq!(
        (
            row.status.as_str(),
            row.bill_id.as_str(),
            row.amount_minor,
            row.kind.as_str(),
            row.requested_by.as_deref(),
        ),
        (
            "PENDING",
            Ulid::from_u128(1).to_string().as_str(),
            165_000,
            "REPLACEMENT",
            Some(Ulid::from_u128(0xE1).to_string().as_str()),
        )
    );
    assert_eq!(row.request_id, Ulid::from_u128(u128::MAX).to_string());
    assert_eq!(
        queue.record(row.clone()).await,
        Ok(false),
        "a request read twice is queued once"
    );
}

/// 2026-11-25, so the correction symbol of 2026 is this year's.
const NOW_MS: i64 = 1_795_564_800_000;

#[tokio::test]
async fn a_voided_invoiced_bill_is_corrected_once_under_the_stores_kind() {
    for (kind, total) in [
        ("EINVOICE_KIND_ADJUSTMENT", -165_000),
        ("EINVOICE_KIND_REPLACEMENT", 0),
    ] {
        let events = FakeStore::new();
        let mut batch = log(0, &[1, 2]);
        // Bill 1 is voided; a bill with no invoice is voided too, and needs no correction.
        batch.push(voided(1, u128::MAX - 1));
        batch.push(voided(9, u128::MAX));
        append(&events, &batch).await;
        let submissions = InMemorySubmissions::default();
        let corrector = corrector(kind).await;
        assert_eq!(
            feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
            Ok(3),
            "{kind}: two originals and one correction"
        );
        let rows = submissions.list(tenant(), None, false).await.expect("list");
        let correction: Vec<_> = rows
            .iter()
            .filter(|row| row.corrects_invoice_number.is_some())
            .collect();
        assert_eq!(correction.len(), 1, "{kind}");
        let row = correction[0];
        assert_eq!(row.invoice_number, "1K26TAA/00000001", "{kind}");
        assert_eq!(
            row.corrects_invoice_number.as_deref(),
            Some("1C26MAA/00000001"),
            "{kind}"
        );
        assert_eq!(
            row.kind,
            kind.trim_start_matches("EINVOICE_KIND_"),
            "{kind}"
        );
        assert_eq!(row.total_minor, total, "{kind}");
        assert_eq!(
            (row.state.as_str(), row.issued_on.as_str()),
            (STATE_PENDING, "2026-11-25")
        );

        // Read again from the start: nothing new, no second number.
        let again = InMemorySubmissions::default();
        for row in rows {
            again.record(row).await.expect("copy");
        }
        assert_eq!(
            feed_store(&events, &again, &corrector, tenant(), store(), NOW_MS + 1).await,
            Ok(0),
            "{kind}: a void read twice is corrected once"
        );
    }
}

/// A void that arrives before its bill's invoice is applied when the invoice does, once, by the kind the
/// store applied (ADR-0349 decision 5).
#[tokio::test]
async fn a_void_that_arrives_before_its_invoice_corrects_it_once() {
    let events = FakeStore::new();
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    let mut void = voided(1, u128::MAX);
    void.data = RawPayload::encode(&BillingBillVoided {
        bill_id: BillId::new(Ulid::from_u128(1)),
        reason_code_id: pos_proto::ids::ReasonCodeId::new(Ulid::from_u128(0x5EA)),
        correction_kind: Some(Open::from_known(EInvoiceKind::Replacement)),
    })
    .expect("a payload");
    let mut recorded = Vec::new();
    // The void, then its invoice under a lower id, then both again.
    let again = [void.clone(), log(0, &[1]).remove(0)];
    for batch in [vec![void], log(0, &[1]), again.to_vec()] {
        append(&events, &batch).await;
        recorded
            .push(feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await);
    }
    assert_eq!(recorded, [Ok(0), Ok(2), Ok(0)]);

    let rows = submissions.list(tenant(), None, false).await.expect("list");
    let corrections: Vec<_> = rows
        .iter()
        .filter(|row| row.corrects_invoice_number.is_some())
        .map(|row| (row.kind.as_str(), row.total_minor))
        .collect();
    assert_eq!(corrections, [("REPLACEMENT", 0)]);
    assert_eq!(
        corrector
            .voids
            .held(
                tenant(),
                store(),
                BillId::new(Ulid::from_u128(1)).to_string()
            )
            .await,
        Ok(None),
        "the void is let go of once it is applied"
    );
}

impl StoreCatalog for Catalog {
    async fn active_stores(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
        Ok(vec![(tenant(), store())])
    }
}

/// An archived store is no longer in the fleet, and the invoices it sent last still reach the provider.
#[tokio::test]
async fn an_archived_stores_last_invoices_reach_the_provider() {
    struct Archived;
    impl StoreCatalog for Archived {
        async fn active_stores(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
            Ok(Vec::new())
        }
        async fn stores_to_invoice(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
            Ok(vec![(tenant(), store())])
        }
    }
    let events = FakeStore::new();
    append(&events, &log(0, &[1, 2])).await;
    let submissions = InMemorySubmissions::default();
    let provider = SandboxEInvoice::new();
    let corrector = corrector("").await;
    let passed = pass(
        &events,
        &Archived,
        &submissions,
        &corrector,
        (&provider, ONE),
        1_000,
    )
    .await;
    assert_eq!(passed.map(|report| report.submitted), Ok(2));
}

#[tokio::test]
async fn each_issued_invoice_is_recorded_once_and_the_cursor_moves_past_the_rest() {
    let events = FakeStore::new();
    append(&events, &log(3, &[1, 2])).await;
    let submissions = InMemorySubmissions::default();
    assert_eq!(
        feed_store(
            &events,
            &submissions,
            &corrector("").await,
            tenant(),
            store(),
            10
        )
        .await,
        Ok(2)
    );
    assert_eq!(
        feed_store(
            &events,
            &submissions,
            &corrector("").await,
            tenant(),
            store(),
            20
        )
        .await,
        Ok(0)
    );
    let rows = submissions
        .list(tenant(), Some(store()), false)
        .await
        .expect("list");
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row.state == STATE_PENDING && row.buyer_subject_id.is_none())
    );
    assert_eq!(rows[1].invoice_number, "1C26MAA/00000001");
    assert_eq!(
        (rows[1].total_minor, rows[1].currency.as_str()),
        (165_000, "VND")
    );
}

#[tokio::test]
async fn the_sandbox_takes_each_invoice_and_a_refusal_stops_while_a_timeout_retries() {
    let events = FakeStore::new();
    append(&events, &log(0, &[1])).await;
    let submissions = InMemorySubmissions::default();
    let provider = SandboxEInvoice::new();
    let report = pass(
        &events,
        &Catalog,
        &submissions,
        &corrector("").await,
        (&provider, ONE),
        1_000,
    )
    .await;
    assert_eq!(
        report,
        Ok(SubmitReport {
            submitted: 1,
            ..SubmitReport::default()
        })
    );
    let rows = submissions.list(tenant(), None, false).await.expect("list");
    assert_eq!(rows[0].state, STATE_SUBMITTED);
    assert!(rows[0].authority_reference.is_some());
    assert!(
        submissions
            .list(tenant(), None, true)
            .await
            .expect("list")
            .is_empty()
    );

    append(&events, &log(1, &[2])[1..]).await;
    provider.set_mode(SandboxMode::TimeOut);
    let report = pass(
        &events,
        &Catalog,
        &submissions,
        &corrector("").await,
        (&provider, ONE),
        2_000,
    )
    .await;
    assert_eq!(report.map(|report| report.retrying), Ok(1));
    let waiting = submissions.list(tenant(), None, true).await.expect("list");
    assert_eq!(waiting[0].state, STATE_RETRYING);
    assert_eq!(
        waiting[0].next_attempt_ms,
        2_000 + 60_000,
        "one minute after the first failure"
    );
    // Not due yet; then due, and refused, which stops it.
    assert_eq!(
        submit_due(&submissions, &Recorded::default(), &provider, 3_000, ONE).await,
        Ok(SubmitReport::default())
    );
    provider.set_mode(SandboxMode::Refuse);
    let report = submit_due(&submissions, &Recorded::default(), &provider, 62_000, ONE).await;
    assert_eq!(report.map(|report| report.rejected), Ok(1));
    let refused = submissions.list(tenant(), None, true).await.expect("list");
    assert_eq!(refused[0].state, STATE_REJECTED);
    assert!(refused[0].refusal.is_some());
    assert_eq!(
        submit_due(
            &submissions,
            &Recorded::default(),
            &provider,
            10_000_000,
            ONE
        )
        .await,
        Ok(SubmitReport::default())
    );
}

#[tokio::test]
async fn an_invoice_that_repeats_a_number_is_refused_and_the_ones_after_it_are_recorded() {
    let events = FakeStore::new();
    let mut batch = log(0, &[1, 1, 2]);
    let mut repeated: FiscalInvoiceIssued = batch[1].data.decode().expect("decodes");
    repeated.bill_id = BillId::new(Ulid::from_u128(9));
    batch[1].data = RawPayload::encode(&repeated).expect("a payload");
    batch.push(voided(9, u128::MAX));
    append(&events, &batch).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    assert_eq!(
        feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
        Ok(3),
        "the void of the repeated one corrects nothing, for the number is another invoice's"
    );
    let provider = SandboxEInvoice::new();
    let report = submit_due(&submissions, &Recorded::default(), &provider, NOW_MS, ONE).await;
    assert_eq!(report.map(|report| report.submitted), Ok(2));
    let open = submissions.list(tenant(), None, true).await.expect("list");
    assert_eq!(open.len(), 1);
    assert!(is_taken(&open[0].invoice_number));
    assert_eq!(open[0].state, STATE_REJECTED);
    assert_eq!(
        open[0].refusal.as_deref(),
        Some("another invoice already has the number 1C26MAA/00000001")
    );
}

/// Numbers that cannot be published.
struct Refuses;

impl VendorNumbers for Refuses {
    fn write(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        _entries: Vec<VendorNumber>,
    ) -> FeedFuture<'_, ()> {
        Box::pin(async move { Err("not published".to_owned()) })
    }
}

#[tokio::test]
async fn an_outcome_that_cannot_be_written_waits_and_the_rest_are_submitted() {
    let events = FakeStore::new();
    let mut batch = log(0, &[1, 2, 3]);
    batch.splice(..2, vendor_log(&[1, 2]));
    append(&events, &batch).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("").await;
    feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS)
        .await
        .expect("recorded");
    let provider = SandboxEInvoice::new();
    let report = submit_due(&submissions, &Refuses, &provider, NOW_MS, ONE)
        .await
        .expect("a pass");
    assert_eq!((report.submitted, report.unwritten), (1, 2));
    let open = submissions.list(tenant(), None, true).await.expect("list");
    assert_eq!(open.len(), 2);
    for row in open {
        assert!(is_pending(&row.invoice_number));
        assert_eq!(
            (row.state.as_str(), row.next_attempt_ms),
            (STATE_RETRYING, NOW_MS + 60_000)
        );
    }
}

/// How many entries each publish carried.
#[derive(Default)]
struct Publishes(std::sync::Mutex<Vec<usize>>);

impl VendorNumbers for Publishes {
    fn write(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        entries: Vec<VendorNumber>,
    ) -> FeedFuture<'_, ()> {
        self.0.lock().expect("lock").push(entries.len());
        Box::pin(async move { Ok(()) })
    }
}

/// ADR-0368 decision 4: a pass publishes a store's new numbers once, and no more of them than the store has
/// time to read before newer ones take their place.
#[tokio::test]
async fn a_pass_publishes_a_stores_numbers_once_and_leaves_the_rest_for_the_next() {
    let events = FakeStore::new();
    let bills: Vec<u32> = (1..=60).collect();
    append(&events, &vendor_log(&bills)).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("").await;
    feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS)
        .await
        .expect("recorded");
    let (numbers, provider) = (Publishes::default(), SandboxEInvoice::new());
    for (at, submitted) in [(NOW_MS, 50), (NOW_MS + 30_000, 10)] {
        let report = submit_due(&submissions, &numbers, &provider, at, ONE).await;
        assert_eq!(report.map(|report| report.submitted), Ok(submitted));
    }
    assert_eq!(*numbers.0.lock().expect("lock"), [50, 10]);
}

#[test]
fn a_pass_is_well_only_when_it_read_every_store_and_wrote_every_outcome() {
    let ok = |report: Option<SubmitReport>| pass_detail(report.as_ref())["ok"] == true;
    let well = SubmitReport {
        submitted: 3,
        rejected: 1,
        retrying: 2,
        ..SubmitReport::default()
    };
    assert!(ok(Some(well)));
    assert!(!ok(Some(SubmitReport {
        unwritten: 1,
        ..well
    })));
    assert!(!ok(Some(SubmitReport {
        stores_failed: 1,
        ..well
    })));
    assert!(!ok(None));
}

/// A provider that holds each answer until `together` invoices are asked for at once.
struct Together(tokio::sync::Barrier);

impl Fiscalization for Together {
    async fn issue(&self, request: &InvoiceRequest) -> Result<IssuedInvoice, PortError> {
        self.0.wait().await;
        Ok(IssuedInvoice {
            bill_id: request.bill_id,
            issued_at: Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("a time"),
            submitted: true,
            invoice_number: request
                .issued_number
                .clone()
                .unwrap_or_else(|| InvoiceNumber::new("none")),
            authority_reference: None,
        })
    }

    async fn allocate_range(
        &self,
        _store: StoreId,
        _count: core::num::NonZeroU32,
    ) -> Result<InvoiceRange, PortError> {
        Err(PortError::unavailable(PortName::Fiscalization, "not asked"))
    }

    async fn look_up(&self, _number: &InvoiceNumber) -> Result<Option<IssuedInvoice>, PortError> {
        Err(PortError::unavailable(PortName::Fiscalization, "not asked"))
    }

    async fn reconcile(
        &self,
        _store: StoreId,
        _on: CalendarDate,
    ) -> Result<ReconciliationReport, PortError> {
        Err(PortError::unavailable(PortName::Fiscalization, "not asked"))
    }
}

#[tokio::test]
async fn a_backlog_longer_than_a_batch_is_submitted_in_one_pass_several_at_once() {
    let events = FakeStore::new();
    let sequences: Vec<u32> = (1..=404).collect();
    append(&events, &log(0, &sequences)).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("").await;
    feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS)
        .await
        .expect("recorded");
    let provider = Together(tokio::sync::Barrier::new(4));
    let four = NonZeroUsize::new(4).expect("not zero");
    let numbers = Recorded::default();
    let pass = submit_due(&submissions, &numbers, &provider, NOW_MS, four);
    let report = tokio::time::timeout(core::time::Duration::from_secs(60), pass)
        .await
        .expect("four are asked for at once, or the provider never answers");
    assert_eq!(report.map(|report| report.submitted), Ok(404));
}

#[tokio::test]
async fn a_correction_waits_until_the_invoice_it_corrects_is_with_the_provider() {
    let events = FakeStore::new();
    let mut batch = log(0, &[1]);
    batch.push(voided(1, u128::MAX));
    append(&events, &batch).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS)
        .await
        .expect("recorded");
    let provider = SandboxEInvoice::new();
    provider.set_mode(SandboxMode::TimeOut);
    let numbers = Recorded::default();
    let report = submit_due(&submissions, &numbers, &provider, NOW_MS, ONE).await;
    assert_eq!(
        report.map(|report| report.retrying),
        Ok(1),
        "the correction is not asked for while its invoice is open"
    );
    provider.set_mode(SandboxMode::Accept);
    let later = NOW_MS + 60_000;
    let report = submit_due(&submissions, &numbers, &provider, later, ONE).await;
    assert_eq!(report.map(|report| report.submitted), Ok(2));
}

/// One invoice per `bills`, each issued "number pending" for the vendor (ADR-0251).
fn vendor_log(bills: &[u32]) -> Vec<EventEnvelope<RawPayload>> {
    let mut events = log(0, bills);
    for event in &mut events {
        let mut issued: FiscalInvoiceIssued = event.data.decode().expect("decodes");
        issued.invoice.invoice_sequence = 0;
        issued.invoice.number_source = Open::from_known(EInvoiceNumberSource::Vendor);
        event.data = RawPayload::encode(&issued).expect("a payload");
    }
    events
}

#[tokio::test]
async fn a_pending_invoice_is_numbered_by_the_vendor_and_its_number_written_for_the_store() {
    let events = FakeStore::new();
    append(&events, &vendor_log(&[1, 2])).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    assert_eq!(
        feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
        Ok(2)
    );
    let recorded = submissions.list(tenant(), None, false).await.expect("list");
    assert!(
        recorded.iter().all(|row| is_pending(&row.invoice_number)),
        "no number is invented before the vendor gives one"
    );

    let written = Recorded::default();
    let provider = SandboxEInvoice::new();
    let report = submit_due(&submissions, &written, &provider, NOW_MS, ONE).await;
    assert_eq!(report.map(|report| report.submitted), Ok(2));

    let mut rows = submissions.list(tenant(), None, false).await.expect("list");
    rows.sort_by(|a, b| a.bill_id.cmp(&b.bill_id));
    let numbers: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.state.as_str(), row.invoice_number.as_str()))
        .collect();
    assert_eq!(numbers.len(), 2);
    assert!(
        numbers
            .iter()
            .all(|(state, number)| *state == STATE_SUBMITTED && !is_pending(number))
    );
    assert_ne!(numbers[0].1, numbers[1].1, "one bill, one number");

    let mut learned: Vec<(String, String)> = written
        .0
        .lock()
        .expect("written")
        .iter()
        .map(|(_, at, entry)| {
            assert_eq!(*at, store());
            (
                entry.bill_id.to_string(),
                entry.invoice_number.as_str().to_owned(),
            )
        })
        .collect();
    learned.sort();
    let expected: Vec<(String, String)> = rows
        .iter()
        .map(|row| (row.bill_id.clone(), row.invoice_number.clone()))
        .collect();
    assert_eq!(
        learned, expected,
        "the store learns exactly the numbers recorded"
    );
}

#[tokio::test]
async fn a_void_of_an_invoice_refused_before_it_had_a_number_does_not_hold_the_log() {
    let events = FakeStore::new();
    append(&events, &vendor_log(&[1])).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS)
        .await
        .expect("recorded");
    let mut refused = submissions.list(tenant(), None, true).await.expect("list");
    let mut refused = refused.remove(0);
    refused.state = STATE_REJECTED.to_owned();
    submissions.settle(refused).await.expect("settle");
    append(&events, &[voided(1, u128::MAX)]).await;
    assert_eq!(
        feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
        Ok(0),
        "it will never have a number, so the void does not wait for one"
    );
}

#[tokio::test]
async fn a_void_of_a_pending_invoice_is_corrected_once_the_vendor_has_numbered_it() {
    let events = FakeStore::new();
    let mut batch = vendor_log(&[1]);
    batch.push(voided(1, u128::MAX));
    append(&events, &batch).await;
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    assert_eq!(
        feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
        Ok(1),
        "the invoice alone: a correction names the number it corrects, so it waits"
    );
    let provider = SandboxEInvoice::new();
    submit_due(&submissions, &Recorded::default(), &provider, NOW_MS, ONE)
        .await
        .expect("numbers the original");
    assert_eq!(
        feed_store(
            &events,
            &submissions,
            &corrector,
            tenant(),
            store(),
            NOW_MS + 1
        )
        .await,
        Ok(1),
        "the void is corrected once the original has its number"
    );
    let rows = submissions.list(tenant(), None, false).await.expect("list");
    let original = rows
        .iter()
        .find(|row| row.corrects_invoice_number.is_none())
        .expect("the original");
    let correction = rows
        .iter()
        .find(|row| row.corrects_invoice_number.is_some())
        .expect("its correction");
    assert_eq!(
        correction.corrects_invoice_number.as_deref(),
        Some(original.invoice_number.as_str())
    );
    assert_eq!(correction.total_minor, -165_000);
}

/// One bill's wait for the vendor's number stops no other bill of the store, whichever of its void and its
/// invoice arrived first, and the wait takes no correction number.
#[tokio::test]
async fn a_void_that_waits_for_the_vendors_number_stops_no_other_bill() {
    let events = FakeStore::new();
    let submissions = InMemorySubmissions::default();
    let corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
    // Bills 1 and 2 wait for the vendor, 2 voided before its invoice arrived. Bill 3 has the store's own
    // number, and is voided after them.
    let mut invoices = vendor_log(&[1, 2]);
    let second = invoices.remove(1);
    let mut batch = invoices;
    batch.extend([voided(1, 0xF0 << 100), voided(2, 0xF1 << 100), second]);
    batch.push(log(2, &[3]).remove(2));
    batch.push(voided(3, 0xF2 << 100));
    append(&events, &batch).await;
    let feed =
        async |at| feed_store(&events, &submissions, &corrector, tenant(), store(), at).await;
    assert_eq!(
        feed(NOW_MS).await,
        Ok(4),
        "three invoices and one correction"
    );
    let corrected = async || {
        let mut rows = submissions.list(tenant(), None, false).await.expect("list");
        rows.retain(|row| row.corrects_invoice_number.is_some());
        rows.sort_by(|a, b| a.invoice_number.cmp(&b.invoice_number));
        let bill =
            |row: &store_postgres::SubmissionRow| (row.invoice_number.clone(), row.bill_id.clone());
        rows.iter().map(bill).collect::<Vec<_>>()
    };
    let numbered = |sequence: u32, bill: u128| {
        let bill = BillId::new(Ulid::from_u128(bill)).to_string();
        (format!("1K26TAA/{sequence:08}"), bill)
    };
    assert_eq!(corrected().await, [numbered(1, 3)]);
    assert_eq!(feed(NOW_MS + 1).await, Ok(0), "the vendor has not answered");

    submit_due(
        &submissions,
        &Recorded::default(),
        &SandboxEInvoice::new(),
        NOW_MS + 1,
        ONE,
    )
    .await
    .expect("numbers both");
    assert_eq!(feed(NOW_MS + 2).await, Ok(2));
    assert_eq!(feed(NOW_MS + 3).await, Ok(0), "each once");
    let all = [numbered(1, 3), numbered(2, 1), numbered(3, 2)];
    assert_eq!(
        corrected().await,
        all,
        "each took the next number when it was recorded"
    );
}

/// Held voids whose rows cannot be let go of until told otherwise, as when the cloud stops in between.
#[derive(Default)]
struct StopsBeforeRelease {
    voids: InMemoryHeldVoids,
    releases: std::sync::atomic::AtomicBool,
}

impl HeldVoids for StopsBeforeRelease {
    fn hold(&self, row: store_postgres::HeldVoidRow) -> FeedFuture<'_, ()> {
        self.voids.hold(row)
    }

    fn held(
        &self,
        tenant: TenantId,
        store: StoreId,
        bill_id: String,
    ) -> FeedFuture<'_, Option<store_postgres::HeldVoidRow>> {
        self.voids.held(tenant, store, bill_id)
    }

    fn numbered(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> FeedFuture<'_, Vec<store_postgres::HeldVoidRow>> {
        self.voids.numbered(tenant, store)
    }

    fn release(&self, tenant: TenantId, store: StoreId, bill_id: String) -> FeedFuture<'_, ()> {
        if self.releases.load(std::sync::atomic::Ordering::SeqCst) {
            return self.voids.release(tenant, store, bill_id);
        }
        Box::pin(async { Err("the cloud stopped".to_owned()) })
    }
}

/// A stop between recording a held void's correction and letting go of the void leaves one correction, and the
/// next pass lets go: for a void that waited for a number, and for one that waited for its invoice.
#[tokio::test]
async fn a_stop_before_a_held_void_is_let_go_of_corrects_its_invoice_once() {
    let voids = Arc::new(StopsBeforeRelease::default());
    let corrector = Corrector {
        voids: Arc::clone(&voids) as Arc<dyn HeldVoids>,
        ..corrector("EINVOICE_KIND_ADJUSTMENT").await
    };
    let (events, submissions) = (FakeStore::new(), InMemorySubmissions::default());
    // Bill 1 waits for the vendor's number. Bill 2 has the store's own, and its void arrives first.
    let mut batch = vendor_log(&[1]);
    batch.extend([voided(1, 0xF0 << 100), voided(2, 0xF1 << 100)]);
    append(&events, &batch).await;
    let feed =
        async |at| feed_store(&events, &submissions, &corrector, tenant(), store(), at).await;
    assert_eq!(feed(NOW_MS).await, Ok(1), "both voids are held");
    submit_due(
        &submissions,
        &Recorded::default(),
        &SandboxEInvoice::new(),
        NOW_MS,
        ONE,
    )
    .await
    .expect("numbers bill 1");
    append(&events, &log(1, &[2])[1..]).await;

    let corrections = async || {
        let mut rows = submissions.list(tenant(), None, false).await.expect("list");
        rows.retain(|row| row.corrects_invoice_number.is_some());
        let mut bills: Vec<_> = rows.iter().map(|row| row.bill_id.clone()).collect();
        bills.sort();
        bills
    };
    let both = [1, 2].map(|bill| BillId::new(Ulid::from_u128(bill)).to_string());
    assert!(feed(NOW_MS + 1).await.is_err(), "bill 2's void stays held");
    assert_eq!(corrections().await, both);
    let held = async |bill: &String| {
        let held = voids.held(tenant(), store(), bill.clone()).await;
        held.expect("read").is_some()
    };
    assert!(held(&both[0]).await && held(&both[1]).await);

    voids
        .releases
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(feed(NOW_MS + 2).await, Ok(0), "nothing is recorded again");
    assert_eq!(corrections().await, both, "one correction each");
    assert!(!held(&both[0]).await && !held(&both[1]).await);
}

/// `voided` with the kind the store applied written on the void (ADR-0256).
fn voided_as(sequence: u32, id: u128, kind: EInvoiceKind) -> EventEnvelope<RawPayload> {
    let mut event = voided(sequence, id);
    event.data = RawPayload::encode(&BillingBillVoided {
        bill_id: BillId::new(Ulid::from_u128(u128::from(sequence))),
        reason_code_id: pos_proto::ids::ReasonCodeId::new(Ulid::from_u128(0x5EA)),
        correction_kind: Some(Open::from_known(kind)),
    })
    .expect("a payload");
    event
}

/// The one correction `submissions` holds: its kind and total.
async fn the_correction(submissions: &InMemorySubmissions) -> (String, i64) {
    let rows = submissions.list(tenant(), None, false).await.expect("list");
    let corrections: Vec<_> = rows
        .iter()
        .filter(|row| row.corrects_invoice_number.is_some())
        .collect();
    assert_eq!(corrections.len(), 1);
    (corrections[0].kind.clone(), corrections[0].total_minor)
}

/// ADR-0256 decision 3: the kind the store applied wins over today's setting, which changed after
/// the void (the cloud read REPLACEMENT for a bill the store voided under ADJUSTMENT).
#[tokio::test]
async fn a_void_is_corrected_with_the_kind_the_store_applied_not_todays_setting() {
    for (applied, setting, expected) in [
        (
            EInvoiceKind::Adjustment,
            "EINVOICE_KIND_REPLACEMENT",
            ("ADJUSTMENT", -165_000),
        ),
        (
            EInvoiceKind::Replacement,
            "EINVOICE_KIND_ADJUSTMENT",
            ("REPLACEMENT", 0),
        ),
    ] {
        let events = FakeStore::new();
        let mut batch = log(0, &[1]);
        batch.push(voided_as(1, u128::MAX, applied));
        append(&events, &batch).await;
        let submissions = InMemorySubmissions::default();
        let corrector = corrector(setting).await;
        assert_eq!(
            feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
            Ok(2)
        );
        let (kind, total) = the_correction(&submissions).await;
        assert_eq!(
            (kind.as_str(), total),
            expected,
            "{applied:?} under {setting}"
        );
    }
}

/// ADR-0256 decision 3: a void from an edge that writes no kind takes the kind HQ approved on the
/// bill's request, not today's setting; with no approved request, today's setting.
#[tokio::test]
async fn a_void_without_a_kind_takes_the_approved_requests_kind() {
    for (approve, expected) in [
        (true, ("REPLACEMENT", 0)),
        (false, ("ADJUSTMENT", -165_000)),
    ] {
        let events = FakeStore::new();
        let mut batch = log(0, &[1]);
        batch.push(requested(1, u128::MAX - 1));
        batch.push(voided(1, u128::MAX));
        append(&events, &batch).await;
        let queue = InMemoryCorrectionRequests::default();
        // The request (REPLACEMENT) is queued and, in the first case, approved before the void lands.
        let mut corrector = corrector("EINVOICE_KIND_ADJUSTMENT").await;
        corrector.requests = Arc::new(queue.clone());
        let request = super::super::requests::requested_row(
            tenant(),
            &batch[batch.len() - 2],
            &pos_proto::einvoice::CorrectionRequest {
                bill_id: BillId::new(Ulid::from_u128(1)),
                amount: Money::new(CurrencyCode::parse("VND").expect("VND"), 165_000),
                kind: Open::from_known(EInvoiceKind::Replacement),
                reason_code_id: None,
            },
        );
        queue.record(request.clone()).await.expect("queued");
        if approve {
            let decided = queue
                .decide(
                    tenant(),
                    request.request_id.clone(),
                    "APPROVED",
                    "u".to_owned(),
                    1,
                )
                .await;
            assert_eq!(decided, Ok(true));
        }
        let submissions = InMemorySubmissions::default();
        assert_eq!(
            feed_store(&events, &submissions, &corrector, tenant(), store(), NOW_MS).await,
            Ok(2)
        );
        assert_eq!(
            the_correction(&submissions).await,
            (expected.0.to_owned(), expected.1)
        );
    }
}
