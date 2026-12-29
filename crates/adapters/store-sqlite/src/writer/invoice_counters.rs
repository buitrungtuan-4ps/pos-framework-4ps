// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The last e-invoice number under each symbol, kept when retention deletes the events that recorded
//! it ([ADR-0347](../../../../../docs/adr/0347-an-invoice-sequence-outlives-the-events-that-recorded-it.md)).

use pos_ports::{PortError, PortName};
use pos_proto::einvoice::InvoiceSymbol;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{EventType, FiscalInvoiceIssued, FiscalInvoiceNumbered};
use pos_proto::ids::StoreId;
use rusqlite::{Connection, ToSql, params};

use super::db_error;

/// Raises each symbol's counter to the highest number recorded by the events `range` selects, which
/// the caller deletes in the same transaction. `range` is the rest of a `WHERE` on `events` after the
/// store, its parameters numbered from `?2`.
///
/// # Errors
///
/// [`PortError`] if the store cannot be read or written, or an invoice event cannot be decoded: its
/// number would be lost, so the caller deletes nothing.
pub(super) fn keep_numbers(
    tx: &Connection,
    store_id: StoreId,
    range: &str,
    bounds: &[&dyn ToSql],
) -> Result<(), PortError> {
    let port = PortName::EventStore;
    let store = store_id.to_string();
    let issued = EventType::FiscalInvoiceIssued.as_str();
    let numbered = EventType::FiscalInvoiceNumbered.as_str();
    let envelopes: Vec<String> = {
        let mut statement = tx
            .prepare(&format!(
                "SELECT envelope FROM events WHERE store_id = ?1 AND {range}
                 AND json_extract(envelope, '$.event_type') IN ('{issued}', '{numbered}')"
            ))
            .map_err(|error| db_error(port, error))?;
        let mut all: Vec<&dyn ToSql> = vec![&store];
        all.extend_from_slice(bounds);
        let rows = statement
            .query_map(all.as_slice(), |row| row.get(0))
            .map_err(|error| db_error(port, error))?;
        rows.collect::<Result<_, _>>()
            .map_err(|error| db_error(port, error))?
    };
    for text in envelopes {
        if let Some((symbol, sequence)) = number_of(&text)? {
            tx.execute(
                "INSERT INTO invoice_counters (store_id, symbol, last_sequence) VALUES (?1, ?2, ?3)
                 ON CONFLICT (store_id, symbol)
                 DO UPDATE SET last_sequence = max(last_sequence, excluded.last_sequence)",
                params![store, symbol.as_str(), i64::from(sequence)],
            )
            .map_err(|error| db_error(port, error))?;
        }
    }
    Ok(())
}

/// The symbol and number an invoice event recorded, or `None` for one still waiting for its number
/// (ADR-0251).
fn number_of(envelope: &str) -> Result<Option<(InvoiceSymbol, u32)>, PortError> {
    let unreadable = |detail: String| {
        PortError::internal(
            PortName::EventStore,
            format!("an invoice event cannot be read: {detail}"),
        )
    };
    let envelope: EventEnvelope<RawPayload> =
        serde_json::from_str(envelope).map_err(|error| unreadable(error.to_string()))?;
    if envelope.event_type.known() == Some(EventType::FiscalInvoiceNumbered) {
        let numbered: FiscalInvoiceNumbered = envelope
            .data
            .decode()
            .map_err(|error| unreadable(error.to_string()))?;
        return Ok(numbered.number.symbol_and_sequence());
    }
    let issued: FiscalInvoiceIssued = envelope
        .data
        .decode()
        .map_err(|error| unreadable(error.to_string()))?;
    let invoice = issued.invoice;
    Ok((!invoice.number_pending()).then_some((invoice.invoice_symbol, invoice.invoice_sequence)))
}

/// Every symbol's last number that retention kept for a store.
///
/// # Errors
///
/// [`PortError`] if the store cannot be read.
pub(super) fn read_counters(
    conn: &Connection,
    store_id: StoreId,
) -> Result<Vec<(InvoiceSymbol, u32)>, PortError> {
    let port = PortName::EventStore;
    let mut statement = conn
        .prepare("SELECT symbol, last_sequence FROM invoice_counters WHERE store_id = ?1")
        .map_err(|error| db_error(port, error))?;
    let rows = statement
        .query_map(params![store_id.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?))
        })
        .map_err(|error| db_error(port, error))?;
    let mut counters = Vec::new();
    for row in rows {
        let (symbol, last) = row.map_err(|error| db_error(port, error))?;
        let symbol = InvoiceSymbol::parse(&symbol).ok_or_else(|| {
            PortError::internal(port, "an invoice counter's symbol cannot be read")
        })?;
        counters.push((symbol, last));
    }
    Ok(counters)
}
