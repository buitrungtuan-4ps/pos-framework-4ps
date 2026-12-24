// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A fire's order checks: one slip per order among the lines one call fired, after their kitchen
//! tickets, where the store's print bindings ask for one
//! ([ADR-0297](../../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 1). A store with no such binding prints none, and its answers carry no
//! `order_check_print`.

use pos_ports::event_store::EventStore;
use pos_proto::ids::{DeviceId, EventId, OrderId};

use crate::app::{Edge, LineView};
use crate::printing::{FiredOrder, PrintOutcome, Printers, TillPrinting, short_reference};

/// Prints an order check for each order among `views`' fired lines, at the till `device` is (the
/// store's choices when no person's device fired them), and answers what came of each order's.
/// An order whose check the bindings do not print is left out.
///
/// The fire's first line of each order keys its copies' job ids, so a retried fire, which answers
/// the same lines, prints each copy once.
pub(crate) async fn print_order_checks<S>(
    printers: &Printers,
    edge: &Edge<S>,
    device: Option<DeviceId>,
    views: &[LineView],
) -> Vec<(OrderId, PrintOutcome)>
where
    S: EventStore,
{
    let session = edge.session();
    let till = match device {
        Some(device) => printers.till_for(&session, device).await,
        None => TillPrinting::STORE,
    };
    let mut orders: Vec<OrderId> = Vec::new();
    for view in views.iter().filter(|view| view.fired.is_some()) {
        if !orders.contains(&view.order_id) {
            orders.push(view.order_id);
        }
    }
    let mut outcomes = Vec::new();
    for order_id in orders {
        let fired: Vec<&LineView> = views
            .iter()
            .filter(|view| view.order_id == order_id && view.fired.is_some())
            .collect();
        let notes: Vec<_> = fired
            .iter()
            .map(|view| edge.line_note(view.order_line_id))
            .collect();
        let lines: Vec<_> = fired
            .iter()
            .zip(&notes)
            .filter_map(|(view, note)| view.fired.as_ref().map(|line| (line, note.as_ref())))
            .collect();
        let Some(first) = fired.first() else {
            continue;
        };
        let reference = short_reference(&order_id.to_string());
        let table = session
            .floor
            .tables()
            .find(|table| edge.order_for_table(table.table_id) == Some(order_id))
            .map(|table| table.label.as_str().to_owned());
        let order = FiredOrder {
            store_id: edge.store_id(),
            job_id: EventId::new(first.order_line_id.as_ulid()),
            reference: &reference,
            table: table.as_deref(),
            lines: &lines,
            channel: edge.order_sales_channel(order_id),
        };
        if let Some(outcome) = printers
            .print_planned_order_check(&session, &till, &order)
            .await
        {
            outcomes.push((order_id, outcome));
        }
    }
    outcomes
}
