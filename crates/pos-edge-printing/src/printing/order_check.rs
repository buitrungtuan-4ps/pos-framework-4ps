// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order check: every line of one fire on one slip, for the pass or a runner
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 1).
//!
//! A kitchen ticket is one line at one station; the pass needs the whole fire, to know when a table's
//! food is all up. The slip names the order and its table, then lists each fired line under the
//! station that makes it, exactly as that station's ticket prints it. It carries no price and no
//! buyer: it is the kitchen's paper, not the guest's.

use pos_ports::printer::{PrintBlock, PrintDocument, TextStyle};
use pos_proto::ids::StationId;

use crate::app::{EdgeSession, FiredLine};
use crate::line_notes::NoteText;
use crate::paper_labels::PaperLabels;
use crate::printing::documents::centred;
use crate::printing::tickets::{TicketLine, line_blocks, ticket_line};

/// One station's part of an order check: its name and the lines of the fire it makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderCheckStation {
    /// The station's name as the store's plan spells it.
    pub station: String,
    /// The lines fired to it, in the order they were fired.
    pub lines: Vec<TicketLine>,
}

/// The order check for one fire: the heading, the table (when the order has one) and the order's
/// short `reference`, then each station's name with its lines under it.
///
/// The table leads, double-size, because a runner reads it from across the pass; the reference
/// follows so two orders at one table are told apart. A line prints as on its kitchen ticket.
#[must_use]
pub fn order_check_document(
    reference: &str,
    table: Option<&str>,
    stations: &[OrderCheckStation],
    labels: &PaperLabels,
) -> PrintDocument {
    let heading = |line: String, double_size: bool| PrintBlock::Text {
        line,
        style: TextStyle {
            emphasised: true,
            double_size,
            centred: false,
        },
    };
    let mut blocks = vec![centred(labels.order_check, true)];
    if let Some(table) = table {
        blocks.push(heading(table.to_owned(), true));
    }
    blocks.push(heading(format!("#{reference}"), table.is_none()));
    for station in stations {
        blocks.push(PrintBlock::Feed { lines: 1 });
        blocks.push(heading(format!("[{}]", station.station), false));
        for line in &station.lines {
            blocks.extend(line_blocks(line, labels));
        }
    }
    blocks.push(PrintBlock::Cut);
    PrintDocument { blocks }
}

/// The lines of one fire grouped under their stations, in the order each station first appears,
/// each line named in `language` as its ticket names it ([`ticket_line`]).
///
/// A station the plan does not name prints its identifier rather than a blank, for the reason an
/// unnamed item does: a runner can still match the slip to a screen.
#[must_use]
pub fn order_check_stations(
    session: &EdgeSession,
    fired: &[(&FiredLine, Option<&NoteText>)],
    language: Option<&str>,
) -> Vec<OrderCheckStation> {
    let mut grouped: Vec<(StationId, OrderCheckStation)> = Vec::new();
    for (line, note) in fired {
        let ticket = ticket_line(session, line, *note, language);
        if let Some((_, station)) = grouped.iter_mut().find(|(id, _)| *id == line.station_id) {
            station.lines.push(ticket);
            continue;
        }
        let station = session.stations.station(line.station_id).map_or_else(
            || line.station_id.to_string(),
            |station| station.name.as_str().to_owned(),
        );
        grouped.push((
            line.station_id,
            OrderCheckStation {
                station,
                lines: vec![ticket],
            },
        ));
    }
    grouped.into_iter().map(|(_, station)| station).collect()
}
