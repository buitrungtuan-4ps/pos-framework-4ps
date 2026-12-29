// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the projection remembers about orders and their lines, where an order came from, and where
//! it stands with staff.

use pos_core::billing::{BillLine, ClassBase};
use pos_core::menu::{allocate_by_weight, without_component};
use pos_proto::events::BillTaxTerms;
use pos_proto::events::SalesOrderLineAdded;
use pos_proto::ids::{
    BillId, CourseId, MenuItemId, OrderId, OrderLineId, StationId, TableId, TaxClassId,
};
use pos_proto::locale::TaxRateTable;
use pos_proto::menu::{ComboComponentShare, LineTaxPart, ModifierChoice};
use pos_proto::money::Money;
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::time::Timestamp;
use pos_proto::{OrderLineState, SalesChannel};

use crate::fanout::ServerMessage;
use crate::line_notes::NoteText;

/// Puts a line's guest note on the frame that tells the store's devices about it (ADR-0157).
///
/// The frame's payload is a copy of the event made for the fan-out; the event appended to the log is
/// encoded separately and never carries the text.
pub(in crate::app) fn attach_note(message: &mut ServerMessage, note: &NoteText) {
    if let ServerMessage::Event {
        payload: serde_json::Value::Object(fields),
        ..
    } = message
    {
        fields.insert(
            "note".to_owned(),
            serde_json::Value::String(note.as_str().to_owned()),
        );
    }
}

/// Puts the time of a bump on the frame that tells the boards about it, so each names the same time
/// when it brings the ticket back (ADR-0364 decision 5). The log has it as the event's own time.
pub(in crate::app) fn attach_bumped_time(message: &mut ServerMessage, at: Timestamp) {
    if let ServerMessage::Event {
        payload: serde_json::Value::Object(fields),
        ..
    } = message
        && let Ok(at) = serde_json::to_value(at)
    {
        fields.insert("bumped_time".to_owned(), at);
    }
}

/// Puts on a recall's frame what the boards need beside its lines: their guest notes, by line id,
/// and whether the order's delivery vendor was told it was ready (ADR-0364 decisions 8 and 10). As
/// with [`attach_note`], the event in the log never carries them.
pub(in crate::app) fn attach_recalled(
    message: &mut ServerMessage,
    notes: &[(OrderLineId, NoteText)],
    told_ready: bool,
) {
    if let ServerMessage::Event {
        payload: serde_json::Value::Object(fields),
        ..
    } = message
    {
        if !notes.is_empty() {
            let texts = notes
                .iter()
                .map(|(line_id, note)| (line_id.to_string(), note.as_str().into()))
                .collect();
            fields.insert("notes".to_owned(), serde_json::Value::Object(texts));
        }
        if told_ready {
            fields.insert("told_ready".to_owned(), true.into());
        }
    }
}

/// One live order as [`Edge::live_orders`] copies it out of the projection, before the lock is
/// released and the view is assembled.
pub(in crate::app) struct LiveSnapshot {
    pub(in crate::app) order_id: OrderId,
    pub(in crate::app) table_id: Option<TableId>,
    pub(in crate::app) bill_id: Option<BillId>,
    pub(in crate::app) open_bill_ids: Vec<BillId>,
    pub(in crate::app) sales_channel: Option<SalesChannel>,
    pub(in crate::app) guest_count: Option<u16>,
    /// The vendor a delivery order came through (ADR-0248 decision 5).
    pub(in crate::app) vendor_id: Option<pos_proto::ids::VendorId>,
    /// Whether it still owes, so its bumped lines still show their notes at the till.
    pub(in crate::app) owes: bool,
    /// Whether its delivery vendor was told it was ready before it was recalled (ADR-0364).
    pub(in crate::app) told_ready: bool,
    /// Each line with its id and when a station bumped it, if one has.
    pub(in crate::app) lines: Vec<(OrderLineId, LineRecord, Option<Timestamp>)>,
}

/// What the projection remembers about one order line, so a fire can be decided and its consumption
/// computed, and a bill assembled, without re-reading the event log.
/// `Clone`, not `Copy`: the modifier list is a `Vec`. Cloning a record is a handful of words plus a
/// list that is empty on almost every line, and the alternative — keeping the ids somewhere other
/// than beside the line they belong to — is how they got lost in the first place.
#[derive(Debug, Clone)]
pub(in crate::app) struct LineRecord {
    pub(in crate::app) order_id: OrderId,
    pub(in crate::app) state: OrderLineState,
    pub(in crate::app) menu_item_id: MenuItemId,
    /// The name the guest saw at add time, and the name the receipt prints
    /// ([ADR-0129](../../../../../docs/adr/0129-a-receipt-itemises-what-was-sold.md)).
    ///
    /// `sales.order_line.added` has always carried it — it is half of §14.2's line snapshot — and
    /// this projection always threw it away, because a fire and a tax-class fold have no use for a
    /// name. Kept now, from the *event* and not from `session.menu`, because a settled bill must not
    /// change when somebody renames an item next week.
    pub(in crate::app) display_name: DisplayName,
    pub(in crate::app) quantity: Quantity,
    /// Whose dish it is, when the store assigns seats, or `None` for the table's.
    ///
    /// `sales.order_line.added` has carried it since seats were added and this projection dropped
    /// it, which is the same omission one field over from the modifiers: a till that reloads had no
    /// way to learn a seat back, so a server rebuilding after a crash saw every line as the table's.
    pub(in crate::app) seat: Option<u16>,
    pub(in crate::app) course_id: Option<CourseId>,
    /// The per-unit price captured at add time, and two things depend on it.
    ///
    /// A **quantity change** re-extends the line from it: `sales.order_line.added` has always
    /// carried it and this projection used to drop it, which left the edge holding an extended total
    /// it could not take apart — re-extending meant dividing by the old quantity to recover a price,
    /// and a rounded one at that. And a **receipt** prints it, as the `đơn giá` Decree 123/2020
    /// Art. 10 asks for ([ADR-0129](../../../../../docs/adr/0129-a-receipt-itemises-what-was-sold.md)).
    ///
    /// Either way it is the figure the guest was quoted rather than today's menu price — a line
    /// never re-reads the live menu (§14.2), and that holds when it changes as much as when it is
    /// printed. Modifier prices are already inside it.
    pub(in crate::app) unit_price: Money,
    /// The per-unit price the line was added at, which a price override never moves: the ceiling
    /// of an override is a multiple of it
    /// ([ADR-0219](../../../../../docs/adr/0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md)),
    /// so two overrides cannot climb past it between them.
    pub(in crate::app) added_unit_price: Money,
    /// The extended total the device captured at add time — the base a bill sums per tax class. A
    /// line never re-reads the live menu (§14.2), so this is authoritative.
    pub(in crate::app) line_total: Money,
    /// The tax class captured at add time, which keys the line into a rate on the bill.
    pub(in crate::app) tax_class_id: TaxClassId,
    /// The modifiers chosen at add time, which a fire consumes alongside the base recipe (§8).
    pub(in crate::app) modifier_menu_item_ids: Vec<MenuItemId>,
    /// The names those modifiers had at add time, which the receipt prints under the line
    /// ([ADR-0144](../../../../../docs/adr/0144-a-line-records-the-names-of-its-modifiers.md)). Empty for
    /// a line recorded before the event carried them, and its receipt prints no modifiers.
    pub(in crate::app) modifier_display_names: Vec<DisplayName>,
    /// The options as a tree, as the line recorded them
    /// ([ADR-0291](../../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 10). Empty for a line sent with a flat list only, and for every older line.
    pub(in crate::app) modifier_choices: Vec<ModifierChoice>,
    /// When the line went to the kitchen, or `None` while it is still on the pad.
    ///
    /// Taken from the *envelope* of `sales.order_line.fired` rather than read off a clock here, so
    /// it survives a rebuild: a kitchen screen that reloads mid-service is exactly the screen that
    /// most needs to know a ticket has been waiting eleven minutes, and one that started counting
    /// from its own start-up would report every ticket as new.
    pub(in crate::app) fired_time: Option<Timestamp>,
    /// The station the line was fired to, or `None` while it is still on the pad — from the same
    /// event as [`Self::fired_time`], so a kitchen board that reloads still shows each station only
    /// its own tickets.
    pub(in crate::app) station_id: Option<StationId>,
    /// Whether a guest note was written for the line. From the event, so it survives a restart that
    /// the note's text does not, and a screen can say a note was lost rather than show none
    /// (ADR-0157).
    pub(in crate::app) note_present: bool,
    /// Whether the line has been given away, from `billing.comp.applied`
    /// ([ADR-0219](../../../../../docs/adr/0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md)):
    /// a line is comped at most once, whichever bill it sits on after a split or a merge. The bill it
    /// was given away on and the amount, so voiding the line takes exactly that off (ADR-0345).
    pub(in crate::app) comped: Option<(BillId, Money)>,
    /// Whether the line was taken off before the kitchen saw it, by `sales.order_line.removed`
    /// ([ADR-0263](../../../../../docs/adr/0263-a-line-never-sent-to-the-kitchen-is-removed-without-a-reason.md)).
    /// Its state is `VOIDED` like a void's; this is what lets the live read leave it out, so a till
    /// never shows a typo struck through as "Đã hủy".
    pub(in crate::app) removed: bool,
    /// For a combo, what the bill taxes, as the line recorded it
    /// ([ADR-0295](../../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
    /// decision 7); empty for every other line, which is taxed whole at its class.
    pub(in crate::app) tax_parts: Vec<LineTaxPart>,
    /// For a combo, each component's share as the line recorded it (ADR-0295 decision 7), less
    /// any component voided since; empty for every other line.
    pub(in crate::app) component_shares: Vec<ComboComponentShare>,
}

impl LineRecord {
    /// A combo's component shares now: as recorded, or, should the line's total have moved
    /// since, the new total split over them by the same rule.
    pub(in crate::app) fn current_shares(&self) -> Vec<Money> {
        let recorded: Vec<i64> = self
            .component_shares
            .iter()
            .map(|share| share.allocated_amount.amount_minor)
            .collect();
        let amounts = if recorded.iter().sum::<i64>() == self.line_total.amount_minor {
            recorded
        } else {
            allocate_by_weight(self.line_total.amount_minor, &recorded).unwrap_or(recorded)
        };
        amounts
            .into_iter()
            .map(|amount| Money::new(self.line_total.currency_code, amount))
            .collect()
    }

    /// A combo's component shares as a screen reads them: each dish still on the line, its
    /// `allocated_amount` its share now ([`Self::current_shares`]). Empty for every other line.
    pub(in crate::app) fn component_shares_now(&self) -> Vec<ComboComponentShare> {
        self.component_shares
            .iter()
            .zip(self.current_shares())
            .map(|(share, now)| ComboComponentShare {
                allocated_amount: now,
                ..share.clone()
            })
            .collect()
    }

    /// Takes the `component`-th component off a combo line (ADR-0295 decision 9): its share
    /// (`amount_delta`, negative) leaves the total and its tax part, and its choices leave the
    /// line, so it is neither made nor printed. Every other share stays as it was.
    pub(in crate::app) fn void_component(&mut self, component: usize, amount_delta: Money) {
        if component >= self.component_shares.len() {
            return;
        }
        let shares = self.current_shares();
        let parts_by_component = self.tax_parts.len() == self.component_shares.len();
        self.component_shares.remove(component);
        if parts_by_component {
            self.tax_parts.remove(component);
            for (part, share) in self.tax_parts.iter_mut().zip(
                shares
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != component)
                    .map(|(_, share)| share),
            ) {
                part.line_total = *share;
            }
        } else if let Some(part) = self.tax_parts.first_mut() {
            part.line_total = part
                .line_total
                .checked_add(amount_delta)
                .unwrap_or(part.line_total);
        }
        for (share, now) in self.component_shares.iter_mut().zip(
            shares
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != component)
                .map(|(_, share)| share),
        ) {
            share.allocated_amount = *now;
        }
        self.line_total = self
            .line_total
            .checked_add(amount_delta)
            .unwrap_or(self.line_total);
        let units = self.quantity.as_milli() / 1_000;
        if units > 0
            && self.quantity.as_milli() % 1_000 == 0
            && amount_delta.amount_minor % units == 0
        {
            self.unit_price = Money::new(
                self.unit_price.currency_code,
                self.unit_price.amount_minor + amount_delta.amount_minor / units,
            );
        }
        if let Some((kept, flat)) = without_component(&self.modifier_choices, component) {
            if self.modifier_menu_item_ids.len() == flat.len() {
                let mut keep = flat.iter();
                self.modifier_menu_item_ids
                    .retain(|_| keep.next().copied().unwrap_or(true));
            }
            if self.modifier_display_names.len() == flat.len() {
                let mut keep = flat.iter();
                self.modifier_display_names
                    .retain(|_| keep.next().copied().unwrap_or(true));
            }
            self.modifier_choices = kept;
        }
    }

    /// The amounts the bill taxes for this line, each with its class: the whole line at its class,
    /// or a combo's tax parts. Should the line's total have moved since it was added (a quantity
    /// change or a price override), the new total is split over the recorded parts by the same
    /// rule, so the parts always sum to it and nothing is re-allocated by price.
    pub(in crate::app) fn taxed_parts(&self) -> Vec<(TaxClassId, Money)> {
        let whole = || vec![(self.tax_class_id, self.line_total)];
        if self.tax_parts.is_empty() {
            return whole();
        }
        let recorded: Vec<i64> = self
            .tax_parts
            .iter()
            .map(|part| part.line_total.amount_minor)
            .collect();
        if recorded.iter().sum::<i64>() == self.line_total.amount_minor {
            return self
                .tax_parts
                .iter()
                .map(|part| (part.tax_class_id, part.line_total))
                .collect();
        }
        match allocate_by_weight(self.line_total.amount_minor, &recorded) {
            Ok(amounts) => self
                .tax_parts
                .iter()
                .zip(amounts)
                .map(|(part, amount)| {
                    (
                        part.tax_class_id,
                        Money::new(self.line_total.currency_code, amount),
                    )
                })
                .collect(),
            Err(_none) => whole(),
        }
    }
}

impl From<SalesOrderLineAdded> for LineRecord {
    /// The replay's view of an added line.
    ///
    /// `state` is [`OrderLineState::Added`] and not read off the event because the event *is* the
    /// add; a later `sales.order_line.fired` moves it on, and the fold applies those in order.
    fn from(event: SalesOrderLineAdded) -> Self {
        Self {
            order_id: event.order_id,
            state: OrderLineState::Added,
            menu_item_id: event.menu_item_id,
            display_name: event.display_name,
            quantity: event.quantity,
            seat: event.seat,
            course_id: event.course_id,
            unit_price: event.unit_price,
            added_unit_price: event.unit_price,
            line_total: event.line_total,
            tax_class_id: event.tax_class_id,
            modifier_menu_item_ids: event.modifier_menu_item_ids,
            modifier_display_names: event.modifier_display_names,
            modifier_choices: event.modifier_choices,
            // An added line has not been fired, so there is no time to record yet. The fold on
            // `sales.order_line.fired` fills it from that event's own envelope.
            fired_time: None,
            station_id: None,
            note_present: event.note_present,
            // A line is added sold; `billing.comp.applied` gives it away later.
            comped: None,
            // Only `sales.order_line.removed` takes a line off unsent.
            removed: false,
            tax_parts: event.tax_parts,
            component_shares: event.component_shares,
        }
    }
}

/// One read of an order: its lines, the pre-tax base per tax class those lines fold into, and the
/// channel to tax them at. Everything downstream of it — the totals, and the receipt's rows — comes
/// from this one answer, which is what makes the two agree (see [`Edge::order_snapshot`]).
pub(in crate::app) struct OrderSnapshot {
    pub(in crate::app) lines: Vec<LineRecord>,
    pub(in crate::app) class_bases: Vec<ClassBase>,
    /// The sold lines as a fee rule matches them, folded from the same lines as `class_bases`, so
    /// each class's lines always come to its base.
    pub(in crate::app) bill_lines: Vec<BillLine>,
    pub(in crate::app) sales_channel: SalesChannel,
    /// What it is computed under: its bill's terms, or the store's current values for an order with no
    /// bill yet, whose figures are a quote (ADR-0355 decisions 2 and 4).
    pub(in crate::app) terms: BillTaxTerms,
    /// `terms`' rates, as the totals read them.
    pub(in crate::app) rates: TaxRateTable,
}

/// Where an order came from — the two `sales.order.opened` facts a later decision needs.
///
/// The channel decides the tax rate (roadmap **B1.2**); the channel and the table together decide
/// whether the order is a guest submission awaiting staff confirmation (ADR-0116). Both are
/// `Option` for the same reason: an `UNSPECIFIED` or unrecognised channel token from a newer
/// sender records as `None` rather than a guessed variant, and a tableless order has no table.
///
/// The table is the one the order is served at, so it moves when the guests do
/// (`sales.table.transferred`, [`Projection::move_order`]). A refused guest order hands its table
/// back to the order it displaced by looking for the orders served *there*, and an order that had
/// moved in would otherwise be looked for at the table it left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct OrderOrigin {
    pub(in crate::app) channel: Option<SalesChannel>,
    pub(in crate::app) table_id: Option<TableId>,
}

/// What a member of staff decided about a guest's submission (ADR-0116).
///
/// Recorded rather than collapsed to a bool because the two outcomes differ in what follows:
/// a confirmation releases the order to the kitchen, a rejection closes it. A screen that
/// showed "decided" without saying which would be useless to the person who has to explain it
/// to the guest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum StaffDecision {
    /// Released to the kitchen.
    Confirmed,
    /// Refused, and the order closed with it.
    Rejected,
}

/// Where an order stands with staff, from the fire path's point of view (ADR-0116).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum StaffStanding {
    /// A guest submission nobody has decided on yet. The kitchen must not see it.
    Waiting,
    /// A guest submission staff refused. The kitchen must never see it.
    Refused,
    /// Either released by staff, or never a held guest submission at all.
    Fireable,
}
