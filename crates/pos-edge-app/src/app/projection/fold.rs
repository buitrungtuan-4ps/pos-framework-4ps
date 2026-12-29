// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Rebuilding the projection from the event log at boot, folding each event into it, and how far
//! back retention may delete what the projection no longer needs.

use std::num::NonZeroU32;

use pos_core::billing;
use pos_ports::event_store::LogPosition;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    BillingBillMerged, BillingBillOpened, BillingBillRetaxed, BillingBillSettled, BillingBillSplit,
    BillingBillVoided, BillingCheckPrinted, BillingCompApplied, BillingDiscountApplied,
    BillingFeeWaived, BillingPaymentCaptured, BillingReceiptReprinted, CashDrawerDropped,
    CashDrawerPaidIn, CashDrawerPaidOut, CashShiftClosed, CashShiftCounted, CashShiftOpened,
    DataCustomFieldSet, DataCustomRecordChanged, DataSubjectErasureRefused, DataSubjectMasked,
    EventType, FiscalInvoiceIssued, FiscalInvoiceScheduled, InventoryItemRestored,
    InventoryItemSoldOut, KitchenTicketBumped, KitchenTicketRecalled, SalesOrderClosed,
    SalesOrderConfirmedByStaff, SalesOrderGuestsCounted, SalesOrderLineAdded,
    SalesOrderLineComponentVoided, SalesOrderLineFired, SalesOrderLineRemoved,
    SalesOrderLineRepriced, SalesOrderLineUpdated, SalesOrderLineVoided, SalesOrderOpened,
    SalesOrderRejectedByStaff, SalesTableClosed, SalesTableMerged, SalesTableOpened,
    SalesTableTransferred,
};
use pos_proto::ids::EventId;
use pos_proto::time::Timestamp;
use pos_proto::{BillState, ClockSource as _, PaymentMethod, ShiftState, TableState};

use crate::app::{
    AppError, BillRecord, CashMovement, Edge, LineRecord, Projection, ShiftRecord, StaffDecision,
    TakenPayment,
};
use crate::store::EdgeStore;

impl<S: EdgeStore> Edge<S> {
    /// The instant before which retention may delete a synced event
    /// ([ADR-0145](../../../../../docs/adr/0145-the-edge-keeps-events-until-synced-and-n-days-old.md)):
    /// the store's [`EdgeSession::event_log_days`](crate::app::EdgeSession::event_log_days) ago, or a day before the oldest business still
    /// open, whichever is earlier.
    ///
    /// The day's margin is for a clock that stepped: an event stamped a little before the order it
    /// belongs to opened must still survive. The store adds the two rules only it can apply (keep
    /// what is unsynced, keep the chain head); this is everything the projection knows.
    ///
    /// # Panics
    ///
    /// If the projection lock is poisoned — unreachable, as its critical section only reads.
    #[must_use]
    pub fn retention_horizon(&self, now: Timestamp) -> Timestamp {
        const DAY_MS: i64 = 86_400_000;
        let session = self.session();
        let now_ms = now.as_milliseconds_since_epoch();
        let aged = now_ms.saturating_sub(i64::from(session.event_log_days).saturating_mul(DAY_MS));
        let open = self
            .lock_projection()
            .oldest_open_work(&session)
            .map_or(i64::MAX, |began| {
                i64::try_from(began)
                    .unwrap_or(i64::MAX)
                    .saturating_sub(DAY_MS)
            });
        Timestamp::from_milliseconds_since_epoch(aged.min(open).max(0)).unwrap_or(Timestamp::EPOCH)
    }

    /// Drops from memory the orders that ended over two days before `now`, with their lines, bills
    /// and receipts, and answers how many. The event log keeps them for its own retention.
    ///
    /// # Errors
    ///
    /// [`AppError::StoreBusy`] if the command in progress does not finish.
    ///
    /// # Panics
    ///
    /// If the projection lock is poisoned.
    pub async fn forget_ended_orders(&self, now: Timestamp) -> Result<usize, AppError> {
        // A command may be between its read of a bill and its fold.
        let _turn = self.turn().await?;
        Ok(self.lock_projection().forget_ended(now))
    }

    /// Rebuilds the in-memory projection from the durable event log (P5 crash recovery).
    ///
    /// The log in the store is the truth; the projection is a cache. On boot the edge replays every
    /// event in the order the store committed it (ADR-0349 decision 9) and folds it back, so a committed sale — a seated table, a fired
    /// line, a settled bill with its receipt, an open shift and the cash it has taken — survives a
    /// restart, and only an *uncommitted* transaction is lost. Idempotent: replaying committed facts
    /// lands on the same state each time. Ids minted afterwards continue above the log's highest one.
    ///
    /// An e-invoice sequence also continues after the last number retention kept when it deleted the
    /// event that recorded it (ADR-0347).
    ///
    /// # Errors
    ///
    /// [`AppError::Port`] if the log cannot be read, or [`AppError::Encode`] if a stored event cannot
    /// be decoded (a corrupt log).
    pub async fn rebuild(&self) -> Result<(), AppError> {
        // A page large enough that a normal store's day is a handful of reads, small enough that the
        // batch and its decode stay bounded.
        let limit = NonZeroU32::new(512).unwrap_or(NonZeroU32::MIN);
        let mut after: Option<LogPosition> = None;
        let mut highest: Option<EventId> = None;
        let mut day = None;
        loop {
            let batch = self
                .store
                .read_committed(self.identity.store_id, after, limit)
                .await?;
            let Some(last) = batch.last() else { break };
            after = Some(last.position);
            let mut projection = self.lock_projection();
            for event in &batch {
                highest = highest.max(Some(event.envelope.event_id));
                Self::fold(&mut projection, &event.envelope)?;
            }
            // Once a replayed day, as of that day, so a replay holds no more than the store did then.
            // Never later than now: a clock that once ran ahead would forget the days still needed.
            if day != Some(last.envelope.business_date) {
                day = Some(last.envelope.business_date);
                let reached = last.envelope.event_time.min(self.clock.now());
                projection.forget_ended(reached);
            }
        }
        // The highest id, not the last one: a clock set back leaves lower ids after higher ones.
        if let Some(highest) = highest {
            self.resume_ids_after(highest.as_ulid());
        }
        let counters = self
            .receipts
            .invoice_counters(self.identity.store_id)
            .await?;
        let mut projection = self.lock_projection();
        for (symbol, last) in counters {
            projection.invoices.raise(symbol, last);
        }
        Ok(())
    }

    /// The two staff-decision arms of [`Self::fold`], lifted out to keep that function inside the
    /// line budget rather than by dropping the comments that explain it.
    ///
    /// Both payloads carry an `order_id` and nothing else the projection needs — the rejection's
    /// `reason_code_id` belongs to the audit trail, not to the hold, which only has to know that a
    /// decision was made and which way (ADR-0116).
    fn fold_staff_decision(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        let (order_id, decision) = if known == EventType::SalesOrderConfirmedByStaff {
            let event: SalesOrderConfirmedByStaff =
                envelope.data.decode().map_err(AppError::Encode)?;
            (event.order_id, StaffDecision::Confirmed)
        } else {
            let event: SalesOrderRejectedByStaff =
                envelope.data.decode().map_err(AppError::Encode)?;
            (event.order_id, StaffDecision::Rejected)
        };
        projection.record_staff_decision(order_id, decision);
        Ok(())
    }

    /// Whether a payment or a settle is of a bill that is not open, and so is not counted: a bill
    /// recorded paid twice counts once (ADR-0346 decision 6).
    fn pays_a_bill_not_open(
        projection: &Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<bool, AppError> {
        let bill_id = match known {
            EventType::BillingPaymentCaptured => {
                let event: BillingPaymentCaptured =
                    envelope.data.decode().map_err(AppError::Encode)?;
                event.bill_id
            }
            EventType::BillingBillSettled => {
                let event: BillingBillSettled = envelope.data.decode().map_err(AppError::Encode)?;
                event.bill_id
            }
            _ => return Ok(false),
        };
        let refused = !projection.takes_payment(bill_id);
        if refused {
            tracing::warn!(%bill_id, event_id = %envelope.event_id, "a payment of a bill that is not open was not counted");
        }
        Ok(refused)
    }

    /// Folds a bill's life back onto the projection: opened, paid into, settled.
    ///
    /// Extracted from [`fold`](Self::fold) so that match stays inside its line budget — it had
    /// reached exactly the ceiling, which is why adding the two void arms needed room made rather
    /// than found. The three arms belong together anyway: each one is the same bill moving on, and
    /// two of them also move the table it sits at.
    fn fold_billing(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        match known {
            EventType::BillingBillOpened => {
                let event: BillingBillOpened = envelope.data.decode().map_err(AppError::Encode)?;
                // The bill is recorded whether or not a table is found. A bill event names its
                // order, never a table (ADR-0093), and a counter order has none — while this arm
                // was inside `if let Some(table_id)`, a takeaway bill was dropped on every rebuild,
                // so a restart between opening and settling one lost it entirely and the guest
                // could not be charged.
                let table_id = projection.table_for_order(event.order_id);
                projection.open_bill_record(
                    event.bill_id,
                    BillRecord {
                        order_id: event.order_id,
                        table_id,
                        state: BillState::Open,
                        // Empty on a bill opened before the field existed, which `covered_lines`
                        // reads as "every unvoided line on the order" — what such a bill meant.
                        order_line_ids: event.order_line_ids,
                        discount: None,
                        comp: None,
                        // Empty on a bill opened before the field existed: it charges no fee, which
                        // is what it charged when it was opened.
                        fee_wholes: billing::fee_wholes(&event.fee_rules),
                        fee_rules: event.fee_rules,
                        // A waive is its own event, folded after this one.
                        waived_fee_ids: Vec::new(),
                        tax_terms: event.tax_terms,
                    },
                );
                if let Some(table_id) = table_id {
                    projection.set_table(table_id, TableState::AwaitingPayment);
                }
            }
            EventType::BillingPaymentCaptured => {
                let event: BillingPaymentCaptured =
                    envelope.data.decode().map_err(AppError::Encode)?;
                // Only a captured payment moves money (ADR-0230 decision 5).
                if !projection.fold_card_outcome(&event) {
                    return Ok(());
                }
                // Only cash reaches the drawer, and the roll-up is the reason payments are evented. The
                // payment names its drawer's shift on its envelope (ADR-0167 decision 5); one
                // written without one went to the store's drawer's.
                let shift = envelope.shift_id.or(projection.open_shift_of(None));
                if event.method.known() == PaymentMethod::Cash {
                    projection.collect_cash(shift, event.applied_to_bill)?;
                }
                projection.record_tender(
                    shift,
                    event.bill_id,
                    event.method.known(),
                    event.applied_to_bill,
                )?;
                // A part payment's drawer is held open until its bill settles (ADR-0220); a
                // payment whose settle follows in the same transaction is dropped again at once.
                projection.record_part_payment(event.bill_id, shift);
                projection
                    .record_taken(event.bill_id, TakenPayment::of(&event, envelope.event_time));
            }
            EventType::BillingBillSettled => {
                let event: BillingBillSettled = envelope.data.decode().map_err(AppError::Encode)?;
                projection.fold_settle(
                    &event,
                    envelope.shift_id,
                    envelope.business_date,
                    envelope.event_time,
                )?;
            }
            EventType::BillingReceiptReprinted => {
                let event: BillingReceiptReprinted =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.record_copy(event.bill_id, event.copy_number);
            }
            _ => Self::fold_adjustment(projection, envelope, known)?,
        }
        Ok(())
    }

    /// Folds what changes an open bill's figures without paying it: a reduction, a fee waived, and rates
    /// taken again.
    fn fold_adjustment(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        match known {
            EventType::BillingDiscountApplied => {
                let event: BillingDiscountApplied =
                    envelope.data.decode().map_err(AppError::Encode)?;
                // Rebuilt from the log rather than from a stored total, so a store that restarts
                // mid-service quotes the guest the reduced figure it already quoted them. Without
                // this arm a discount survived the commit and vanished on the next boot — and the
                // bill would settle at full price with the guest holding a receipt that said
                // otherwise.
                projection
                    .add_reduction(event.bill_id, event.kind.known(), event.amount)
                    .map_err(AppError::Domain)?;
            }
            EventType::BillingBillRetaxed => {
                let event: BillingBillRetaxed = envelope.data.decode().map_err(AppError::Encode)?;
                projection.set_bill_rates(event.bill_id, event.tax_rates);
            }
            EventType::BillingFeeWaived => {
                let event: BillingFeeWaived = envelope.data.decode().map_err(AppError::Encode)?;
                // So a restart charges what the till showed: the fee stays off the bill.
                projection.waive_fee_record(event.bill_id, event.fee_id);
            }
            // Unreachable: `fold` delegates only the arms above and `fold_billing`'s own.
            _ => {}
        }
        Ok(())
    }

    /// Folds a split or a merge back onto the projection
    /// ([ADR-0128](../../../../../docs/adr/0128-a-bill-splits-and-merges.md)), with what each does to the
    /// bills' fees (ADR-0159 decision 6). Extracted from [`fold`](Self::fold) to keep it inside its
    /// line budget, as [`Self::fold_void`] was.
    fn fold_regroup(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        if known == EventType::BillingBillSplit {
            let event: BillingBillSplit = envelope.data.decode().map_err(AppError::Encode)?;
            // Each part's own `billing.bill.opened`, in the same transaction, folded its lines and
            // its share of each fee; it takes its source's wholes and waived fees here.
            projection.inherit_fees(event.source_bill_id, &event.resulting_bill_ids);
            // And its share of the source's discount and comp (`pos-spec.md` §14.3).
            projection
                .inherit_reductions(event.source_bill_id, &event.resulting_bill_ids)
                .map_err(AppError::Domain)?;
            projection.set_bill_state(event.source_bill_id, BillState::Split);
            return Ok(());
        }
        let event: BillingBillMerged = envelope.data.decode().map_err(AppError::Encode)?;
        // The target takes their lines, rebuilt from what each bill already records rather than from
        // a field on this event: a bill covers lines from the moment it exists, and carrying the
        // union here too would make the same fact true in two places.
        let mut lines = projection
            .bill(event.target_bill_id)
            .map(|target| target.order_line_ids)
            .unwrap_or_default();
        // The fees from what each bill holds, in the event's order, as the merge decided them.
        if let Some(fees) = projection.merged_fees(event.target_bill_id, &event.merged_bill_ids)? {
            projection.set_bill_fees(event.target_bill_id, fees);
        }
        // And what was taken off each, as the merge took it.
        projection
            .absorb_reductions(event.target_bill_id, &event.merged_bill_ids)
            .map_err(AppError::Domain)?;
        for absorbed_id in event.merged_bill_ids {
            if let Some(absorbed) = projection.bill(absorbed_id) {
                lines.extend(absorbed.order_line_ids);
            }
            projection.set_bill_state(absorbed_id, BillState::Merged);
        }
        lines.sort_unstable();
        lines.dedup();
        projection.set_bill_lines(event.target_bill_id, lines);
        Ok(())
    }

    /// Folds a void back onto the projection — a line's or a bill's.
    ///
    /// Extracted from [`fold`](Self::fold) to keep it inside its line budget, the same way
    /// `fold_staff_decision` was. Both events had **no arm at all** before roadmap B2.2, so a box
    /// that restarted after a void came back believing the line was still fired and the bill still
    /// open: it would have re-fired the line to the kitchen and charged for a bill somebody
    /// cancelled.
    fn fold_void(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        if known == EventType::SalesOrderLineVoided {
            let event: SalesOrderLineVoided = envelope.data.decode().map_err(AppError::Encode)?;
            projection
                .void_line_record(event.order_line_id)
                .map_err(AppError::Domain)?;
        } else if known == EventType::SalesOrderLineComponentVoided {
            // One component of a combo off the line (ADR-0295 decision 9).
            let event: SalesOrderLineComponentVoided =
                envelope.data.decode().map_err(AppError::Encode)?;
            projection.void_component(
                event.order_line_id,
                (event.menu_item_id, event.modifier_group_id),
                event.amount_delta,
            );
        } else if known == EventType::SalesOrderLineRemoved {
            // A line never sent, taken off the order (ADR-0263): it ends where a void does.
            let event: SalesOrderLineRemoved = envelope.data.decode().map_err(AppError::Encode)?;
            projection.remove_line(event.order_line_id);
        } else {
            let event: BillingBillVoided = envelope.data.decode().map_err(AppError::Encode)?;
            if projection.is_voided(event.bill_id) {
                tracing::warn!(bill_id = %event.bill_id, "a second void of one bill was not counted");
                return Ok(());
            }
            // A paid bill's void gives its cash back from the drawer the void was stamped with
            // (ADR-0184 decision 6); an unpaid one's moves no money.
            // A bill voided before it settled with payments taken towards it gives them back too
            // (ADR-0220 decision 4).
            if projection.is_settled(event.bill_id) || projection.paid(event.bill_id).is_some() {
                projection
                    .void_settled_record(event.bill_id, envelope.shift_id)
                    .map_err(AppError::Domain)?;
            } else {
                projection.void_bill_record(event.bill_id);
            }
        }
        Ok(())
    }

    /// The `sales.order.opened` arm of [`Self::fold`], lifted out to keep that function inside its
    /// line budget.
    fn fold_order_opened(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
    ) -> Result<(), AppError> {
        let event: SalesOrderOpened = envelope.data.decode().map_err(AppError::Encode)?;
        // An unrecognised channel from a newer sender is recorded as "no answer" rather
        // than failing the whole replay: a box that cannot rebuild does not trade, and a
        // guessed variant would tax a bill at a rate nobody chose.
        projection.open_order_origin(event.order_id, event.channel.require().ok(), event.table_id);
        projection.record_opened(event.order_id, event.guest_count, event.package_version_id);
        projection.record_opening_act(event.order_id, event.opened_by_action_id);
        projection.record_recipient(event.order_id, event.subject_id);
        projection.record_vendor(event.order_id, event.vendor_id);
        projection.record_sale_tokens(event.order_id, event.order_type, event.sale_source);
        projection.record_tab(event.order_id, event.tab_number);
        projection.record_opener(event.order_id, envelope.employee_id);
        // A waiter's order already sat down on its `sales.table.opened`; a guest's has no
        // other record of its table (`seat_guest_order`). Seating either twice is a no-op.
        if let Some(table_id) = event.table_id {
            projection.seat_guest_order(table_id, event.order_id);
        }
        Ok(())
    }

    /// Replays a guest count recorded on a seated table's open order (ADR-0254): the latest wins.
    fn fold_guests_counted(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
    ) -> Result<(), AppError> {
        let event: SalesOrderGuestsCounted = envelope.data.decode().map_err(AppError::Encode)?;
        projection.record_guest_count(event.order_id, event.guest_count);
        Ok(())
    }

    /// Replays an order that ended owing nothing: a table released with nothing sold on it
    /// ([`Edge::release_table`]), or a guest order staff refused.
    fn fold_order_closed(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
    ) -> Result<(), AppError> {
        let event: SalesOrderClosed = envelope.data.decode().map_err(AppError::Encode)?;
        projection.close_order(event.order_id);
        Ok(())
    }

    /// Replays guests moving to another table: the table they left waits to be cleared, and the one
    /// they moved to is seated with their order ([`Edge::transfer_table`]).
    fn fold_transfer(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
    ) -> Result<(), AppError> {
        let event: SalesTableTransferred = envelope.data.decode().map_err(AppError::Encode)?;
        projection.set_table(event.from_table_id, TableState::NeedsCleaning);
        projection.set_table(event.to_table_id, TableState::Occupied);
        projection.move_order(event.order_id, event.from_table_id, event.to_table_id);
        Ok(())
    }

    /// Folds one logged event back into the projection during [`Self::rebuild`].
    ///
    /// The reverse of what each command emits, without re-deciding: the events already happened, so
    /// this trusts them. Events the projection does not track — and unknown types from a newer
    /// writer — are skipped, which is what keeps a forward-compatible log replayable.
    fn fold(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
    ) -> Result<(), AppError> {
        let Some(known) = envelope.event_type.known() else {
            return Ok(());
        };
        match known {
            EventType::SalesTableOpened
            | EventType::SalesTableClosed
            | EventType::SalesTableMerged => Self::fold_table(projection, envelope, known)?,
            EventType::SalesOrderOpened => Self::fold_order_opened(projection, envelope)?,
            EventType::SalesOrderConfirmedByStaff | EventType::SalesOrderRejectedByStaff => {
                Self::fold_staff_decision(projection, envelope, known)?;
            }
            EventType::SalesOrderClosed => Self::fold_order_closed(projection, envelope)?,
            EventType::SalesOrderGuestsCounted => Self::fold_guests_counted(projection, envelope)?,
            EventType::SalesTableTransferred => Self::fold_transfer(projection, envelope)?,
            EventType::SalesOrderLineAdded
            | EventType::SalesOrderLineFired
            | EventType::SalesOrderLineUpdated
            | EventType::SalesOrderLineRepriced => Self::fold_line(projection, envelope, known)?,
            EventType::SalesOrderLineVoided
            | EventType::SalesOrderLineRemoved
            | EventType::SalesOrderLineComponentVoided
            | EventType::BillingBillVoided => Self::fold_void(projection, envelope, known)?,
            EventType::BillingBillOpened
            | EventType::BillingPaymentCaptured
            | EventType::BillingBillSettled
            | EventType::BillingReceiptReprinted
            | EventType::BillingDiscountApplied
            | EventType::BillingBillRetaxed
            | EventType::BillingFeeWaived => {
                if !Self::pays_a_bill_not_open(projection, envelope, known)? {
                    Self::fold_billing(projection, envelope, known)?;
                }
            }
            // A split's source and a merge's absorbed bills are terminal, and a store that replayed
            // its log without them would reopen a bill somebody has already been charged for
            // through its parts (ADR-0128 decision 10). Each part's own `billing.bill.opened`, in
            // the same transaction, folds the lines it covers; the split adds its fees' wholes.
            EventType::BillingCheckPrinted => {
                // A printed check's marker (ADR-0218 decision 2), at the instant it printed.
                let event: BillingCheckPrinted =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.record_check(
                    event.order_id,
                    event.bill_id,
                    envelope.event_time,
                    event.total_due,
                    event.copy,
                );
            }
            EventType::BillingBillSplit | EventType::BillingBillMerged => {
                Self::fold_regroup(projection, envelope, known)?;
            }
            EventType::CashShiftOpened
            | EventType::CashShiftCounted
            | EventType::CashShiftClosed => Self::fold_shift(projection, envelope, known)?,
            EventType::CashDrawerPaidIn
            | EventType::CashDrawerPaidOut
            | EventType::CashDrawerDropped => {
                Self::fold_movement(projection, envelope, known)?;
            }
            EventType::BillingCompApplied => {
                let event: BillingCompApplied = envelope.data.decode().map_err(AppError::Encode)?;
                projection.apply_comp(&event).map_err(AppError::Domain)?;
            }
            EventType::KitchenTicketBumped => {
                let event: KitchenTicketBumped =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.mark_bumped(&event.order_line_ids, envelope.event_time);
            }
            EventType::KitchenTicketRecalled => {
                let event: KitchenTicketRecalled =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.mark_recalled(&event.order_line_ids);
            }
            EventType::InventoryItemSoldOut | EventType::InventoryItemRestored => {
                Self::fold_sold_out(projection, envelope, known)?;
            }
            EventType::DataCustomFieldSet
            | EventType::DataCustomRecordChanged
            | EventType::DataSubjectMasked
            | EventType::DataSubjectErasureRefused => {
                Self::fold_custom_data(projection, envelope, known)?;
            }
            EventType::FiscalInvoiceIssued
            | EventType::FiscalInvoiceScheduled
            | EventType::FiscalCorrectionRequested
            | EventType::FiscalCorrectionDecided
            | EventType::FiscalInvoiceNumbered => {
                Self::fold_fiscal(projection, envelope, known)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Folds a custom value set (ADR-0194), and what this store answered to an erasure (ADR-0206,
    /// ADR-0359).
    fn fold_custom_data(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        match known {
            EventType::DataCustomFieldSet => {
                let event: DataCustomFieldSet = envelope.data.decode().map_err(AppError::Encode)?;
                projection.fold_custom_field_set(&event);
            }
            EventType::DataCustomRecordChanged => {
                let event: DataCustomRecordChanged =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.fold_custom_record(&event);
            }
            EventType::DataSubjectMasked => {
                let event: DataSubjectMasked = envelope.data.decode().map_err(AppError::Encode)?;
                projection.fold_subject_masked(&event);
            }
            EventType::DataSubjectErasureRefused => {
                let event: DataSubjectErasureRefused =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.fold_erasure_refused(&event);
            }
            _ => {}
        }
        Ok(())
    }

    /// Folds an e-invoice issued or scheduled (ADR-0225, ADR-0229), and a correction requested or
    /// decided (ADR-0250), lifted out of [`Self::fold`] to keep that function inside its line budget.
    fn fold_fiscal(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        if known == EventType::FiscalCorrectionRequested {
            let event: pos_proto::events::FiscalCorrectionRequested =
                envelope.data.decode().map_err(AppError::Encode)?;
            projection.invoices.fold_requested(&event.request);
        } else if known == EventType::FiscalCorrectionDecided {
            let event: pos_proto::events::FiscalCorrectionDecided =
                envelope.data.decode().map_err(AppError::Encode)?;
            projection.invoices.fold_decided(&event.decision);
        } else if known == EventType::FiscalInvoiceNumbered {
            let event: pos_proto::events::FiscalInvoiceNumbered =
                envelope.data.decode().map_err(AppError::Encode)?;
            projection.invoices.fold_numbered(&event.number);
        } else if known == EventType::FiscalInvoiceIssued {
            let event: FiscalInvoiceIssued = envelope.data.decode().map_err(AppError::Encode)?;
            projection
                .invoices
                .fold(&event, envelope.event_id, envelope.event_time);
        } else {
            let event: FiscalInvoiceScheduled = envelope.data.decode().map_err(AppError::Encode)?;
            // Who settled the bill, whom its issue is recorded against when it falls due.
            let settled_by = pos_core::decision::Actor {
                employee_id: envelope
                    .employee_id
                    .unwrap_or(pos_proto::ids::EmployeeId::new(pos_proto::ulid::Ulid::NIL)),
                device_id: envelope.device_id,
            };
            projection.invoices.fold_scheduled(&event, settled_by);
        }
        Ok(())
    }

    /// Replays a table seated, cleared, or merged into another: the tables a waiter works.
    fn fold_table(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        match known {
            EventType::SalesTableOpened => {
                let event: SalesTableOpened = envelope.data.decode().map_err(AppError::Encode)?;
                projection.set_table(event.table_id, TableState::Occupied);
                projection.open_order(event.table_id, event.order_id);
            }
            EventType::SalesTableClosed => {
                let event: SalesTableClosed = envelope.data.decode().map_err(AppError::Encode)?;
                projection.set_table(event.table_id, TableState::Free);
            }
            EventType::SalesTableMerged => {
                let event: SalesTableMerged = envelope.data.decode().map_err(AppError::Encode)?;
                projection.merge_order(event.target_order_id, event.merged_order_id);
            }
            // Unreachable: `fold` delegates only the arms above.
            _ => {}
        }
        Ok(())
    }

    /// Replays a line added to an order, fired to the kitchen, or changed in quantity.
    fn fold_line(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        match known {
            EventType::SalesOrderLineAdded => {
                let event: SalesOrderLineAdded =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.add_line(event.order_line_id, LineRecord::from(event));
            }
            EventType::SalesOrderLineFired => {
                let event: SalesOrderLineFired =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.fold_fired(event.order_line_id, event.fire_time, event.station_id);
            }
            EventType::SalesOrderLineUpdated => {
                let event: SalesOrderLineUpdated =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.set_line_quantity(event.order_line_id, event.quantity, event.line_total);
            }
            EventType::SalesOrderLineRepriced => {
                let event: SalesOrderLineRepriced =
                    envelope.data.decode().map_err(AppError::Encode)?;
                projection.reprice_line(event.order_line_id, event.unit_price, event.line_total);
            }
            // Unreachable: `fold` delegates only the arms above.
            _ => {}
        }
        Ok(())
    }

    /// Replays a cash shift opened, counted, or closed.
    fn fold_shift(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        match known {
            EventType::CashShiftOpened => {
                let event: CashShiftOpened = envelope.data.decode().map_err(AppError::Encode)?;
                // A shift that names no till is the store's one drawer's, as every shift was
                // before a till had its own (ADR-0167 decision 5).
                let mut record = ShiftRecord::opened(
                    event.opening_float,
                    event.opening_float.currency_code,
                    (event.terminal_device_id, event.assigned_employee_id),
                    envelope.event_time,
                    envelope.business_date,
                );
                record.float_breakdown = pos_core::cash_count::CountBreakdown {
                    denomination_counts: event.denomination_counts,
                    uncounted_amount: event.uncounted_amount,
                };
                record.handed_over_from = event.handed_over_from_shift_id;
                projection.open_shift_record(event.opened_shift_id, record);
            }
            EventType::CashShiftCounted => {
                let event: CashShiftCounted = envelope.data.decode().map_err(AppError::Encode)?;
                projection.record_shift_count(
                    event.counted_shift_id,
                    event.counted_amount,
                    pos_core::cash_count::CountBreakdown {
                        denomination_counts: event.denomination_counts,
                        uncounted_amount: event.uncounted_amount,
                    },
                    ShiftState::Counted,
                );
            }
            EventType::CashShiftClosed => {
                let event: CashShiftClosed = envelope.data.decode().map_err(AppError::Encode)?;
                projection.close_shift_record(event.closed_shift_id);
            }
            // Unreachable: `fold` delegates only the arms above.
            _ => {}
        }
        Ok(())
    }

    /// A paid in or a paid out, on the shift its envelope names (ADR-0165 decision 2), so a box that
    /// restarts mid-shift expects the drawer a running one does. The envelope is the authority on
    /// the shift: a movement is only ever recorded while one is open, and the fallback to the shift
    /// open now is for a record written without one, which nothing writes.
    fn fold_movement(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        let (movement, amount) = if known == EventType::CashDrawerPaidIn {
            let event: CashDrawerPaidIn = envelope.data.decode().map_err(AppError::Encode)?;
            (CashMovement::PaidIn, event.amount)
        } else if known == EventType::CashDrawerDropped {
            let event: CashDrawerDropped = envelope.data.decode().map_err(AppError::Encode)?;
            (CashMovement::Dropped, event.amount)
        } else {
            let event: CashDrawerPaidOut = envelope.data.decode().map_err(AppError::Encode)?;
            (CashMovement::PaidOut, event.amount)
        };
        if let Some(shift_id) = envelope.shift_id.or(projection.open_shift_of(None)) {
            projection.record_movement(shift_id, movement, amount)?;
        }
        Ok(())
    }

    /// An item staff marked sold out, or brought back: the in-store 86 a restart must keep.
    fn fold_sold_out(
        projection: &mut Projection,
        envelope: &EventEnvelope<RawPayload>,
        known: EventType,
    ) -> Result<(), AppError> {
        if known == EventType::InventoryItemSoldOut {
            let event: InventoryItemSoldOut = envelope.data.decode().map_err(AppError::Encode)?;
            projection.set_sold_out(event.menu_item_id, true);
        } else {
            let event: InventoryItemRestored = envelope.data.decode().map_err(AppError::Encode)?;
            projection.set_sold_out(event.menu_item_id, false);
        }
        Ok(())
    }
}
