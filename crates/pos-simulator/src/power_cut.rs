// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The power-cut test's two halves (gate P5 in `docs/gate-register.md`): a store that sells until its
//! power goes, and the check, after it comes back, that it kept everything it had answered.
//!
//! [`sell`] opens and settles cash bills through a real edge over the real `SQLite` store and says so,
//! one line at a time, only once the edge has answered. **Another machine keeps those lines**, the
//! ledger, since the store's own disk is what is being tested. [`check`] then holds the store to it.
//!
//! A process killed in the middle proves the harness and not the disk: the operating system still
//! writes what a killed process handed it. Only a real power cut shows whether the disk honours a flush.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;

use pos_core::billing::Payment;
use pos_core::decision::Actor;
use pos_edge::{Edge, EdgeSession, LineDraft, StoreIdentity, SystemClock};
use pos_ports::event_store::{EventQuery, EventStore};
use pos_proto::chain::ChainStatus;
use pos_proto::events::{BillingBillOpened, BillingBillSettled};
use pos_proto::ids::{BillId, DeviceId, EmployeeId, MenuItemId, StoreId, TableId};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::{ClockSource, EventType, PaymentMethod};
use store_sqlite::SqliteStore;

/// How many events one read of the log asks for.
const PAGE: NonZeroU32 = NonZeroU32::new(1_000).expect("not zero");

/// The price of the one dish sold.
const PRICE: Money = Money::new(CurrencyCode::VND, 150_000);

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(0x000C_0701))
}

fn seller() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn open(database: &Path) -> Result<SqliteStore, String> {
    SqliteStore::open(database).map_err(|error| format!("the store does not open: {error}"))
}

/// What a store's log says of its bills.
#[derive(Debug, Default)]
struct Bills {
    opened: HashSet<BillId>,
    /// Every settle in the log, as the bill and its receipt number.
    settled: Vec<(BillId, u64)>,
}

impl Bills {
    async fn read(store: &SqliteStore) -> Result<Self, String> {
        let mut bills = Self::default();
        let mut query = EventQuery::first(store_id(), PAGE);
        loop {
            let page = store.read(&query).await;
            let page = page.map_err(|error| format!("the log does not read: {error}"))?;
            let Some(last) = page.last().map(|event| event.event_id) else {
                return Ok(bills);
            };
            for event in &page {
                let unreadable = |error| format!("event {} does not read: {error}", event.event_id);
                if event.event_type.known() == Some(EventType::BillingBillOpened) {
                    let opened: BillingBillOpened = event.data.decode().map_err(unreadable)?;
                    bills.opened.insert(opened.bill_id);
                } else if event.event_type.known() == Some(EventType::BillingBillSettled) {
                    let settled: BillingBillSettled = event.data.decode().map_err(unreadable)?;
                    bills
                        .settled
                        .push((settled.bill_id, settled.receipt_number));
                }
            }
            query = query.after(last);
        }
    }

    /// The bills a cut left open, in the order they were opened.
    fn unpaid(&self) -> Vec<BillId> {
        let paid: HashSet<BillId> = self.settled.iter().map(|(bill, _)| *bill).collect();
        let mut unpaid: Vec<BillId> = self.opened.difference(&paid).copied().collect();
        unpaid.sort_unstable();
        unpaid
    }
}

/// Sells at the store in `database`, `bills` bills or until the power goes, and writes a line to `out`
/// for each act the edge has answered. A bill the last cut left open is paid first, as a till would.
///
/// # Errors
///
/// What stopped it, in words: a store that does not open or replay, an act refused, or a ledger that
/// can no longer be written, which ends the run rather than sell what nobody keeps.
pub async fn sell(
    database: &Path,
    bills: Option<u64>,
    out: &mut (impl Write + Send),
) -> Result<(), String> {
    let store = open(database)?;
    let left = Bills::read(&store).await?;
    let edge = Edge::new(
        store.clone(),
        StoreIdentity::for_store(store_id()),
        EdgeSession::bootstrap(),
        Arc::new(store),
    )
    .map_err(|error| format!("the edge does not start: {error}"))?;
    edge.rebuild()
        .await
        .map_err(|error| format!("the log does not replay: {error}"))?;
    if left.opened.is_empty() {
        // Refused where a cut came between the shift and the first bill: it is open already.
        let _already_open = edge
            .open_shift(seller(), Money::zero(CurrencyCode::VND))
            .await;
    }
    for bill in left.unpaid() {
        settle(&edge, bill, out).await?;
    }
    // Tables nobody has sat at: the time in milliseconds, above a count no run reaches.
    let first = u128::from(
        SystemClock
            .now()
            .as_milliseconds_since_epoch()
            .unsigned_abs(),
    ) << 32;
    let mut sold = 0_u64;
    while bills.is_none_or(|bills| sold < bills) {
        sold += 1;
        let table = TableId::new(Ulid::from_u128(first + u128::from(sold)));
        let refused = |error| format!("a sale was refused: {error}");
        edge.seat_table(seller(), table, None)
            .await
            .map_err(refused)?;
        edge.add_line(seller(), table, dish()?)
            .await
            .map_err(refused)?;
        let bill = edge.open_bill(seller(), table).await.map_err(refused)?;
        answered(out, &format!("opened {}", bill.bill_id))?;
        settle(&edge, bill.bill_id, out).await?;
    }
    Ok(())
}

async fn settle(
    edge: &Edge<SqliteStore>,
    bill: BillId,
    out: &mut (impl Write + Send),
) -> Result<(), String> {
    let refused = |error| format!("bill {bill} was not settled: {error}");
    let due = edge.bill_totals(bill).map_err(refused)?.total_due;
    let cash = Payment {
        method: PaymentMethod::Cash,
        tendered: due,
        applied_to_bill: due,
        tip: Money::zero(due.currency_code),
    };
    let settled = edge
        .settle_bill(seller(), bill, vec![cash], None)
        .await
        .map_err(refused)?;
    let number = settled
        .receipt_number
        .ok_or_else(|| format!("bill {bill} settled with no receipt number"))?;
    answered(out, &format!("settled {bill} {number}"))
}

fn dish() -> Result<LineDraft, String> {
    Ok(LineDraft {
        menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
        display_name: DisplayName::new("Fake dish"),
        quantity: Quantity::ONE,
        unit_price: PRICE,
        line_total: PRICE,
        tax_class_id: EdgeSession::standard_tax_class(),
        tax_rate: Ratio::basis_points(0).map_err(|error| error.to_string())?,
        seat: None,
        course_id: None,
        modifier_menu_item_ids: Vec::new(),
        note_present: false,
    })
}

/// Writes one line and hands it over at once: a line held back is an answer the ledger misses.
fn answered(out: &mut impl Write, line: &str) -> Result<(), String> {
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|error| format!("the ledger cannot be written: {error}"))
}

/// Holds the store in `database` to `ledger`: the database is whole, its chain unbroken, its receipt
/// numbers run from one with no gap and no repeat, and it has everything the ledger says it answered.
/// The answer is what was checked, in words.
///
/// A last line with no end is one the cut tore, and says nothing.
///
/// # Errors
///
/// The first thing that does not hold, in words.
pub async fn check(database: &Path, ledger: &str) -> Result<String, String> {
    let store = open(database)?;
    let whole = store_sqlite::integrity_check(database)
        .map_err(|error| format!("the database cannot be checked: {error}"))?;
    if whole != "ok" {
        return Err(format!("the database is damaged: {whole}"));
    }
    let events = match store.verify_chain(store_id()).await {
        Ok(ChainStatus::Intact { checked, .. }) => checked,
        Ok(ChainStatus::Broken { at_seq, reason }) => {
            return Err(format!("the chain breaks at event {at_seq}: {reason:?}"));
        }
        Err(error) => return Err(format!("the chain cannot be read: {error}")),
    };
    let bills = Bills::read(&store).await?;
    let mut numbers: Vec<u64> = bills.settled.iter().map(|(_, number)| *number).collect();
    numbers.sort_unstable();
    if let Some((expected, found)) = break_in(&numbers) {
        return Err(format!(
            "receipt numbers run to {found} where {expected} was next: a gap or a repeat"
        ));
    }
    let settled: BTreeMap<String, u64> = bills
        .settled
        .iter()
        .map(|(bill, number)| (bill.to_string(), *number))
        .collect();
    let opened: HashSet<String> = bills.opened.iter().map(ToString::to_string).collect();
    let mut answers = 0_u64;
    for line in ledger
        .split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n'))
    {
        let kept = match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["opened", bill] => opened.contains(*bill),
            ["settled", bill, number] => {
                settled.get(*bill).map(ToString::to_string).as_deref() == Some(*number)
            }
            _ => return Err(format!("the ledger has a line this does not read: {line}")),
        };
        if !kept {
            return Err(format!("the store answered this and lost it: {line}"));
        }
        answers += 1;
    }
    Ok(format!(
        "kept: {answers} answers, {} receipts from 1 with no gap, {events} events in an unbroken chain",
        numbers.len()
    ))
}

/// The first of the sorted `numbers` that is not the next from one, as the number due and the one found.
fn break_in(numbers: &[u64]) -> Option<(u64, u64)> {
    (1..)
        .zip(numbers.iter().copied())
        .find(|(due, found)| due != found)
}

#[cfg(test)]
mod tests {
    use super::break_in;

    #[test]
    fn a_gap_and_a_repeat_are_both_found() {
        assert_eq!(break_in(&[]), None);
        assert_eq!(break_in(&[1, 2, 3]), None);
        assert_eq!(break_in(&[1, 3]), Some((2, 3)));
        assert_eq!(break_in(&[1, 2, 2]), Some((3, 2)));
        assert_eq!(break_in(&[2]), Some((1, 2)));
    }
}
