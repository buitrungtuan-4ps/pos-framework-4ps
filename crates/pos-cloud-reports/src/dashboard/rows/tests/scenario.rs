// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A week of trading across every fold, and the projector's row behaviour: an idle pass reads only the cursor, a conflict redoes the page, and retention follows its
//! setting.

use core::num::NonZeroU32;

use pos_contract_tests::fixtures;
use pos_fakes::FakeStore;
use pos_ports::event_store::EventStore as _;
use pos_ports::{Transactional as _, TxContext as _};
use pos_proto::BusinessDate;
use pos_proto::envelope::{EventEnvelope, EventTypeRef, RawPayload};
use pos_proto::events::EventType;
use pos_proto::ids::{ShiftId, StoreId};
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{RowFake, as_log, assert_rows_agree, run, store, tenant, whole};
use crate::dashboard::projection::StoredRollups;
use crate::dashboard::rows::RollupRows;
use crate::dashboard::rows::pass::{PassSettings, project_rows};

const VENDOR: &str = "01J0000000000000000000CN01";

fn id(n: u128) -> String {
    Ulid::from_u128(n).to_string()
}

fn money(minor: i64) -> Value {
    json!({ "currency_code": "VND", "amount_minor": minor })
}

/// Builds one store's trading, a day at a time.
struct Trading {
    events: Vec<EventEnvelope<RawPayload>>,
    day: u8,
    shift: u128,
    till: u128,
}

impl Trading {
    fn push(&mut self, kind: EventType, mut data: Value) {
        if matches!(
            kind,
            EventType::CashShiftOpened | EventType::CashShiftClosed
        ) {
            data["terminal_device_id"] = json!(id(self.till));
        }
        let mut event = fixtures::activations(StoreId::new(Ulid::from_u128(1)), 1, 1).remove(0);
        event.business_date = BusinessDate::from_ymd(2026, 11, self.day).expect("a date");
        event.event_type = EventTypeRef::from_known(kind);
        event.shift_id = Some(ShiftId::new(Ulid::from_u128(self.shift)));
        event.data = RawPayload::encode(&data).expect("encode");
        self.events.push(event);
    }

    fn open_shift(&mut self, shift: u128, from: Option<u128>) {
        self.shift = shift;
        let mut data = json!({ "opened_shift_id": id(shift), "opening_float": money(500_000) });
        if let Some(from) = from {
            data["handed_over_from_shift_id"] = json!(id(from));
        }
        self.push(EventType::CashShiftOpened, data);
    }

    fn close_shift(&mut self, expected: i64) {
        let data = json!({
            "closed_shift_id": id(self.shift), "expected_amount": money(expected),
            "counted_amount": money(expected - 1_000), "variance": money(-1_000),
        });
        self.push(EventType::CashShiftClosed, data);
    }

    fn order(&mut self, order: u128, channel: &str, vendor: Option<&str>) {
        let mut data = json!({ "order_id": id(order), "channel": channel });
        if let Some(vendor) = vendor {
            data["vendor_id"] = json!(vendor);
        }
        self.push(EventType::SalesOrderOpened, data);
    }

    fn line(&mut self, order: u128, line: u128, item: u128, total: i64) {
        let data = json!({
            "order_id": id(order), "order_line_id": id(line), "menu_item_id": id(item),
            "display_name": format!("Item {item}"), "quantity": { "milli": 1000 },
            "unit_price": money(total), "line_total": money(total), "tax_class_id": id(5),
            "tax_rate": { "numerator": 8, "denominator": 100 },
            "seat": null, "course_id": null, "note_present": false,
        });
        self.push(EventType::SalesOrderLineAdded, data);
    }

    fn bill(&mut self, bill: u128, order: u128) {
        let data = json!({ "bill_id": id(bill), "order_id": id(order), "order_line_ids": [], "tax_terms": fixtures::bill_tax_terms() });
        self.push(EventType::BillingBillOpened, data);
    }

    fn pay(&mut self, bill: u128, method: &str, amount: i64) {
        let data = json!({
            "bill_id": id(bill), "payment_id": id(bill + 0x10_0000), "method": method,
            "outcome": "PAYMENT_OUTCOME_CAPTURED", "tendered": money(amount),
            "applied_to_bill": money(amount), "change_given": money(0), "tip_amount": money(0),
        });
        self.push(EventType::BillingPaymentCaptured, data);
    }

    fn settle(&mut self, bill: u128, total: i64) {
        let data = json!({
            "bill_id": id(bill), "receipt_number": 1, "subtotal": money(total),
            "reduction_total": money(0), "service_charge": money(0), "tax_total": money(total / 10),
            "rounding_adjustment": money(0), "total_due": money(total),
            "fee_lines": [{ "fee_id": id(9), "code": "SVC", "display_name": "Service",
                            "amount": money(total / 20), "tax": money(0) }],
            "tax_lines": [{ "tax_class_id": id(3), "taxable_base": money(total),
                            "rate_basis_points": 1000, "tax": money(total / 10),
                            "components": [{ "name": "VAT", "rate_basis_points": 1000,
                                             "tax": money(total / 10) }] }],
        });
        self.push(EventType::BillingBillSettled, data);
    }

    fn void(&mut self, bill: u128) {
        let data = json!({ "bill_id": id(bill), "reason_code_id": id(77) });
        self.push(EventType::BillingBillVoided, data);
    }

    /// One bill on `order`: two lines, the second updated or repriced, paid by `method`.
    fn sale(&mut self, n: u128, method: &str) {
        let (order, bill) = (0x1000 + n, 0x2000 + n);
        let channels = [
            "SALES_CHANNEL_DINE_IN",
            "SALES_CHANNEL_TAKEAWAY",
            "SALES_CHANNEL_DELIVERY",
        ];
        let channel = channels[usize::try_from(n % 3).expect("small")];
        let vendor = (n % 3 == 2).then_some(VENDOR);
        self.order(order, channel, vendor);
        self.line(order, 0x3000 + 2 * n, 0x9A + n % 4, 100_000);
        self.line(order, 0x3001 + 2 * n, 0x7E + n % 2, 40_000);
        let second = id(0x3001 + 2 * n);
        match n % 4 {
            0 => self.push(
                EventType::SalesOrderLineUpdated,
                json!({
                "order_id": id(order), "order_line_id": second,
                "quantity": { "milli": 2000 }, "line_total": money(80_000) }),
            ),
            1 => self.push(
                EventType::SalesOrderLineRepriced,
                json!({
                "order_id": id(order), "order_line_id": second, "unit_price": money(30_000),
                "previous_unit_price": money(40_000), "line_total": money(30_000),
                "reason_code_id": id(78) }),
            ),
            2 => self.push(
                EventType::SalesOrderLineVoided,
                json!({
                "order_id": id(order), "order_line_id": second, "reason_code_id": id(77),
                "was_fired": false }),
            ),
            _ => self.push(
                EventType::SalesOrderLineRemoved,
                json!({
                "order_id": id(order), "order_line_id": second }),
            ),
        }
        self.bill(bill, order);
        self.pay(bill, method, 70_000);
        self.pay(bill, "PAYMENT_METHOD_CARD", 70_000);
        self.settle(bill, 140_000);
    }
}

/// Seven days on two tills: handed-over shifts, drops and paid-outs, sales on three channels with an
/// app, line updates, reprices, voids and removals, a split and a merge, voids after payment on
/// the day and a day later, a void before the settle, and an admitted device.
fn a_week() -> Vec<EventEnvelope<RawPayload>> {
    let mut trading = Trading {
        events: Vec::new(),
        day: 1,
        shift: 0,
        till: 0xB1,
    };
    trading.push(
        EventType::DeviceAdmissionGranted,
        json!({ "admitted_device_id": id(0xD1) }),
    );
    let mut n = 0;
    for day in 1..=7_u8 {
        trading.day = day;
        trading.till = 0xB1 + u128::from(day % 2);
        let first = u128::from(day) * 0x100;
        trading.open_shift(first, (day > 1).then(|| first - 0xFF));
        trading.push(
            EventType::CashDrawerPaidOut,
            json!({
            "amount": money(10_000), "reason_code_id": id(0xEE) }),
        );
        for _ in 0..6 {
            n += 1;
            let method = if n % 2 == 0 {
                "PAYMENT_METHOD_CASH"
            } else {
                "PAYMENT_METHOD_QR"
            };
            trading.sale(n, method);
        }
        trading.void(0x2000 + n);
        if day > 1 {
            trading.void(0x2000 + n - 7);
        }
        let (order, bill) = (0x5000 + u128::from(day), 0x6000 + u128::from(day));
        trading.order(order, "SALES_CHANNEL_DINE_IN", None);
        trading.line(order, 0x7000 + u128::from(day), 0x9A, 90_000);
        trading.bill(bill, order);
        trading.push(
            EventType::BillingBillSplit,
            json!({
            "source_bill_id": id(bill), "resulting_bill_ids": [id(bill + 0x10), id(bill + 0x20)] }),
        );
        trading.push(
            EventType::BillingBillMerged,
            json!({
            "target_bill_id": id(bill + 0x10), "merged_bill_ids": [id(bill + 0x20)] }),
        );
        trading.pay(bill + 0x10, "PAYMENT_METHOD_CASH", 30_000);
        trading.void(bill + 0x10);
        trading.push(
            EventType::CashDrawerDropped,
            json!({ "amount": money(200_000) }),
        );
        trading.close_shift(900_000);
    }
    trading.events
}

#[test]
fn a_week_of_trading_projects_to_the_same_rows_and_reports_as_the_whole_log() {
    let week = a_week();
    let rollup = whole(&week);
    assert!(
        rollup
            .revenue
            .values()
            .any(|day| day.voided_after_payment.bills > 0),
        "a void after payment"
    );
    assert!(!rollup.vendors.days.is_empty(), "an app's orders");
    assert!(!rollup.cash.is_empty() && !rollup.devices.is_empty());
    assert_rows_agree(&week);
}

#[test]
fn retention_runs_once_after_the_pass_that_folded() {
    let week = as_log(&a_week());
    run(async {
        let log = FakeStore::new();
        let mut tx = log.begin().await.expect("begin");
        log.append(&mut tx, &week).await.expect("append");
        tx.commit().await.expect("commit");
        let rows = RowFake::default();
        let settings = PassSettings {
            page: NonZeroU32::new(64).expect("a page"),
            kept_days: Some(7),
        };
        for _ in 0..2 {
            project_rows(&log, &rows, (tenant(), store()), &settings)
                .await
                .expect("project");
        }
        rows.with(|state| {
            assert_eq!(state.rows, RollupRows::from_stored(whole(&week)));
            assert_eq!(state.pruned, vec![7]);
            assert_eq!(state.conflicts, 0);
        });
    });
}

#[test]
fn a_page_that_touches_a_row_it_did_not_load_is_redone_with_every_row() {
    let week = as_log(&a_week());
    run(async {
        let log = FakeStore::new();
        let rows = RowFake::default();
        let settings = PassSettings {
            page: NonZeroU32::new(16).expect("a page"),
            kept_days: None,
        };
        for (part, miss) in [(&week[..100], false), (&week[100..], true)] {
            let mut tx = log.begin().await.expect("begin");
            log.append(&mut tx, part).await.expect("append");
            tx.commit().await.expect("commit");
            // The next keyed day load misses, as a day the batch failed to name would.
            rows.with(|state| state.miss_next_day_load = miss);
            project_rows(&log, &rows, (tenant(), store()), &settings)
                .await
                .expect("project");
        }
        rows.with(|state| {
            assert_eq!(
                state.conflicts, 1,
                "the page that missed its days conflicted once"
            );
            assert_eq!(
                state.rows,
                RollupRows::from_stored(whole(&week)),
                "and was redone"
            );
        });
    });
}

/// One sale on an app, paid part in cash, and its void, with the void arriving at each place in turn.
fn a_void_at_every_place() -> Vec<Vec<EventEnvelope<RawPayload>>> {
    let mut trading = Trading {
        events: Vec::new(),
        day: 1,
        shift: 0,
        till: 0xB1,
    };
    trading.open_shift(0x100, None);
    trading.sale(2, "PAYMENT_METHOD_CASH");
    trading.void(0x2002);
    let mut log = trading.events;
    let void = log.pop().expect("the void");
    (1..=log.len())
        .map(|at| {
            let mut arrived = log.clone();
            arrived.insert(at, void.clone());
            arrived
        })
        .collect()
}

/// Wherever a void arrives after its shift opened, the day comes to what it comes to in order: nothing
/// sold, the bill counted as voided, its cash given back once (ADR-0358).
#[test]
fn a_void_that_arrives_early_leaves_the_day_as_one_that_arrives_last() {
    let places = a_void_at_every_place();
    let in_order = whole(places.last().expect("the void last"));
    for (at, arrived) in places.iter().enumerate() {
        let early = whole(arrived);
        for (date, day) in &in_order.revenue {
            let got = &early.revenue[date];
            assert_eq!(
                (got.bills, got.net, got.tax, &got.by_tender, &got.by_fee),
                (day.bills, day.net, day.tax, &day.by_tender, &day.by_fee),
                "the void at {at}"
            );
            assert_eq!(
                got.voided_after_payment.bills, day.voided_after_payment.bills,
                "the void at {at}"
            );
        }
        assert_eq!(early.cash, in_order.cash, "the void at {at}");
        assert_eq!(early.days, in_order.days, "the void at {at}");
        let gross = |state: &StoredRollups| -> i64 {
            let vendors = state.vendors.days.values().flat_map(|day| day.values());
            vendors.map(|vendor| vendor.gross).sum()
        };
        assert_eq!(gross(&early), 0, "the void at {at}");
        assert!(early.held_voids.is_empty(), "its settle let go of it");
        assert_rows_agree(arrived);
    }
}

/// An event that reaches the log after a pass, with an id below the last one folded, is folded once.
#[test]
fn an_event_that_arrives_late_is_folded_once() {
    let mut log = as_log(&a_week());
    let late = log.remove(20);
    log.push(late);
    run(async {
        let events = FakeStore::new();
        let rows = RowFake::default();
        let mut folded = Vec::new();
        let last = log.len() - 1;
        for part in [&log[..last], &log[last..], &log[last..]] {
            let mut tx = events.begin().await.expect("begin");
            events.append(&mut tx, part).await.expect("append");
            tx.commit().await.expect("commit");
            let settings = PassSettings::default();
            let report = project_rows(&events, &rows, (tenant(), store()), &settings)
                .await
                .expect("project");
            folded.push(report.folded);
        }
        assert_eq!(folded, [u64::try_from(last).expect("small"), 1, 0]);
        rows.with(|state| {
            assert_eq!(state.rows, RollupRows::from_stored(whole(&log)));
            assert_eq!(state.looked_up, 1, "only the late event's id is looked up");
        });
    });
}

/// Rows that outlived a loss from the log do not count an event again when it comes back at a new position:
/// a pass knows the ids it counted (ADR-0384).
#[test]
fn a_lost_event_that_is_sent_again_is_counted_once() {
    let mut trading = Trading {
        events: Vec::new(),
        day: 2,
        shift: 1,
        till: 1,
    };
    trading.settle(0x51, 100_000);
    let bill = as_log(&trading.events);
    let elsewhere = fixtures::activations(store(), 9, 2);
    let bills = |rows: &RowFake| {
        let mut bills = Vec::new();
        rows.with(|state| {
            let days = state.rows.days.values();
            bills = days
                .filter_map(|day| day.revenue.as_ref().map(|revenue| revenue.bills))
                .collect();
        });
        bills
    };
    run(async {
        let settings = PassSettings::default();
        let key = (tenant(), store());
        let commit = async |log: &FakeStore, events: &[EventEnvelope<RawPayload>]| {
            let mut tx = log.begin().await.expect("begin");
            log.append(&mut tx, events).await.expect("append");
            tx.commit().await.expect("commit");
        };
        let (before, rows) = (FakeStore::new(), RowFake::default());
        commit(&before, &bill).await;
        project_rows(&before, &rows, key, &settings)
            .await
            .expect("project");
        assert_eq!(bills(&rows), [1]);

        // The log after the loss: another event stands where the bill's stood, and the bill comes after.
        let after = FakeStore::new();
        commit(&after, &elsewhere).await;
        commit(&after, &bill).await;
        let report = project_rows(&after, &rows, key, &settings)
            .await
            .expect("project again");
        assert_eq!(report.repeated, 1);
        assert_eq!(bills(&rows), [1], "counted once");

        let rebuilt = RowFake::default();
        project_rows(&after, &rebuilt, key, &settings)
            .await
            .expect("build again");
        assert_eq!(bills(&rebuilt), [1], "a rebuild counts the same");
    });
}
