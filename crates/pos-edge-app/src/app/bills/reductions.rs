// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What reduces a bill: a discount, within the person's ceiling or with an approver's, and waiving a
//! fee.

use pos_core::billing::{BillTotals, ClassBase};
use pos_core::decision::{
    Actor, BillCommand, DecisionCtx, ceiling_excess, decide_bill, over_ceiling,
};
use pos_core::discount::discount_from_rate;
use pos_core::error::DomainError;
use pos_core::machines::{Bill, BillTrigger};
use pos_core::permission::Permission;
use pos_core::{StateMachine, billing};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{BillingDiscountApplied, BillingFeeWaived};
use pos_proto::ids::{BillId, EmployeeId, FeeId, ReasonCodeId};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::reason_codes::ReasonAction;
use pos_proto::{Open, ReductionKind};

use crate::app::{AppError, Approval, BillRecord, Edge, EdgeSession, OrderSnapshot};
use crate::fanout::ServerMessage;
use crate::store::EdgeStore;

/// The person's ceiling and what the bill's person-given discounts already come to: the two
/// figures a discount is measured against (ADR-0325).
#[derive(Clone, Copy, Debug)]
struct Ceiling {
    /// The person's, from the roster; `None` is zero.
    ceiling: Option<Money>,
    /// D: the bill's person-given discounts before this one.
    discounted: Money,
}

impl Ceiling {
    /// The person's `ceiling` against the bill's projected `discount`. That is D as it stands:
    /// every discount the edge writes is a person's (a campaign reduction is priced into its lines
    /// before the bill, never written as a bill-level discount), and the projection shares it
    /// across a split and sums it in a merge.
    const fn of(ceiling: Option<Money>, discount: Money) -> Self {
        Self {
            ceiling,
            discounted: discount,
        }
    }
}

/// How a person entered a discount
/// ([ADR-0314](../../../../../docs/adr/0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)):
/// an amount, or a rate of what is left to reduce on the bill, turned into an amount once, when it
/// is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscountAsked {
    /// This much comes off, in the store's currency.
    Amount(Money),
    /// This share of what is left to reduce comes off: above 0% and at most 100%.
    Rate(Ratio),
}

impl<S: EdgeStore> Edge<S> {
    /// Takes money off a bill before it settles — a bill-level discount (`docs/pos-spec.md` §14.4,
    /// roadmap B2.2), entered as an amount. [`Self::discount_bill_as`] says the rest.
    ///
    /// # Errors
    ///
    /// As [`Self::discount_bill_as`].
    pub async fn discount_bill(
        &self,
        actor: Actor,
        bill_id: BillId,
        amount: Money,
        reason_code_id: ReasonCodeId,
        approval: Option<&Approval>,
    ) -> Result<BillTotals, AppError> {
        let _turn = self.turn().await?;
        self.discount_bill_as(
            actor,
            bill_id,
            DiscountAsked::Amount(amount),
            reason_code_id,
            approval,
        )
        .await
    }

    /// Takes money off a bill before it settles, entered as an amount or as a rate (ADR-0314).
    ///
    /// A rate is turned into an amount here, once, by [`discount_from_rate`]: the rate of what is
    /// left to reduce, the bill's pre-tax base less every discount and comp already on it, rounded
    /// by the store's `billing.discount_rate_rounding`. From then on it is an amount like any other:
    /// checked against the person's ceiling, approved, recorded with the rate beside it, and
    /// allocated across tax classes by `billing::assemble`.
    ///
    /// # The ceiling bounds the bill
    ///
    /// The ceiling bounds **the sum of the bill's person-given discounts**, this one included
    /// ([ADR-0325](../../../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md)):
    /// D, the discounts the projection holds for the bill whoever gave them, plus this amount. A
    /// discount that would take the bill past it is refused without an approver, never clipped to
    /// what is left, and the edge never changes the amount it was sent. With an approver the whole amount is applied, and the override records the
    /// part above the headroom.
    ///
    /// # The ceiling, and why an absent one is zero
    ///
    /// `billing.discount.apply` is granted to a **server** and is not PIN-flagged — its own
    /// description is "apply a discount up to the role's configured ceiling". The ceiling is the
    /// person's, from the roster the cloud published, in the store's currency (ADR-0303). An absent
    /// one is zero for [`decide_bill`], so a person whose roles set none needs
    /// `billing.discount.override_ceiling` and a manager's PIN for every discount, which is the
    /// right direction for the default to fail in.
    ///
    /// # Errors
    ///
    /// [`AppError::UnknownBill`]; [`AppError::VoidReasonNotValid`] if the reason is not one the
    /// store publishes for a discount; [`AppError::DiscountEntryOff`] for a form the store's
    /// `billing.discount_entry` does not take; [`AppError::ApprovalRefused`] if the manager's PIN
    /// does not authorise; [`AppError::Domain`] if the bill has settled or been voided, if the actor
    /// may not discount, if the reductions would take the bill below nothing, or if a rate is out of
    /// range or rounds to nothing.
    pub async fn discount_bill_as(
        &self,
        actor: Actor,
        bill_id: BillId,
        asked: DiscountAsked,
        reason_code_id: ReasonCodeId,
        approval: Option<&Approval>,
    ) -> Result<BillTotals, AppError> {
        let _turn = self.turn().await?;
        let mut ctx = self.decision_ctx(actor)?;
        let session = self.session();
        let bill = self
            .lock_projection()
            .bill(bill_id)
            .ok_or(AppError::UnknownBill)?;
        self.refuse_parked(bill_id)?;
        discount_reason_accepted(&session, reason_code_id)?;

        let order = self.bill_snapshot(&bill, &session)?;
        let reducible = reducible_base(&order.class_bases, order.terms.currency_code)?;
        let (discount, comp) = bill.reductions(order.terms.currency_code);
        let applied = discount.checked_add(comp).map_err(DomainError::from)?;
        let (amount, rate) = asked_amount(&session, asked, reducible, applied)?;
        let after = discount.checked_add(amount).map_err(DomainError::from)?;
        self.refuse_below_paid(bill_id, &bill, (after, comp), &bill.waived_fee_ids)?;

        // The person's ceiling from the published roster, and D, read *before* the step-up: together
        // they decide whether a step-up was needed at all.
        let ceiling = session.staff.discount_ceiling_for(actor.employee_id);
        let limit = Ceiling::of(ceiling, discount);
        let approver = self.discount_approver(&mut ctx, amount, limit, approval)?;

        // The decision is the gate, not a value: a reduction moves the bill nowhere and runs no
        // effect, so there is nothing in it to carry forward. What it does is refuse.
        let _decided = decide_bill(
            bill.state,
            BillCommand::Reduce {
                kind: ReductionKind::Discount,
                amount,
                applied,
                discounted: discount,
                reducible,
                // The acting person's, from their role (ADR-0070's `permissions` node). `None` for a
                // role that configures none, which the domain reads as zero — see the header.
                ceiling,
                pin_verified: approver.is_some(),
            },
            &ctx,
        )?;

        let applied_event = Self::bill_discount(bill_id, amount, reason_code_id, rate);
        let (envelopes, messages) = self.discount_events(&ctx, &applied_event, approver, limit)?;
        self.append_and_publish(envelopes, messages).await?;

        self.lock_projection()
            .add_reduction(bill_id, ReductionKind::Discount, amount)
            .map_err(AppError::Domain)?;

        self.discounted_totals(bill_id, &bill, &order)
    }

    /// The new figure, so the till redraws the bill from the edge's arithmetic rather than
    /// subtracting the discount itself and risking a second opinion about the tax: the
    /// reductions as the projection now holds them, on the order and fees the discount was
    /// decided on.
    fn discounted_totals(
        &self,
        bill_id: BillId,
        bill: &BillRecord,
        order: &OrderSnapshot,
    ) -> Result<BillTotals, AppError> {
        let (discount, comp) = self
            .lock_projection()
            .bill(bill_id)
            .ok_or(AppError::UnknownBill)?
            .reductions(order.terms.currency_code);
        Ok(billing::assemble(&Self::bill_input(
            order,
            &bill.fee_rules,
            &bill.waived_fee_ids,
            (discount, comp),
        ))?)
    }

    /// Who approved a discount that takes the bill past the person's ceiling, if anybody had to.
    ///
    /// The step-up is attempted only when the till sent one, exactly as a line void does: the
    /// till does not have to know the ceiling rule, and the domain answers with the permission
    /// that was missing when it needed one and none came. And only when the discount goes over
    /// the ceiling: under it there is nothing to approve, so an approval the till sent anyway is
    /// not checked and records no override, which would otherwise carry an `exceeded_by` of
    /// zero or less — an audit entry for nothing.
    fn discount_approver(
        &self,
        ctx: &mut DecisionCtx,
        amount: Money,
        limit: Ceiling,
        approval: Option<&Approval>,
    ) -> Result<Option<EmployeeId>, AppError> {
        let over =
            over_ceiling(amount, limit.discounted, limit.ceiling).map_err(AppError::Domain)?;
        match approval {
            Some(_) if over => {
                self.resolve_step_up(ctx, Permission::OverrideDiscountCeiling, approval)
            }
            _ => Ok(None),
        }
    }

    /// A bill-level discount a person decided, with the rate it was entered as, where it was.
    fn bill_discount(
        bill_id: BillId,
        amount: Money,
        reason_code_id: ReasonCodeId,
        rate: Option<Ratio>,
    ) -> BillingDiscountApplied {
        BillingDiscountApplied {
            bill_id,
            // Bill-level: the whole check, not a line on it. A line-level discount is the same
            // event with this set, and is its own change.
            order_line_id: None,
            // A person decided this, not a rule. A campaign-granted discount arrives from the
            // campaign engine and carries its id.
            campaign_id: None,
            kind: Open::from_known(ReductionKind::Discount),
            amount,
            reason_code_id: Some(reason_code_id),
            // What the person typed, for audit and reports; `amount` is what came off (ADR-0314
            // decision 6).
            rate,
        }
    }

    /// The discount, then the override that let it past the ceiling when there was one, prepared
    /// to commit together.
    fn discount_events(
        &self,
        ctx: &DecisionCtx,
        applied_event: &BillingDiscountApplied,
        approver: Option<EmployeeId>,
        limit: Ceiling,
    ) -> Result<(Vec<EventEnvelope<RawPayload>>, Vec<ServerMessage>), AppError> {
        let (event_envelope, event_message) = self.prepare(ctx, applied_event)?;
        let mut envelopes = vec![event_envelope];
        let mut messages = vec![event_message];
        if let Some(approver) = approver {
            // `exceeded_by` carries how far over the ceiling this went, measured against the bill
            // (ADR-0325 decision 4): the part of this discount above the headroom, which is all of
            // it when the role configures none or the bill already met the ceiling. Summed over a
            // bill it is how far the bill went past, nothing counted twice. A void's override
            // carries no figure at all because a void is not an amount over anything, and that
            // asymmetry is the point of the field.
            let exceeded_by =
                ceiling_excess(applied_event.amount, limit.discounted, limit.ceiling)?;
            let record = Self::override_record(
                Permission::OverrideDiscountCeiling,
                approver,
                Some(exceeded_by),
            );
            let (envelope, message) = self.prepare(ctx, &record)?;
            envelopes.push(envelope);
            messages.push(message);
        }
        Ok((envelopes, messages))
    }

    /// Waives one of a bill's fees, citing a reason from the store's managed list
    /// ([ADR-0159](../../../../../docs/adr/0159-a-fee-is-configuration.md) decision 5).
    ///
    /// An act, not an edit: the rule stays published and every other bill is charged it, while
    /// this one is charged nothing and taxed nothing for it from now on, through every split and
    /// merge, because the waive follows the fee's id. Only a rule published `waivable` is waived,
    /// and only on a bill still open. [`Permission::WaiveFee`] is PIN-flagged, so where the store
    /// does not enforce each person's own set a holder's code and PIN come with every waive, and
    /// where it does, a person who holds it with approval brings somebody else who holds it
    /// directly (`Self::resolve_step_up`), and one who holds it directly waives alone.
    ///
    /// Everything that could never be waived is refused before anybody is asked to approve it: a
    /// bill that owes nothing any more, a fee the bill does not charge, and a rule that says no.
    ///
    /// Answers with the bill as it now stands, so the till redraws it from the edge's arithmetic.
    ///
    /// # Errors
    ///
    /// [`AppError::UnknownBill`]; [`AppError::ReasonCodeNotValid`] if the reason is not one the
    /// store publishes for waiving a fee; [`AppError::Domain`] with a transition refusal for a bill
    /// that is not open, [`DomainError::FeeNotOnBill`] or [`DomainError::FeeNotWaivable`], or a
    /// refusal of the permission; [`AppError::ApprovalRequired`], [`AppError::ApprovalRefused`] or
    /// [`AppError::ApproverLockedOut`] from the step-up; [`AppError::Port`] if the store cannot be
    /// written.
    pub async fn waive_fee(
        &self,
        actor: Actor,
        bill_id: BillId,
        fee_id: FeeId,
        reason_code_id: ReasonCodeId,
        approval: Option<&Approval>,
    ) -> Result<BillTotals, AppError> {
        let _turn = self.turn().await?;
        let mut ctx = self.decision_ctx(actor)?;
        let session = self.session();
        let bill = self
            .lock_projection()
            .bill(bill_id)
            .ok_or(AppError::UnknownBill)?;
        self.refuse_parked(bill_id)?;
        if !session
            .reason_codes
            .accepts(reason_code_id, ReasonAction::WaiveFee)
        {
            return Err(AppError::ReasonCodeNotValid);
        }
        Bill::step(bill.state, BillTrigger::Reduce).map_err(DomainError::from)?;
        billing::waivable_fee(&bill.fee_rules, &bill.waived_fee_ids, fee_id)?;
        let waived = [&bill.waived_fee_ids[..], &[fee_id]].concat();
        self.refuse_below_paid(
            bill_id,
            &bill,
            bill.reductions(bill.tax_terms.currency_code),
            &waived,
        )?;
        let approver = self.resolve_step_up(&mut ctx, Permission::WaiveFee, approval)?;
        let _decided = decide_bill(
            bill.state,
            BillCommand::WaiveFee {
                pin_verified: approver.is_some(),
            },
            &ctx,
        )?;

        let waived = BillingFeeWaived {
            bill_id,
            fee_id,
            reason_code_id,
        };
        let (envelope, message) = self.prepare(&ctx, &waived)?;
        let mut envelopes = vec![envelope];
        let mut messages = vec![message];
        // One transaction for the waive and the approval that let it through: a log holding the
        // waive without it would show money forgiven by nobody who could forgive it.
        if let Some(approver) = approver {
            let record = Self::override_record(Permission::WaiveFee, approver, None);
            let (envelope, message) = self.prepare(&ctx, &record)?;
            envelopes.push(envelope);
            messages.push(message);
        }
        self.append_and_publish(envelopes, messages).await?;

        self.lock_projection().waive_fee_record(bill_id, fee_id);
        self.bill_totals(bill_id)
    }
}

/// Refuses a reason the store does not publish for a discount.
fn discount_reason_accepted(
    session: &EdgeSession,
    reason_code_id: ReasonCodeId,
) -> Result<(), AppError> {
    if !session
        .reason_codes
        .accepts(reason_code_id, ReasonAction::Discount)
    {
        return Err(AppError::VoidReasonNotValid);
    }
    Ok(())
}

/// What a discount can reduce: the pre-tax base, every class of it. Tax follows from it, so
/// reducing past it would make the tax negative before the total was.
pub(super) fn reducible_base(
    class_bases: &[ClassBase],
    currency: CurrencyCode,
) -> Result<Money, AppError> {
    let mut reducible = Money::zero(currency);
    for base in class_bases {
        reducible = reducible
            .checked_add(base.amount)
            .map_err(DomainError::from)?;
    }
    Ok(reducible)
}

/// The amount `asked` takes off, and the rate it was entered as where it was one, as the store's
/// `billing` node allows (ADR-0314 decisions 3 and 5): a rate of what is left to reduce, `reducible`
/// less the `applied` reductions, rounded by the store's mode.
fn asked_amount(
    session: &EdgeSession,
    asked: DiscountAsked,
    reducible: Money,
    applied: Money,
) -> Result<(Money, Option<Ratio>), AppError> {
    let entry = session.billing.discount_entry();
    match asked {
        DiscountAsked::Amount(amount) if entry.takes_amount() => Ok((amount, None)),
        DiscountAsked::Rate(rate) if entry.takes_rate() => {
            let remaining = reducible.checked_sub(applied).map_err(DomainError::from)?;
            let mode = session.billing.discount_rate_rounding().rounding();
            Ok((discount_from_rate(remaining, rate, mode)?, Some(rate)))
        }
        DiscountAsked::Amount(_) | DiscountAsked::Rate(_) => Err(AppError::DiscountEntryOff),
    }
}
