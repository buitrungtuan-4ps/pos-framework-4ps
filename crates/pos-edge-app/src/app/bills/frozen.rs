// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What may still change on a line once a bill covers it
//! ([ADR-0345](../../../../../docs/adr/0345-a-billed-line-is-frozen-and-a-void-takes-its-comp-with-it.md)):
//! on a paid bill nothing, and on an open one only a void, which takes the line's comp with it.

use pos_core::billing;
use pos_core::error::DomainError;
use pos_ports::event_store::EventStore;
use pos_proto::BillState;
use pos_proto::ids::OrderLineId;

use super::reductions::reducible_base;
use crate::app::{AppError, Edge};

impl<S: EventStore> Edge<S> {
    /// Refuses a change to a line an open or paid bill covers (decision 1).
    pub(in crate::app) fn refuse_billed_line(
        &self,
        order_line_id: OrderLineId,
    ) -> Result<(), AppError> {
        match self.lock_projection().bill_on_line(order_line_id) {
            Some(_) => Err(AppError::BillAlreadyOpen),
            None => Ok(()),
        }
    }

    /// Refuses a void that would leave the line's bill with a figure nobody can pay (decisions 1 and
    /// 2). A line on no bill passes.
    ///
    /// # Errors
    ///
    /// [`AppError::BillAlreadyOpen`] for a line on a paid bill, or one given away on a bill since split
    /// or merged, whose comp is shared out and can no longer be taken back alone;
    /// [`AppError::Card`] while the bill waits on a card's result;
    /// [`AppError::BillPartPaid`] if the bill would owe less than has been paid towards it;
    /// [`AppError::Domain`] with [`DomainError::ReductionExceedsBill`] if its discounts and other comps
    /// would be more than the lines left.
    pub(in crate::app) fn void_leaves_a_payable_bill(
        &self,
        order_line_id: OrderLineId,
    ) -> Result<(), AppError> {
        let (bill_id, mut bill, comped) = {
            let projection = self.lock_projection();
            let Some((bill_id, state)) = projection.bill_on_line(order_line_id) else {
                return Ok(());
            };
            if state == BillState::Settled {
                return Err(AppError::BillAlreadyOpen);
            }
            let mut bill = projection.bill(bill_id).ok_or(AppError::UnknownBill)?;
            bill.order_line_ids = projection.covered_lines(&bill);
            let comped = projection.line(order_line_id).and_then(|line| line.comped);
            (bill_id, bill, comped)
        };
        self.refuse_parked(bill_id)?;
        let session = self.session();
        let (discount, mut comp) = bill.reductions(session.currency);
        if let Some((given_on, amount)) = comped {
            if given_on == bill_id {
                comp = comp.checked_sub(amount).map_err(DomainError::from)?;
            } else if !comp.is_zero() {
                return Err(AppError::BillAlreadyOpen);
            }
        }
        let paid = self.paid_total(bill_id, session.currency)?;
        bill.order_line_ids.retain(|id| *id != order_line_id);
        let left = if bill.order_line_ids.is_empty() {
            None
        } else {
            Some(self.bill_snapshot(&bill, &session)?).filter(|order| !order.class_bases.is_empty())
        };
        // Nothing sold is left on it: the bill is voided next, which a payment would forbid here.
        let Some(order) = left else {
            return if paid.is_zero() {
                Ok(())
            } else {
                Err(AppError::BillPartPaid)
            };
        };
        let reducible = reducible_base(&order.class_bases, session.currency)?;
        let reduced = discount.checked_add(comp).map_err(DomainError::from)?;
        if reduced.amount_minor > reducible.amount_minor {
            return Err(AppError::Domain(DomainError::ReductionExceedsBill {
                reduction_minor: reduced.amount_minor,
                reducible_minor: reducible.amount_minor,
            }));
        }
        if paid.is_zero() {
            return Ok(());
        }
        let totals = billing::assemble(&Self::bill_input(
            &session,
            &order,
            &bill.fee_rules,
            &bill.waived_fee_ids,
            (discount, comp),
        ))?;
        if totals.total_due.amount_minor < paid.amount_minor {
            return Err(AppError::BillPartPaid);
        }
        Ok(())
    }
}
