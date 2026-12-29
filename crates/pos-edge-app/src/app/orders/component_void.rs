// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Voiding one component of a combo line under `COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT`
//! ([ADR-0295](../../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decision 9): the line's total drops by that component's share and nothing is re-allocated.

use pos_core::decision::{Actor, LineCommand, decide_line};
use pos_core::menu::component_void;
use pos_core::permission::Permission;
use pos_ports::event_store::EventStore;
use pos_proto::OrderLineState;
use pos_proto::events::SalesOrderLineComponentVoided;
use pos_proto::ids::{OrderLineId, ReasonCodeId};
use pos_proto::locale::ComboComponentVoid;
use pos_proto::reason_codes::ReasonAction;

use crate::app::{AppError, Approval, Edge, LineView};

impl<S: EventStore> Edge<S> {
    /// Voids the `component`-th component (counted from 0, in the order chosen) of a combo line,
    /// for a reason from the store's void list, as voiding the line would: a fired line needs
    /// `sales.line.void_fired` and a manager's approval. Voiding the last component voids the
    /// line.
    ///
    /// The rule is the combo's own `combo_component_void`, else the store's `locale` setting.
    ///
    /// # Errors
    ///
    /// [`AppError::UnknownLine`] for a line the edge does not hold,
    /// [`AppError::ComponentVoidRefused`] for a line that is not a combo, a component it does not
    /// have, or a rule of `COMBO_COMPONENT_VOID_REFUSE`, [`AppError::BillAlreadyOpen`] for one on an
    /// open or paid bill (ADR-0345), [`AppError::VoidReasonNotValid`], and
    /// what voiding the line would refuse.
    pub async fn void_combo_component(
        &self,
        actor: Actor,
        order_line_id: OrderLineId,
        component: usize,
        reason_code_id: ReasonCodeId,
        approval: Option<&Approval>,
    ) -> Result<LineView, AppError> {
        let _turn = self.turn().await?;
        let session = self.session();
        let (record, channel) = {
            let projection = self.lock_projection();
            let record = projection
                .line(order_line_id)
                .ok_or(AppError::UnknownLine)?;
            let channel = projection
                .order_origin(record.order_id)
                .and_then(|origin| origin.channel)
                .unwrap_or(session.sales_channel);
            (record, channel)
        };
        let own = session
            .menu_for(channel)
            .get(record.menu_item_id)
            .map(|entry| entry.combo_component_void.known())
            .unwrap_or_default();
        let rule = if own == ComboComponentVoid::Unspecified {
            session.combo_component_void
        } else {
            own
        };
        let share = record
            .component_shares
            .get(component)
            .ok_or(AppError::ComponentVoidRefused)?;
        if rule.effective() != ComboComponentVoid::RepriceWithoutComponent {
            return Err(AppError::ComponentVoidRefused);
        }
        let void = component_void(&record.current_shares(), component)
            .map_err(|_refused| AppError::ComponentVoidRefused)?;
        if void.voids_line {
            return self
                .void_line(actor, order_line_id, reason_code_id, approval)
                .await;
        }
        self.refuse_billed_line(order_line_id)?;
        if !session
            .reason_codes
            .accepts(reason_code_id, ReasonAction::VoidLine)
        {
            return Err(AppError::VoidReasonNotValid);
        }
        let mut ctx = self.decision_ctx(actor)?;
        let was_fired = record.state == OrderLineState::Fired;
        let approver = if was_fired {
            self.resolve_step_up(&mut ctx, Permission::VoidFiredLine, approval)?
        } else {
            None
        };
        // The same gate a void of the whole line passes; the line itself stays in its state.
        let _gate = decide_line(
            record.state,
            LineCommand::Void {
                pin_verified: approver.is_some(),
            },
            &ctx,
            &session.recipes,
        )?;
        let voided = SalesOrderLineComponentVoided {
            order_id: record.order_id,
            order_line_id,
            menu_item_id: share.menu_item_id,
            modifier_group_id: share.modifier_group_id,
            quantity: share.quantity,
            amount_delta: void.amount_delta,
            reason_code_id,
            was_fired,
        };
        let (envelope, message) = self.prepare(&ctx, &voided)?;
        let mut envelopes = vec![envelope];
        let mut messages = vec![message];
        if let Some(approver) = approver {
            let override_record = Self::override_record(Permission::VoidFiredLine, approver, None);
            let (envelope, message) = self.prepare(&ctx, &override_record)?;
            envelopes.push(envelope);
            messages.push(message);
        }
        self.append_and_publish(envelopes, messages).await?;
        self.lock_projection().void_component(
            order_line_id,
            (share.menu_item_id, share.modifier_group_id),
            void.amount_delta,
        );
        Ok(LineView {
            order_id: record.order_id,
            order_line_id,
            state: record.state,
            fired: None,
        })
    }
}
