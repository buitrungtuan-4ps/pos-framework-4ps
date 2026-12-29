// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Taking a line onto an order: its state, its modifiers checked against the menu, and adding it,
//! with or without a guest's note, to a table's order or to an order by id.

use pos_core::capability::Capability;
use pos_core::decision::{Actor, DecisionCtx};
use pos_core::menu::{
    RequestedChoice, RequestedLine, expand_choices, flat_list_agrees, reprice_line,
};
use pos_core::permission::Permission;
use pos_core::weighing::check_source;
use pos_ports::event_store::EventStore;
use pos_proto::OrderLineState;
use pos_proto::events::SalesOrderLineAdded;
use pos_proto::ids::{MenuItemId, OrderId, OrderLineId, TableId};
use pos_proto::menu::MenuCatalog;
use pos_proto::menu::ModifierChoice;
use pos_proto::text::DisplayName;
use pos_proto::weighing::WeightSource;
use pos_proto::wire_enum::Open;

use super::combo::{PricedBy, record_combo};
use crate::app::records::attach_note;
use crate::app::{AppError, Edge, LineDraft, LineRecord, LineView, OrderLineChoice, StaffDecision};
use crate::line_notes::NoteText;

impl<S: EventStore> Edge<S> {
    /// The current state of a line, if the edge knows it.
    #[must_use]
    pub fn line_state(&self, order_line_id: OrderLineId) -> Option<OrderLineState> {
        self.lock_projection().line(order_line_id).map(|r| r.state)
    }

    /// The names `menu` gives a line's modifiers, index-aligned with `ids`
    /// ([ADR-0144](../../../../../docs/adr/0144-a-line-records-the-names-of-its-modifiers.md)) — or none
    /// at all if the book cannot name every one.
    ///
    /// All or nothing, because the event promises the two lists line up by position, and one gap
    /// would pair every later name with the wrong modifier. A book that cannot name a modifier it
    /// offers is a publishing fault; that line's receipt prints no modifiers, as a line recorded
    /// before ADR-0144 does, and the kitchen ticket still falls back to the id.
    fn modifier_names(menu: &MenuCatalog, ids: &[MenuItemId]) -> Vec<DisplayName> {
        ids.iter()
            .map(|id| menu.get(*id).map(|entry| entry.display_name.clone()))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    }

    /// Adds a line to the order the table holds (`sales.order_line.added`).
    ///
    /// Adding a line is not a state-machine transition; it needs `sales.line.add` (ADR-0158). The
    /// edge prices it from the session's book, as the counter path does, and the device's amounts,
    /// name and tax rate are not trusted (ADR-0290). A new line starts [`OrderLineState::Added`].
    ///
    /// **The modifiers are checked**, and the device is not trusted to have asked (ADR-0127
    /// decision 5). A line names `modifier_menu_item_ids`; the item it names attaches zero or more
    /// groups, each with a `min_select`/`max_select` rule. A selection that breaks one — or that
    /// names a modifier belonging to no group this item attaches — is refused. A required choice a
    /// till that forgot to ask can skip is required in name only, and by the time the kitchen reads
    /// the ticket the line has already been priced without the size it was sold at.
    ///
    /// A line naming no modifiers on an item attaching no groups is every line on every store that
    /// has published none, and costs it a lookup that finds nothing.
    ///
    /// **A seat is the other thing checked**, because it is the one thing here a store can turn off.
    /// `Capability::Seats` is off by default — most counters have no seats — and a flag nothing
    /// enforces is decoration: a device that asked for a seat anyway would write one into the log of
    /// a store that does not do seats, and the by-seat split that reads it later would find guests at
    /// a table nobody seated. A line with no seat is untouched either way, which is every line on
    /// every store that has not turned this on.
    ///
    /// # Errors
    ///
    /// [`AppError::FlowPrerequisiteUnmet`] where the store's flow puts a step before the first line
    /// and the edge sees it undone (ADR-0192), [`AppError::NoOpenOrder`] if the table has not been
    /// seated, [`AppError::BillAlreadyOpen`] once
    /// a bill is open on its order (that bill would not cover the line), [`AppError::Domain`] if the
    /// actor lacks `sales.line.add` or the line names a seat and the store does not do seats,
    /// [`AppError::ModifierSelectionInvalid`] if the modifiers break the item's rules, or
    /// [`AppError`] if the store cannot be written.
    pub async fn add_line(
        &self,
        actor: Actor,
        table_id: TableId,
        draft: LineDraft,
    ) -> Result<LineView, AppError> {
        self.add_noted_line(actor, table_id, draft, None).await
    }

    /// [`Self::add_line`], with the guest's note for the kitchen
    /// ([ADR-0157](../../../../../docs/adr/0157-a-guest-note-lives-in-the-stores-memory-for-the-service.md)).
    ///
    /// The event records only that a note exists. The text is held in memory for as long as the
    /// line is on a screen, printed on its ticket, and written nowhere.
    ///
    /// # Errors
    ///
    /// As [`Self::add_line`].
    pub async fn add_noted_line(
        &self,
        actor: Actor,
        table_id: TableId,
        draft: LineDraft,
        note: Option<NoteText>,
    ) -> Result<LineView, AppError> {
        self.add_chosen_line(actor, table_id, draft, &[], note)
            .await
    }

    /// [`Self::add_noted_line`], with the options asked for as a tree, each under the item or the
    /// option it is chosen for
    /// ([ADR-0291](../../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 10).
    ///
    /// With `choices`, the draft's flat `modifier_menu_item_ids` may be empty, or must list the same
    /// items as the choices expand to; the line records that expansion, and the choices with their
    /// groups, prices and names. Each item and option is held to its own groups. With none, the line
    /// is added exactly as [`Self::add_noted_line`] adds it.
    ///
    /// # Errors
    ///
    /// As [`Self::add_line`]; [`AppError::ModifierSelectionInvalid`] also for choices that cannot
    /// stand or that disagree with the flat list.
    pub async fn add_chosen_line(
        &self,
        actor: Actor,
        table_id: TableId,
        mut draft: LineDraft,
        choices: &[RequestedChoice],
        note: Option<NoteText>,
    ) -> Result<LineView, AppError> {
        let _turn = self.turn().await?;
        if !choices.is_empty() {
            draft.modifier_menu_item_ids =
                Self::expanded_choices(&draft.modifier_menu_item_ids, choices)?;
        }
        let ctx = self.decision_ctx(actor)?;
        ctx.require(Permission::AddLine)?;
        if draft.seat.is_some() {
            ctx.require_capability(Capability::Seats)?;
        }
        // An item staff have marked sold out cannot be ordered, whatever a device still showing it
        // sends: the till greys it out, and this is where that is enforced.
        if self
            .first_sold_out(draft.menu_item_id, &draft.modifier_menu_item_ids)
            .is_some()
        {
            return Err(AppError::ItemNotSellable);
        }
        let session = self.session();
        // A device prices a table's line by the piece, so a weighed item, which needs its weight's
        // source, is sold on an order by its id (ADR-0223).
        if let Some(entry) = session.menu.get(draft.menu_item_id) {
            check_source(entry.codes.sold_by_weight(), None).map_err(AppError::Weighing)?;
        }
        // Choices are checked as they are priced, each item and option against its own groups.
        if choices.is_empty() {
            pos_core::menu::check_modifier_selection(
                &session.menu,
                draft.menu_item_id,
                &draft.modifier_menu_item_ids,
            )
            .map_err(|_refused| AppError::ModifierSelectionInvalid)?;
        }
        // The edge prices the line from the session's book, whatever the device sent (ADR-0290).
        let (draft, modifier_choices) =
            super::open_price::priced_table_line(&session, draft, choices)?;
        // The device sends the modifiers' ids, never their names, so the names come from the
        // session's book (ADR-0144).
        let modifier_display_names =
            Self::modifier_names(&session.menu, &draft.modifier_menu_item_ids);
        let (order_id, billed) = {
            let projection = self.lock_projection();
            let order_id = projection.order_for_table(table_id);
            let billed = order_id.and_then(|id| projection.bill_for_order(id));
            (order_id, billed.is_some())
        };
        let order_id = order_id.ok_or(AppError::NoOpenOrder)?;
        self.check_flow_guard("sales.line.add", order_id)?;
        // A bill names the lines it covers when it opens (ADR-0128 decision 9), so a line rung
        // after it is on no bill: the guest pays the old total and the line leaves with the table,
        // unpaid. The counter path has refused this since ADR-0146; the floor refuses it too, and
        // the way to order more is to void the bill, whose replacement covers every line.
        if billed {
            return Err(AppError::BillAlreadyOpen);
        }
        let names = (modifier_display_names, modifier_choices);
        // Priced from the store's own book at the store's channel, never a vendor's list (ADR-0302
        // decision 4), on this snapshot (`priced_table_line`).
        let priced_by = PricedBy {
            session: &session,
            menu: &session.menu,
            channel: session.sales_channel,
            price_list_code: None,
        };
        self.append_line(&ctx, order_id, draft, names, note, None, priced_by)
            .await
    }

    /// The flat list `choices` expand to, once it agrees with the one the device sent, if any.
    fn expanded_choices(
        sent: &[MenuItemId],
        choices: &[RequestedChoice],
    ) -> Result<Vec<MenuItemId>, AppError> {
        let expanded =
            expand_choices(choices).map_err(|_refused| AppError::ModifierSelectionInvalid)?;
        if !flat_list_agrees(sent, &expanded) {
            return Err(AppError::ModifierSelectionInvalid);
        }
        Ok(expanded)
    }

    /// Adds a line to an order by its id, **priced by the edge** at the order's own channel
    /// ([ADR-0146](../../../../../docs/adr/0146-a-counter-store-starts-its-own-orders.md)).
    ///
    /// The table path prices from the session's book at the session's channel (ADR-0290). An order
    /// here may be on another channel, and a takeaway order carrying dine-in prices but taxed at the
    /// takeaway rate would be a receipt that does not add up, so this path prices at the order's own
    /// channel, as the order intake does, and the device sends only what the guest chose.
    ///
    /// # Errors
    ///
    /// [`AppError::UnknownOrder`] for an order this edge never saw open, [`AppError::OrderRejected`]
    /// for one staff refused, [`AppError::BillAlreadyOpen`] once a bill is open on it (that bill
    /// would not cover the line), [`AppError::ItemNotSellable`] if the price book cannot price it,
    /// [`AppError::ModifierSelectionInvalid`], [`AppError::Domain`] if the actor lacks
    /// `sales.line.add` or for a seat on a store without seats, or [`AppError`] if the store cannot
    /// be written.
    pub async fn add_line_to_order(
        &self,
        actor: Actor,
        order_id: OrderId,
        choice: OrderLineChoice,
    ) -> Result<LineView, AppError> {
        self.add_noted_line_to_order(actor, order_id, choice, None)
            .await
    }

    /// [`Self::add_line_to_order`], with the guest's note for the kitchen (ADR-0157), as
    /// [`Self::add_noted_line`] is for a table.
    ///
    /// # Errors
    ///
    /// As [`Self::add_line_to_order`].
    pub async fn add_noted_line_to_order(
        &self,
        actor: Actor,
        order_id: OrderId,
        choice: OrderLineChoice,
        note: Option<NoteText>,
    ) -> Result<LineView, AppError> {
        self.add_chosen_line_to_order(actor, order_id, choice, &[], note)
            .await
    }

    /// [`Self::add_noted_line_to_order`], with the options asked for as a tree (ADR-0291 decision
    /// 10), as [`Self::add_chosen_line`] is for a table.
    ///
    /// # Errors
    ///
    /// As [`Self::add_chosen_line`] and [`Self::add_line_to_order`].
    pub async fn add_chosen_line_to_order(
        &self,
        actor: Actor,
        order_id: OrderId,
        mut choice: OrderLineChoice,
        choices: &[RequestedChoice],
        note: Option<NoteText>,
    ) -> Result<LineView, AppError> {
        let _turn = self.turn().await?;
        if !choices.is_empty() {
            choice.modifier_menu_item_ids =
                Self::expanded_choices(&choice.modifier_menu_item_ids, choices)?;
        }
        let ctx = self.decision_ctx(actor)?;
        ctx.require(Permission::AddLine)?;
        if choice.seat.is_some() {
            ctx.require_capability(Capability::Seats)?;
        }
        if self
            .first_sold_out(choice.menu_item_id, &choice.modifier_menu_item_ids)
            .is_some()
        {
            return Err(AppError::ItemNotSellable);
        }
        let session = self.session();
        let (origin, bill, refused, vendor_id) = {
            let projection = self.lock_projection();
            (
                projection.order_origin(order_id),
                projection.bill_for_order(order_id),
                projection.staff_decision(order_id) == Some(StaffDecision::Rejected),
                projection.vendor(order_id),
            )
        };
        let origin = origin.ok_or(AppError::UnknownOrder)?;
        if refused {
            return Err(AppError::OrderRejected);
        }
        if bill.is_some() {
            return Err(AppError::BillAlreadyOpen);
        }
        self.check_flow_guard("sales.line.add", order_id)?;
        let channel = origin.channel.unwrap_or(session.sales_channel);
        // The order's own channel's price book, not the store's: a takeaway order is priced at
        // takeaway prices, as it is taxed at the takeaway rate; a vendor's order at its price
        // list's, as it came in (ADR-0300 decision 4). The list is decided here, on the snapshot
        // that prices the line, and recorded as it (ADR-0302 decision 4).
        let (menu, price_list_code) = session.pricing_for_order(channel, vendor_id);
        let price_list_code = price_list_code.cloned();
        let requested = RequestedLine {
            menu_item_id: choice.menu_item_id,
            quantity: choice.quantity,
            modifier_menu_item_ids: choice.modifier_menu_item_ids,
            quoted_unit_price: None,
            typed_unit_price: choice.typed_unit_price,
            weight_source: choice.weight_source,
            modifier_choices: choices.to_vec(),
        };
        let priced = reprice_line(menu, &session.tax_rates, channel, &requested)
            .map_err(AppError::from_reprice)?;
        let draft = LineDraft {
            menu_item_id: priced.menu_item_id,
            display_name: priced.display_name,
            quantity: priced.quantity,
            unit_price: priced.unit_price,
            line_total: priced.line_total,
            tax_class_id: priced.tax_class_id,
            tax_rate: priced.tax_rate,
            seat: choice.seat,
            course_id: choice.course_id,
            modifier_menu_item_ids: priced.modifier_menu_item_ids,
            note_present: choice.note_present,
        };
        // Choices were checked as they were priced (`reprice_line`).
        if choices.is_empty() {
            pos_core::menu::check_modifier_selection(
                menu,
                draft.menu_item_id,
                &draft.modifier_menu_item_ids,
            )
            .map_err(|_refused| AppError::ModifierSelectionInvalid)?;
        }
        let names = (priced.modifier_display_names, priced.modifier_choices);
        let priced_by = PricedBy {
            session: &session,
            menu,
            channel,
            price_list_code,
        };
        self.append_line(
            &ctx,
            order_id,
            draft,
            names,
            note,
            choice.weight_source,
            priced_by,
        )
        .await
    }

    /// Records a line on an order and folds it into the projection: the shared tail of the table
    /// path and the order path.
    ///
    /// `names` — the modifiers' names and the choices as a tree — are the caller's, because each
    /// path priced the line against its own book: the device's copy of the session's menu, or the
    /// edge's repricing (ADR-0144, ADR-0291 decision 10). So is `priced_by`, the snapshot, book,
    /// channel and price list that priced it (ADR-0302 decision 4): read again here, a config pull
    /// in between could name another list, or split a combo by weights that did not price it.
    ///
    /// A note is held before the write and forgotten if the write fails, so a device that reads the
    /// live orders the moment the frame reaches it finds the note already there (ADR-0157).
    async fn append_line(
        &self,
        ctx: &DecisionCtx,
        order_id: OrderId,
        draft: LineDraft,
        names: (Vec<DisplayName>, Vec<ModifierChoice>),
        note: Option<NoteText>,
        weight_source: Option<WeightSource>,
        priced_by: PricedBy<'_>,
    ) -> Result<LineView, AppError> {
        let (modifier_display_names, modifier_choices) = names;
        let order_line_id = OrderLineId::new(self.next_ulid());
        // A device that still sends only the flag keeps working; a note implies it.
        let note_present = draft.note_present || note.is_some();

        let mut payload = SalesOrderLineAdded {
            order_id,
            order_line_id,
            menu_item_id: draft.menu_item_id,
            display_name: draft.display_name,
            quantity: draft.quantity,
            unit_price: draft.unit_price,
            line_total: draft.line_total,
            tax_class_id: draft.tax_class_id,
            tax_rate: draft.tax_rate,
            seat: draft.seat,
            course_id: draft.course_id,
            modifier_menu_item_ids: draft.modifier_menu_item_ids.clone(),
            modifier_display_names,
            note_present,
            weight_source: weight_source.map(Open::from),
            modifier_choices,
            combo_tax_mode: Open::default(),
            component_shares: Vec::new(),
            tax_parts: Vec::new(),
            price_list_code: priced_by.price_list_code.clone(),
        };
        // Split on the book that priced the line, as it priced it (ADR-0295, ADR-0302 decision 4).
        record_combo(&priced_by, &mut payload)?;
        let (envelope, mut message) = self.prepare(ctx, &payload)?;
        if let Some(note) = note {
            attach_note(&mut message, &note);
            self.lock_notes().hold(order_id, order_line_id, note);
        }
        if let Err(error) = self.append_and_publish(vec![envelope], vec![message]).await {
            self.lock_notes().forget(order_line_id);
            return Err(error);
        }

        // From the event, for the reason the order-in path above says.
        self.lock_projection()
            .add_line(order_line_id, LineRecord::from(payload));
        Ok(LineView {
            order_id,
            order_line_id,
            state: OrderLineState::Added,
            // Nothing is made until a line fires, so an added line has no ticket.
            fired: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::TableId;
    use pos_proto::ulid::Ulid;

    use crate::app::tests::{a_line, actor, edge};

    #[test]
    fn a_line_on_an_unseated_table_is_refused() {
        pos_fakes::executor::run_ready(async {
            let edge = edge();
            let table = TableId::new(Ulid::from_u128(201));
            // Never seated: there is no open order to add to.
            let refused = edge.add_line(actor(), table, a_line()).await;
            assert!(matches!(refused, Err(super::AppError::NoOpenOrder)));
        });
    }
}
