// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How the cloud numbers and records a correction of an issued invoice
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)
//! decision 5, [ADR-0245](../../../../docs/adr/0245-an-invoiced-bill-is-corrected-by-the-route-the-store-chooses.md)).
//!
//! One path for both callers: the console's `POST /admin/einvoices/{invoice_id}/correct`, and the
//! feed when a store voids a bill whose invoice was issued. A correction is a new invoice under the
//! tenant's correction symbol (ADR-0240 decision 6), the next number of that symbol's gapless
//! sequence, recorded `PENDING`, and it never takes an invoice below zero. Which errors need which
//! kind is to be confirmed by legal or the accountant.

use std::sync::Arc;

use pos_country::CountryModule;
use pos_proto::einvoice::{EInvoiceKind, PublishedEInvoice};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use store_postgres::{HeldVoidRow, RecordOutcome, SubmissionRow};

use super::feed::{
    FeedFuture, STATE_PENDING, STATE_REJECTED, SubmissionStore, is_taken, kind_token,
};
use super::store_date::{StorePlace, local_date, store_place, written};
use super::symbols::{SymbolLedger, allocate};
use crate::config_tree::ConfigTreeStore;

/// Why a correction was not recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionError {
    /// The adjustment would take the invoice below zero.
    BelowZero,
    /// The store's country has no rule to allocate the tenant's correction symbol from.
    NoRule,
    /// The store has no timezone published, so its date cannot be told (ADR-0391 decision 2).
    NoTimezone,
    /// The named store could not be read or written.
    Unavailable(&'static str),
}

/// A correction to record: its kind, and for an adjustment the change (negative for down), for a
/// replacement the new total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Correction {
    /// `ADJUSTMENT` or `REPLACEMENT`.
    pub kind: EInvoiceKind,
    /// The change or the new total, in the minor unit.
    pub total_minor: i64,
}

/// What the invoice stands at after its corrections so far: its total, replaced by each replacement
/// and moved by each adjustment, in the order they were recorded.
#[must_use]
pub fn standing_total(original: &SubmissionRow, earlier: &[SubmissionRow]) -> i64 {
    earlier.iter().fold(original.total_minor, |total, row| {
        if row.kind == "REPLACEMENT" {
            row.total_minor
        } else {
            total.saturating_add(row.total_minor)
        }
    })
}

/// The correction a void of the whole bill needs under `kind`: an adjustment of the standing total
/// down to zero, or a replacement of zero. `None` once the invoice already stands at zero or below,
/// so a void read twice is corrected once.
#[must_use]
pub fn void_correction(kind: EInvoiceKind, standing: i64) -> Option<Correction> {
    (standing > 0).then(|| match kind {
        EInvoiceKind::Replacement => Correction {
            kind: EInvoiceKind::Replacement,
            total_minor: 0,
        },
        EInvoiceKind::Unspecified | EInvoiceKind::Original | EInvoiceKind::Adjustment => {
            Correction {
                kind: EInvoiceKind::Adjustment,
                total_minor: standing.saturating_neg(),
            }
        }
    })
}

impl Correction {
    /// Whether `row` is this correction of `original`, already recorded.
    #[must_use]
    pub fn is_recorded_as(&self, original: &SubmissionRow, row: &SubmissionRow) -> bool {
        row.corrects_invoice_number.as_ref() == Some(&original.invoice_number)
            && row.kind == kind_token(self.kind)
            && row.total_minor == self.total_minor
    }
}

/// Numbers `correction` of `original` under the tenant's correction symbol and records it as
/// `invoice_id`, `PENDING` and due at once; answers the row recorded under that id, and whether this
/// call recorded it. The correction is dated at `place`, and its symbol is the ledger's for that year, or
/// allocated from the country's rule.
///
/// # Errors
///
/// [`CorrectionError::BelowZero`] for an adjustment past zero; [`CorrectionError::NoRule`] when no
/// symbol can be allocated; [`CorrectionError::Unavailable`] when a store cannot be reached.
pub async fn record_correction(
    submissions: &dyn SubmissionStore,
    ledger: &dyn SymbolLedger,
    place: &StorePlace,
    original: &SubmissionRow,
    correction: Correction,
    invoice_id: Ulid,
    now: Timestamp,
) -> Result<(SubmissionRow, bool), CorrectionError> {
    let tenant = original
        .tenant_id
        .parse::<Ulid>()
        .map(TenantId::new)
        .map_err(|_| CorrectionError::Unavailable("e-invoice submissions"))?;
    let earlier = submissions
        .corrections_of(tenant, original.invoice_number.clone())
        .await
        .map_err(|_| CorrectionError::Unavailable("e-invoice submissions"))?;
    // The same request, recorded meanwhile, is not counted against itself.
    let id = invoice_id.to_string();
    let earlier: Vec<_> = earlier
        .into_iter()
        .filter(|row| row.invoice_id != id)
        .collect();
    let standing = standing_total(original, &earlier);
    if correction.kind == EInvoiceKind::Adjustment
        && standing.saturating_add(correction.total_minor) < 0
    {
        return Err(CorrectionError::BelowZero);
    }
    // One reading of the clock, in the zone of the store whose invoice is corrected: it dates the
    // correction and picks the year of its symbol (ADR-0391 decision 2).
    let date = place
        .zone
        .as_ref()
        .and_then(|zone| local_date(now, zone))
        .ok_or(CorrectionError::NoTimezone)?;
    let countries = crate::countries::registry();
    let country = place.country.and_then(|code| countries.get(code));
    let symbol = correction_symbol(ledger, country, tenant, date.year(), now).await?;
    let last = submissions
        .last_number(tenant, symbol.clone())
        .await
        .map_err(|_| CorrectionError::Unavailable("e-invoice submissions"))?;
    let sequence = last
        .and_then(|number| {
            number
                .rsplit('/')
                .next()
                .and_then(|n| n.parse::<u32>().ok())
        })
        .unwrap_or(0)
        .saturating_add(1);
    let now_ms = now.as_milliseconds_since_epoch();
    let row = SubmissionRow {
        invoice_id: invoice_id.to_string(),
        invoice_number: format!("{symbol}/{sequence:08}"),
        kind: kind_token(correction.kind).to_owned(),
        issued_on: written(date),
        total_minor: correction.total_minor,
        buyer_subject_id: None,
        corrects_invoice_number: Some(original.invoice_number.clone()),
        state: STATE_PENDING.to_owned(),
        failed_attempts: 0,
        next_attempt_ms: now_ms,
        authority_reference: None,
        refusal: None,
        recorded_at_ms: now_ms,
        updated_at_ms: now_ms,
        ..original.clone()
    };
    let unreachable = |_| CorrectionError::Unavailable("e-invoice submissions");
    match submissions.record(row.clone()).await.map_err(unreachable)? {
        RecordOutcome::New => return Ok((row, true)),
        // Another correction took this number meanwhile: asked again, this one takes the next.
        RecordOutcome::NumberTaken => {
            return Err(CorrectionError::Unavailable("e-invoice submissions"));
        }
        RecordOutcome::Known => {}
    }
    // The id was recorded meanwhile, by a request sent twice: that one stands, and the caller sees
    // whether it is this correction.
    submissions
        .get(tenant, invoice_id)
        .await
        .map_err(unreachable)?
        .map(|row| (row, false))
        .ok_or(CorrectionError::Unavailable("e-invoice submissions"))
}

/// The tenant's correction symbol for `year`: the ledger's, or a new one allocated from
/// `country`'s rule (ADR-0240 decision 6).
async fn correction_symbol(
    ledger: &dyn SymbolLedger,
    country: Option<&dyn CountryModule>,
    tenant: TenantId,
    year: i16,
    now: Timestamp,
) -> Result<String, CorrectionError> {
    let year_digits = format!("{:02}", year.rem_euclid(100));
    let held = ledger
        .list(tenant)
        .await
        .map_err(|_| CorrectionError::Unavailable("e-invoice symbol ledger"))?;
    if let Some(record) = held.iter().find(|record| {
        record.store_id.is_none() && record.symbol.get(2..4) == Some(year_digits.as_str())
    }) {
        return Ok(record.symbol.clone());
    }
    allocate(ledger, country, tenant, None, None, year, now)
        .await
        .map(|record| record.symbol)
        .map_err(|_| CorrectionError::NoRule)
}

/// What a correction reads of a store's configuration: its effective `einvoice` node and its
/// country. Object-safe, so the feed holds it beside the ledger.
pub trait StoreEInvoice: std::fmt::Debug + Send + Sync {
    /// The store's effective `einvoice` node (the default where none is published) and the place
    /// its `locale` node names.
    fn read(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> FeedFuture<'_, (PublishedEInvoice, StorePlace)>;
}

/// [`StoreEInvoice`] over the configuration trees.
#[derive(Debug, Clone)]
pub struct Trees<Cfg>(pub Cfg);

impl<Cfg: ConfigTreeStore + std::fmt::Debug + Send + Sync> StoreEInvoice for Trees<Cfg> {
    fn read(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> FeedFuture<'_, (PublishedEInvoice, StorePlace)> {
        Box::pin(async move {
            let Some(tree) = self
                .0
                .load(tenant, store)
                .await
                .map_err(|e| e.to_string())?
            else {
                return Ok((PublishedEInvoice::default(), StorePlace::default()));
            };
            let node = tree
                .record
                .effective()
                .get(PublishedEInvoice::NODE)
                .and_then(|node| serde_json::from_value(node.clone()).ok())
                .unwrap_or_default();
            Ok((node, store_place(&tree.record)))
        })
    }
}

/// What the feed corrects a voided bill with: the stores' settings and the symbol ledger, and the
/// queue it records a store's correction requests in (ADR-0250).
#[derive(Clone)]
pub struct Corrector {
    /// The stores' `einvoice` nodes and places.
    pub settings: Arc<dyn StoreEInvoice>,
    /// The tenants' symbols.
    pub ledger: Arc<dyn SymbolLedger>,
    /// The correction requests waiting for HQ.
    pub requests: Arc<dyn super::requests::CorrectionRequests>,
    /// The voids whose bill's invoice has not arrived (ADR-0349), or has no number yet.
    pub voids: Arc<dyn super::held_voids::HeldVoids>,
    /// Where a vendor's number for a pending invoice is written for the store (ADR-0251).
    pub numbers: Arc<dyn super::vendor_numbers::VendorNumbers>,
}

impl core::fmt::Debug for Corrector {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Corrector")
    }
}

/// What came of a voided bill's invoice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoidOutcome {
    /// A correction was recorded.
    Corrected,
    /// There is nothing to correct, or nothing more the feed can do.
    Nothing,
    /// The void is held until the invoice arrives or the vendor numbers it.
    Held,
}

/// Applies the voids of `store` that waited for the vendor's number of their invoice, now that it is
/// known, and answers how many corrections that recorded. One that cannot be applied stays held for the
/// next pass and stops no other.
///
/// # Errors
///
/// The held voids could not be read.
pub async fn apply_numbered_voids(
    corrector: &Corrector,
    submissions: &dyn SubmissionStore,
    tenant: TenantId,
    store: StoreId,
    now: Timestamp,
) -> Result<u32, String> {
    let mut corrected = 0_u32;
    for held in corrector.voids.numbered(tenant, store).await? {
        match apply_held_void(corrector, submissions, tenant, store, held.bill_id, now).await {
            Ok(one) => corrected = corrected.saturating_add(u32::from(one)),
            Err(error) => {
                tracing::warn!(%error, %store, "a held void could not be applied; it is tried again");
            }
        }
    }
    Ok(corrected)
}

/// Applies the void held for a bill whose invoice has now been recorded, if there is one, and lets go of
/// it unless it waits for the vendor's number. `true` when a correction was recorded. Read again after a
/// failure, it records nothing twice.
///
/// # Errors
///
/// As [`correct_voided_bill`].
pub async fn apply_held_void(
    corrector: &Corrector,
    submissions: &dyn SubmissionStore,
    tenant: TenantId,
    store: StoreId,
    bill_id: String,
    now: Timestamp,
) -> Result<bool, String> {
    let Some(held) = corrector.voids.held(tenant, store, bill_id.clone()).await? else {
        return Ok(false);
    };
    let void_event = held
        .void_event_id
        .parse::<Ulid>()
        .map_err(|error| error.to_string())?;
    let applied = match held.applied_kind.as_deref() {
        Some("ADJUSTMENT") => Some(EInvoiceKind::Adjustment),
        Some("REPLACEMENT") => Some(EInvoiceKind::Replacement),
        _ => None,
    };
    let outcome = correct_voided_bill(
        corrector,
        submissions,
        tenant,
        store,
        bill_id.clone(),
        (void_event, applied),
        now,
    )
    .await?;
    if outcome != VoidOutcome::Held {
        corrector.voids.release(tenant, store, bill_id).await?;
    }
    Ok(outcome == VoidOutcome::Corrected)
}

/// Corrects the invoice of a bill the store voided at the till (ADR-0245): a correction to zero,
/// recorded as the void event's id so a void read twice is recorded once. The void is held
/// ([`super::held_voids`]) when the bill has no invoice, which may still arrive, and when the vendor has
/// not numbered it yet: a correction names the number it corrects (ADR-0251 decision 3), and only this
/// bill waits for it.
///
/// Its kind is the one the store applied
/// ([ADR-0256](../../../../docs/adr/0256-a-voided-bills-invoice-is-corrected-by-the-kind-the-store-applied.md)
/// decision 3): `applied`, the kind the void carries; else the kind of the bill's approved
/// correction request, which HQ approved; else today's `einvoice.correction_kind`, for a void from an
/// edge that writes no kind.
///
/// # Errors
///
/// A store could not be reached; the feed keeps its cursor and reads the void again. A country with
/// no correction symbol rule is logged and skipped, and the invoice stays for HQ to correct.
pub async fn correct_voided_bill(
    corrector: &Corrector,
    submissions: &dyn SubmissionStore,
    tenant: TenantId,
    store: StoreId,
    bill_id: String,
    (void_event, applied): (Ulid, Option<EInvoiceKind>),
    now: Timestamp,
) -> Result<VoidOutcome, String> {
    let held = |waits_for_number| HeldVoidRow {
        tenant_id: tenant.to_string(),
        store_id: store.to_string(),
        bill_id: bill_id.clone(),
        void_event_id: void_event.to_string(),
        applied_kind: applied.map(|kind| kind_token(kind).to_owned()),
        held_at_ms: now.as_milliseconds_since_epoch(),
        waits_for_number,
    };
    let Some(original) = submissions
        .original_for_bill(tenant, store, bill_id.clone())
        .await?
    else {
        corrector.voids.hold(held(false)).await?;
        return Ok(VoidOutcome::Held);
    };
    let pending = super::vendor_numbers::is_pending(&original.invoice_number);
    if is_taken(&original.invoice_number) || (pending && original.state == STATE_REJECTED) {
        // It has no number of its own and never will, so there is nothing a correction could name.
        tracing::error!(store = %store, invoice_id = %original.invoice_id, "a voided bill's invoice was refused before it had a number; HQ settles it with the provider");
        return Ok(VoidOutcome::Nothing);
    }
    if pending {
        corrector.voids.hold(held(true)).await?;
        return Ok(VoidOutcome::Held);
    }
    let earlier = submissions
        .corrections_of(tenant, original.invoice_number.clone())
        .await?;
    let (node, place) = corrector.settings.read(tenant, store).await?;
    let kind = match applied {
        Some(kind) => kind,
        None => match corrector
            .requests
            .approved_for_bill(tenant, store, original.bill_id.clone())
            .await?
        {
            Some(approved) if approved.kind == "REPLACEMENT" => EInvoiceKind::Replacement,
            Some(approved) if approved.kind == "ADJUSTMENT" => EInvoiceKind::Adjustment,
            _ => node.correction_kind(),
        },
    };
    let Some(correction) = void_correction(kind, standing_total(&original, &earlier)) else {
        return Ok(VoidOutcome::Nothing);
    };
    match record_correction(
        submissions,
        corrector.ledger.as_ref(),
        &place,
        &original,
        correction,
        void_event,
        now,
    )
    .await
    {
        Ok(_) => Ok(VoidOutcome::Corrected),
        Err(CorrectionError::Unavailable(what)) => Err(format!("{what} unreachable")),
        Err(error) => {
            tracing::error!(?error, store = %store, "a voided bill's invoice could not be corrected; HQ corrects it in the console");
            Ok(VoidOutcome::Nothing)
        }
    }
}

/// `YYYY-MM-DD` of `ms` in UTC, for the operator's own records: an invoice's date is its store's
/// ([`super::store_date`]).
#[must_use]
pub fn utc_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests;
