// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A tax rate that changes while a bill is open
//! ([ADR-0355](../../../../../docs/adr/0355-a-bill-keeps-the-terms-it-opened-with.md) decisions 5 and 6).
//!
//! A bill keeps the rates it opened with. At a store whose `locale.tax_point` is `TAX_POINT_SETTLED`, an
//! unpaid bill whose rates have changed is not paid until somebody takes the new ones, which is recorded:
//! the total a guest was shown never changes by itself.

use pos_core::StateMachine as _;
use pos_core::billing::{self, BillTotals};
use pos_core::decision::Actor;
use pos_core::error::DomainError;
use pos_core::machines::{Bill, BillTrigger};
use pos_core::permission::Permission;
use pos_proto::events::{BillTaxRate, BillingBillRetaxed};
use pos_proto::ids::BillId;
use pos_proto::locale::TaxPoint;

use crate::app::{AppError, BillRecord, Edge};
use crate::store::EdgeStore;

impl<S: EdgeStore> Edge<S> {
    /// Has an unpaid bill computed under the store's current tax rates, and answers with what it now owes.
    /// Its price posture, rounding, currency and fees stay as they were. A bill whose rates stand, because
    /// nothing changed for it, because the store taxes a bill as it opens, or because something is paid
    /// towards it, is answered as it is and nothing is recorded.
    ///
    /// # Errors
    ///
    /// [`AppError::UnknownBill`]; [`AppError::Card`] while the bill waits on a card;
    /// [`AppError::Domain`] for a bill that is not open or a person who may not open one; or
    /// [`AppError::Port`] if the store cannot be written.
    pub async fn retax_bill(&self, actor: Actor, bill_id: BillId) -> Result<BillTotals, AppError> {
        let _turn = self.turn().await?;
        let ctx = self.decision_ctx(actor)?;
        ctx.require(Permission::OpenBill)?;
        let bill = self
            .lock_projection()
            .bill(bill_id)
            .ok_or(AppError::UnknownBill)?;
        self.refuse_parked(bill_id)?;
        Bill::step(bill.state, BillTrigger::Reduce).map_err(DomainError::from)?;
        if let Some(tax_rates) = self.changed_rates(bill_id, &bill)? {
            let retaxed = BillingBillRetaxed { bill_id, tax_rates };
            self.commit_and_publish(&ctx, &retaxed).await?;
            self.lock_projection()
                .set_bill_rates(bill_id, retaxed.tax_rates);
        }
        self.bill_totals(bill_id)
    }

    /// Refuses a payment on a bill whose rates are to be taken again first.
    ///
    /// # Errors
    ///
    /// [`AppError::BillRatesChanged`]; or [`AppError`] if the bill cannot be read.
    pub(in crate::app) fn refuse_changed_rates(&self, bill_id: BillId) -> Result<(), AppError> {
        let bill = self
            .lock_projection()
            .bill(bill_id)
            .ok_or(AppError::UnknownBill)?;
        match self.changed_rates(bill_id, &bill)? {
            Some(_) => Err(AppError::BillRatesChanged),
            None => Ok(()),
        }
    }

    /// The store's current rates for the bill, where they would tax it otherwise than it is taxed and it
    /// may still take them. A store with no rate now for something on the bill leaves it as it is.
    fn changed_rates(
        &self,
        bill_id: BillId,
        bill: &BillRecord,
    ) -> Result<Option<Vec<BillTaxRate>>, AppError> {
        let stands = match bill.tax_terms.tax_point.known().effective() {
            TaxPoint::BillOpened => true,
            TaxPoint::Settled | TaxPoint::Unspecified => {
                self.lock_projection().paid(bill_id).is_some()
            }
        };
        if stands {
            return Ok(None);
        }
        let session = self.session();
        let mut order = self.bill_snapshot(bill, &session)?;
        let current = BillTaxRate::on_channel(&session.tax_rates, order.sales_channel);
        if current == order.terms.tax_rates || order.class_bases.is_empty() {
            return Ok(None);
        }
        let mut taxed = |rates: Vec<BillTaxRate>| {
            order.terms.tax_rates = rates;
            order.rates = order.terms.rate_table(order.sales_channel);
            billing::assemble(&Self::bill_input(
                &order,
                &bill.fee_rules,
                &bill.waived_fee_ids,
                bill.reductions(order.terms.currency_code),
            ))
            .map(|totals| totals.tax_lines)
            .ok()
        };
        let before = taxed(bill.tax_terms.tax_rates.clone());
        let now = taxed(current.clone());
        Ok((now.is_some() && now != before).then_some(current))
    }
}

#[cfg(test)]
mod tests;
