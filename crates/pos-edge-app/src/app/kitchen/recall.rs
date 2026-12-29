// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Bringing back a ticket bumped by mistake
//! ([ADR-0364](../../../../../docs/adr/0364-a-bumped-ticket-comes-back-for-a-minute.md)).

use std::collections::BTreeMap;

use pos_core::decision::Actor;
use pos_core::permission::Permission;
use pos_proto::ClockSource;
use pos_proto::events::KitchenTicketRecalled;
use pos_proto::ids::{OrderId, OrderLineId, StationId};
use pos_proto::time::Timestamp;

use crate::app::projection::RecallWindow;
use crate::app::records::attach_recalled;
use crate::app::{AppError, Edge, RecallView};
use crate::line_notes::NoteText;
use crate::store::EdgeStore;

impl<S: EdgeStore> Edge<S> {
    /// How long this store lets a bump be recalled, now.
    pub(in crate::app) fn recall_window(&self) -> RecallWindow {
        RecallWindow {
            now: self.clock.now(),
            seconds: self.session().kitchen.recall_seconds(),
        }
    }

    /// Brings back the lines bumped at `bumped_time` (`kitchen.ticket.recalled`), under the bump's
    /// own permission. One event a station, all in one transaction, as the bump's are.
    ///
    /// A line under another bump, under none, or voided since is left as it is: the answer is the
    /// same, so a second board recalling one ticket is told it is done, and a tap on an entry
    /// another board has used cannot undo a later bump.
    ///
    /// # Errors
    ///
    /// [`AppError::Domain`] if the actor lacks `sales.ticket.bump`; [`AppError::RecallTooLate`] if a
    /// line is still under that bump and can no longer be recalled; or [`AppError`] if the business
    /// date cannot be derived, the event cannot be encoded, or the store cannot be written.
    pub async fn recall_ticket(
        &self,
        actor: Actor,
        order_id: OrderId,
        station_id: StationId,
        order_line_ids: Vec<OrderLineId>,
        bumped_time: Timestamp,
    ) -> Result<RecallView, AppError> {
        let _turn = self.turn().await?;
        let ctx = self.decision_ctx(actor)?;
        ctx.require(Permission::BumpTicket)?;
        let by_station = self.still_under(
            &order_line_ids,
            bumped_time,
            station_id,
            self.recall_window(),
        )?;
        if !by_station.is_empty() {
            let told_ready = self.lock_projection().vendor_heard_ready(order_id);
            let mut envelopes = Vec::with_capacity(by_station.len());
            let mut messages = Vec::with_capacity(by_station.len());
            for (station_id, lines) in &by_station {
                let (envelope, mut message) = self.prepare(
                    &ctx,
                    &KitchenTicketRecalled {
                        order_id,
                        station_id: *station_id,
                        order_line_ids: lines.clone(),
                    },
                )?;
                let notes: Vec<(OrderLineId, NoteText)> = lines
                    .iter()
                    .filter_map(|line_id| self.line_note(*line_id).map(|note| (*line_id, note)))
                    .collect();
                attach_recalled(&mut message, &notes, told_ready);
                envelopes.push(envelope);
                messages.push(message);
            }
            self.append_and_publish(envelopes, messages).await?;
            let recalled: Vec<OrderLineId> = by_station.into_values().flatten().collect();
            self.lock_projection().mark_recalled(&recalled);
        }
        Ok(RecallView {
            order_id,
            order_line_ids,
        })
    }

    /// The named lines still under the bump at `bumped_time`, by the station each was fired to;
    /// refused where one of them can no longer be recalled.
    fn still_under(
        &self,
        order_line_ids: &[OrderLineId],
        bumped_time: Timestamp,
        station_id: StationId,
        window: RecallWindow,
    ) -> Result<BTreeMap<StationId, Vec<OrderLineId>>, AppError> {
        let projection = self.lock_projection();
        let mut by_station: BTreeMap<StationId, Vec<OrderLineId>> = BTreeMap::new();
        for line_id in order_line_ids {
            let Some(record) = projection.line(*line_id) else {
                continue;
            };
            if projection.bumped_lines.get(line_id) != Some(&bumped_time)
                || record.state == pos_proto::OrderLineState::Voided
            {
                continue;
            }
            if !projection.recallable(*line_id, window) {
                return Err(AppError::RecallTooLate);
            }
            let lines = by_station
                .entry(record.station_id.unwrap_or(station_id))
                .or_default();
            if !lines.contains(line_id) {
                lines.push(*line_id);
            }
        }
        Ok(by_station)
    }
}
