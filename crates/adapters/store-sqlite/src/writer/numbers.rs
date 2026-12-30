// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Receipt and queue numbers.

use pos_ports::{PortError, PortName};
use pos_proto::ids::{BillId, OrderId, StoreId};
use pos_proto::time::BusinessDate;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::db_error;

/// Raises the store's receipt counter so the next number it hands out is at least `floor + 1`, and
/// returns that next number (ADR-0149).
///
/// One statement, monotonic: a counter already above the floor is left exactly where it is, so
/// applying the same floor twice, or an older one after a newer, changes nothing. A store that has
/// never allocated gets its counter row here, starting above the floor.
pub(super) fn raise_receipt_floor(
    conn: &Connection,
    store_id: StoreId,
    floor: u64,
) -> Result<u64, PortError> {
    let port = PortName::EventStore;
    let store = store_id.to_string();
    let next = i64::try_from(floor.saturating_add(1)).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT INTO receipt_counter (store_id, next_number) VALUES (?1, ?2)
         ON CONFLICT (store_id) DO UPDATE SET next_number = max(next_number, excluded.next_number)",
        params![store, next],
    )
    .map_err(|error| db_error(port, error))?;
    let current: i64 = conn
        .query_row(
            "SELECT next_number FROM receipt_counter WHERE store_id = ?1",
            params![store],
            |row| row.get(0),
        )
        .map_err(|error| db_error(port, error))?;
    Ok(u64::try_from(current).unwrap_or(0))
}

/// Allocates the next gapless receipt number for a bill, or returns the one it already has
/// (ADR-0025, `store_server` authority).
///
/// One `IMMEDIATE` transaction does the whole read-modify-write, so concurrent allocations — which
/// all funnel through this one writer thread anyway — cannot interleave: the sequence is gapless and
/// collision-free. Idempotency is the `receipt_allocations` row: a bill that already has a number
/// gets it back without advancing the counter, so retrying a settle after a crash reuses the number
/// rather than skipping one.
pub(super) fn allocate_receipt(
    conn: &mut Connection,
    store_id: StoreId,
    bill_id: BillId,
) -> Result<u64, PortError> {
    let port = PortName::EventStore;
    let store = store_id.to_string();
    let bill = bill_id.to_string();

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| db_error(port, error))?;

    let existing: Option<i64> = tx
        .query_row(
            "SELECT receipt_number FROM receipt_allocations WHERE store_id = ?1 AND bill_id = ?2",
            params![store, bill],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| db_error(port, error))?;

    let number = if let Some(number) = existing {
        number
    } else {
        // Ensure a counter row (starting at 1), read the number it will hand out, advance it, and
        // record the allocation — all inside this transaction, so a rollback consumes nothing.
        tx.execute(
            "INSERT INTO receipt_counter (store_id, next_number) VALUES (?1, 1)
             ON CONFLICT (store_id) DO NOTHING",
            params![store],
        )
        .map_err(|error| db_error(port, error))?;
        let allocated: i64 = tx
            .query_row(
                "SELECT next_number FROM receipt_counter WHERE store_id = ?1",
                params![store],
                |row| row.get(0),
            )
            .map_err(|error| db_error(port, error))?;
        tx.execute(
            "UPDATE receipt_counter SET next_number = next_number + 1 WHERE store_id = ?1",
            params![store],
        )
        .map_err(|error| db_error(port, error))?;
        tx.execute(
            "INSERT INTO receipt_allocations (store_id, bill_id, receipt_number) VALUES (?1, ?2, ?3)",
            params![store, bill, allocated],
        )
        .map_err(|error| db_error(port, error))?;
        allocated
    };

    tx.commit().map_err(|error| db_error(port, error))?;
    Ok(u64::try_from(number).unwrap_or(0))
}

/// The queue number an order already holds, or `None` if it was never given one.
///
/// Read-only, and keyed by `(store, order)` alone — `queue_allocations` carries no business date
/// (an order id already names its store), so a counter order left unpaid
/// past the cutoff is still found the next morning. Asking
/// [`allocate_queue_number`] instead would answer too, since it is idempotent by order, but it
/// would *mint* a number for an order that has none — a write on a read path.
pub(super) fn queue_number_for(
    conn: &Connection,
    store_id: StoreId,
    order_id: OrderId,
) -> Result<Option<u64>, PortError> {
    let port = PortName::OrderIn;
    let number: Option<i64> = conn
        .query_row(
            "SELECT queue_number FROM queue_allocations WHERE store_id = ?1 AND order_id = ?2",
            params![store_id.to_string(), order_id.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| db_error(port, error))?;
    Ok(number.map(|value| u64::try_from(value).unwrap_or(0)))
}

pub(super) fn allocate_queue_number(
    conn: &mut Connection,
    store_id: StoreId,
    business_date: BusinessDate,
    order_id: OrderId,
) -> Result<u64, PortError> {
    let port = PortName::OrderIn;
    let store = store_id.to_string();
    let date = business_date.to_string();
    let order = order_id.to_string();

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| db_error(port, error))?;

    let existing: Option<i64> = tx
        .query_row(
            "SELECT queue_number FROM queue_allocations WHERE store_id = ?1 AND order_id = ?2",
            params![store, order],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| db_error(port, error))?;

    let number = if let Some(number) = existing {
        number
    } else {
        // Ensure a counter row for this (store, date) starting at 1, read the number it will hand
        // out, advance it, and record the allocation — all inside this transaction, so a rollback
        // consumes nothing and a new business date begins its own sequence at 1.
        tx.execute(
            "INSERT INTO queue_counter (store_id, business_date, next_number) VALUES (?1, ?2, 1)
             ON CONFLICT (store_id, business_date) DO NOTHING",
            params![store, date],
        )
        .map_err(|error| db_error(port, error))?;
        let allocated: i64 = tx
            .query_row(
                "SELECT next_number FROM queue_counter WHERE store_id = ?1 AND business_date = ?2",
                params![store, date],
                |row| row.get(0),
            )
            .map_err(|error| db_error(port, error))?;
        tx.execute(
            "UPDATE queue_counter SET next_number = next_number + 1
             WHERE store_id = ?1 AND business_date = ?2",
            params![store, date],
        )
        .map_err(|error| db_error(port, error))?;
        tx.execute(
            "INSERT INTO queue_allocations (store_id, order_id, queue_number) VALUES (?1, ?2, ?3)",
            params![store, order, allocated],
        )
        .map_err(|error| db_error(port, error))?;
        allocated
    };

    tx.commit().map_err(|error| db_error(port, error))?;
    Ok(u64::try_from(number).unwrap_or(0))
}
