// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Bill routes: open a bill on a table, open one on an order, settle it (P5, ADR-0093), and print a
//! settled bill's receipt again as a copy (ADR-0164).
//!
//! Settling proves the payments sum **exactly** to what the bill assembles to (ADR-0028) and
//! allocates the gapless per-store receipt number (ADR-0025). The response carries the receipt
//! number and a `print_receipt` flag; the printing itself runs after the commit, over the
//! [`Printers`](crate::printing::Printers) dispatcher the composition layers in
//! ([ADR-0100](../../../../docs/adr/0100-receipt-and-ticket-printing.md)) — so a printer that is down
//! never unwinds a bill the guest has already paid, and the response says what actually came out.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use pos_core::billing::Payment;
use pos_core::decision::Actor;
use pos_ports::event_store::EventStore;
use pos_ports::subject_store::SubjectStore;
use pos_proto::WireEnum;
use pos_proto::ids::{BillId, FeeId, OrderId, OrderLineId, ReasonCodeId, TableId};
use pos_proto::money::{Money, Ratio};
use pos_proto::{Open, PaymentMethod, UnknownEnumValue};

use crate::app::{Approval, BillView, BuyerDetails, DiscountAsked, Edge, TillScope};
use crate::http::check::{CheckFeeLine, CheckResponse, check_fee_lines, manual_discount_total};
use crate::http::{bad_request, cash_movements, error_response, parse_ulid, shifts};
use crate::printing::{PrintOutcome, Printers};

mod receipt_prints;

pub(crate) use receipt_prints::{ReceiptPaper, print_receipt_for};

/// One payment a device applies to a bill: how it was paid, what the guest handed over, what was put
/// against the total, and what they left. Change is what is left of `tendered` once
/// `applied_to_bill` and `tip` are taken out of it.
///
/// `method` arrives as an [`Open`] enum so an unrecognised token is a clean rejection rather than a
/// deserialise failure; [`Self::into_payment`] is the domain boundary that refuses an unspecified or
/// unknown method.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct PaymentRequest {
    method: Open<PaymentMethod>,
    tendered: Money,
    applied_to_bill: Money,
    /// The tip on this tender. Optional, so a device that takes no tips — or one built before the
    /// field existed — settles exactly as before. It replaces the request's `tips` list, which
    /// carried tips beside the payments with no correspondence to them (roadmap **B1.3**).
    #[serde(default)]
    tip: Option<Money>,
}

impl PaymentRequest {
    /// Resolves the wire payment into a domain [`Payment`], refusing an unspecified or unrecognised
    /// method — the wire tolerates `UNSPECIFIED`, a real payment does not.
    pub(crate) fn into_payment(self) -> Result<Payment, UnknownEnumValue> {
        Ok(Payment {
            method: self.method.require()?,
            tendered: self.tendered,
            applied_to_bill: self.applied_to_bill,
            // An absent tip is no tip, in the tendered amount's currency — never a zero in some
            // other currency, which the settlement arithmetic would refuse.
            tip: self
                .tip
                .unwrap_or_else(|| Money::zero(self.tendered.currency_code)),
        })
    }
}

/// A settle request: the payments applied, each carrying the tip taken on it (a separate ledger,
/// never part of the total), and — for a B2B sale — who the tax invoice is for.
///
/// No `Debug`: it can carry a buyer, and a derived one would put that person's name into any log
/// line or rejection message that touched the request (`AGENTS.md` §2).
#[derive(Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SettleRequest {
    payments: Vec<PaymentRequest>,
    /// The corporate customer the invoice is issued to
    /// ([ADR-0107](../../../../docs/adr/0107-the-buyer-is-a-subject.md)). Absent on every ordinary
    /// retail sale, and `#[serde(default)]` so a till built before this field existed settles
    /// exactly as it did.
    #[serde(default)]
    buyer: Option<BuyerRequest>,
    /// The approver for cash into a drawer assigned to somebody else (ADR-0167 decision 9): a code
    /// and PIN, both or neither.
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
}

/// The buyer a till captured for a corporate invoice.
///
/// Personal data, every field of it, so it goes to the store's subject store and never into an
/// event — `Deserialize` only, with no `Debug`, because a derived one would put a buyer's name into
/// the axum rejection message for a malformed body.
#[derive(Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct BuyerRequest {
    name: String,
    #[serde(default)]
    tax_code: Option<String>,
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

impl BuyerRequest {
    /// Resolves the wire buyer into the application layer's, trimming each field and dropping the
    /// ones left empty — a blank line on a legal document reads as a value somebody forgot to type.
    ///
    /// Returns `None` when the name is blank, because a buyer with no name is not a buyer: the one
    /// field both Japan's qualified invoice and India's Rule 46 require is the name.
    fn into_details(self) -> Option<BuyerDetails> {
        let trimmed = |value: Option<String>| {
            value
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            return None;
        }
        Some(BuyerDetails {
            name,
            tax_code: trimmed(self.tax_code),
            address: trimmed(self.address),
            email: trimmed(self.email),
        })
    }
}

/// A bill as returned to a device after a command.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct BillResponse {
    bill_id: String,
    /// The bill's state (`BILL_STATE_OPEN`, `BILL_STATE_SETTLED`, …).
    state: String,
    /// The gapless receipt number, once settled. Never a legal invoice number.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    receipt_number: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    total_due: Option<Money>,
    /// The state the bill's table moved to, absent for a counter order that has no table
    /// (ADR-0093). The UI already treated this as optional.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    table_state: Option<String>,
    print_receipt: bool,
    /// What came of that print: `PRINTED`, `NO_PRINTER`, `PRINTER_UNAVAILABLE`, `UNPRINTABLE_TEXT`,
    /// or absent when the settle asked for no receipt (ADR-0100). Until this field existed the till
    /// rendered "Printing receipt…" over a store with no printer wired at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub(crate) receipt_print: Option<String>,
    /// Each paper the settle printed, where the store's print bindings print more than the one
    /// receipt ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)):
    /// the binding, which copy of it, and what came of it. The first is the original, which
    /// `receipt_print` reports. Absent when the settle printed the one receipt, as before.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) receipt_prints: Vec<ReceiptPaper>,
    /// What came of opening the cash drawer on a settle that took cash: `OPENED`, `NO_DRAWER` or
    /// `DRAWER_UNAVAILABLE` ([ADR-0165](../../../../docs/adr/0165-cash-paid-in-and-out-is-counted-in-the-drawer-and-a-no-sale-opening-needs-a-manager.md)). Absent when no cash was taken, because nothing
    /// was asked of the drawer.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false, value_type = Option<cash_movements::DrawerOutcomeSchema>))]
    pub(crate) drawer_open: Option<String>,
    /// The e-invoice the settle issued with it, `1C26MAA/00000042`, when it issued one there and
    /// then ([ADR-0242](../../../../docs/adr/0242-a-receipt-prints-its-invoice-number-and-lookup-code.md)
    /// decision 1). Absent for a deferred invoice, which has no number yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    invoice_number: Option<String>,
    /// The code a guest looks that e-invoice up by: the last ten characters of its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    invoice_lookup_code: Option<String>,
    /// True when the settle issued its e-invoice "number pending": the vendor gives the number
    /// later, and the lookup code works meanwhile
    /// ([ADR-0251](../../../../docs/adr/0251-a-vendor-numbered-invoice-waits-for-its-number-and-the-store-learns-it.md)).
    /// Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    invoice_number_pending: Option<bool>,
}

impl From<BillView> for BillResponse {
    fn from(view: BillView) -> Self {
        Self {
            bill_id: view.bill_id.to_string(),
            state: view.state.as_wire().to_owned(),
            receipt_number: view.receipt_number,
            total_due: view.total_due,
            table_state: view.table_state.map(|state| state.as_wire().to_owned()),
            print_receipt: view.print_receipt,
            receipt_print: None,
            receipt_prints: Vec::new(),
            drawer_open: None,
            invoice_number: view
                .invoice
                .as_ref()
                .and_then(|invoice| invoice.number.clone()),
            invoice_number_pending: view
                .invoice
                .as_ref()
                .and_then(|invoice| invoice.number.is_none().then_some(true)),
            invoice_lookup_code: view.invoice.map(|invoice| invoice.lookup_code),
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/tables/{id}/bill",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.open"))),
    params(
        ("id" = String, Path, description = "The table's id, a ULID"),
    ),
    responses(
        (status = 200, body = BillResponse, description = "The bill opened: its `bill_id`, `state`, `total_due`, and the state \
                                      the table moved to"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/tables/{id}/bill` — open a bill on the order the table holds.
pub(crate) async fn open_table_bill<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(table_id) = parse_ulid(&id).map(TableId::new) else {
        return bad_request("a table id is a ULID");
    };
    respond(edge.open_bill(actor, table_id).await)
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/orders/{id}/bill",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.open"))),
    params(
        ("id" = String, Path, description = "The order's id, a ULID"),
    ),
    responses(
        (status = 200, body = BillResponse, description = "The bill opened: its `bill_id`, `state`, `total_due`, and the state \
                                      its table moved to where the order has a table"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "orders",
))]
/// `POST /api/orders/{id}/bill` — open a bill on an order, table or no table.
///
/// The counter's route, and the one that makes takeaway revenue collectable: a relayed or QR-counter
/// order is tableless by design (ADR-0064), so `/api/tables/{id}/bill` can never reach it
/// ([ADR-0093](../../../../docs/adr/0093-bill-keyed-on-order.md)). A floor order billed through here
/// still makes its table's `Occupied → AwaitingPayment` move, because the domain decides that from
/// the order, not from which route was called.
pub(crate) async fn open_for_order<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_id) = parse_ulid(&id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    respond(edge.open_bill_for_order(actor, order_id).await)
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/settle",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["billing.payment.take", "cash.drawer.override_assignment"]))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
    ),
    request_body(
        content = SettleRequest, description = "`payments`, each with its `method`, `tendered`, `applied_to_bill` and optional `tip`; \
                       an optional `buyer` for a corporate invoice, which is personal data and is never \
                       logged; and `approver_code` and `approver_pin` where cash goes into a drawer assigned \
                       to somebody else. Both are secrets and are never logged",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = BillResponse, description = "Settled: the bill with its receipt number and `total_due`, the state \
                                      its table moved to, and what came of the receipt print \
                                      (`receipt_print`) and of opening the drawer (`drawer_open`) where \
                                      those were asked for"),
        (status = 400, description = "The id is not a ULID, a payment method is unknown or not accepted as \
                                      tender here, or the buyer's tax code is not well formed for this \
                                      country"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; cash into \
                                      somebody else's drawer needs an approval that was missing or refused, \
                                      or the approver is locked out; or this box was superseded by a \
                                      replacement"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/settle` — settle a bill with the applied payments.
pub(crate) async fn settle_bill<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(id): Path<String>,
    Json(request): Json<SettleRequest>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    let Ok(payments) = request
        .payments
        .into_iter()
        .map(PaymentRequest::into_payment)
        .collect::<Result<Vec<Payment>, _>>()
    else {
        return bad_request("a payment method must be a known method");
    };
    // The store must accept every tendered method (ADR-0080, M7). A store with no `tender` node
    // published accepts any known method; once one is published, a payment by a method it does not
    // list is refused before the bill is settled.
    let session = edge.session();
    if !payments
        .iter()
        .all(|payment| session.tender_accepted(payment.method))
    {
        return bad_request("this store does not accept one of those payment methods as tender");
    }
    // The buyer, when this is a B2B sale (ADR-0107). Its registration number is checked for
    // *shape* by the compiled-in country module and never for existence: existence is a call to the
    // authority, and a cashier has to be able to take a corporate customer's number with the line
    // down. A country this build does not carry stores the number unchecked, which is the same
    // posture the cloud takes for a store profile it cannot validate.
    let buyer = request.buyer.and_then(BuyerRequest::into_details);
    if let Some(buyer) = buyer.as_ref()
        && let Some(tax_code) = buyer.tax_code.as_ref()
        && !tax_code_is_well_formed(tax_code)
    {
        return bad_request("that is not a well-formed tax code for this country");
    }

    // Which till took the money decides the drawer it goes into (ADR-0167 decision 6). A binding
    // that cannot be read refuses cash rather than guess, as a till's paper is refused; any other
    // tender is then no till's.
    let takes_cash = payments
        .iter()
        .any(|payment| payment.method == PaymentMethod::Cash);
    let scope = match shifts::till_scope(&edge, printers.as_deref(), actor, None).await {
        Ok(scope) => scope,
        Err(error) if takes_cash => return error_response(&error),
        Err(error) => {
            tracing::warn!(%error, "the till a device is could not be read; its tender is no till's");
            TillScope::default()
        }
    };
    let approval = request
        .approver_code
        .zip(request.approver_pin)
        .map(|(code, pin)| Approval { code, pin });
    let outcome = edge
        .settle_bill_at(
            actor,
            scope,
            bill_id,
            payments,
            buyer.as_ref(),
            approval.as_ref(),
        )
        .await;
    let Ok(view) = outcome else {
        return respond(outcome);
    };

    // After the commit, never before: a printer that is down must not unwind a settled bill, and a
    // rolled-back settle must never have printed (ADR-0100, `Edge::settle_bill`).
    let mut response = BillResponse::from(view.clone());
    // The drawer before the paper: the cashier needs the change before the guest needs the receipt.
    if view.open_drawer {
        let opened =
            cash_movements::open_drawer_through(printers.as_deref(), &edge, view.drawer_till).await;
        response.drawer_open = Some(opened.as_wire().to_owned());
    }
    if view.print_receipt {
        let printed = print_receipt_for(
            printers.as_deref(),
            &edge,
            actor.device_id,
            &view,
            buyer.as_ref(),
        )
        .await;
        response.record_receipt_prints(&printed);
    }
    Json(response).into_response()
}

/// What a copy's press reports back to the till (ADR-0164).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct ReprintResponse {
    bill_id: BillId,
    receipt_number: u64,
    /// Which copy this was, counting from 1.
    copy_number: u32,
    /// What came of the printing, as the settle reports it: `PRINTED`, `NO_PRINTER`, and so on.
    receipt_print: &'static str,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/receipt/reprint",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.receipt.reprint"))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
    ),
    responses(
        (status = 200, body = ReprintResponse, description = "The copy, counted: the bill, its receipt number, which copy this was, \
                                      and what came of printing it (`receipt_print`)"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/receipt/reprint` — print a settled bill's receipt again, as a copy marked
/// COPY under the same number, and count it
/// ([ADR-0164](../../../../docs/adr/0164-a-receipt-is-reprinted-as-a-marked-copy-and-every-reprint-is-counted.md)).
///
/// The copy is counted when it is asked for (`billing.receipt.reprinted`), then printed, so a
/// printer that is down still leaves the copy on the record, and the answer says what came out.
pub(crate) async fn reprint_receipt<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(id): Path<String>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    let copy = match edge.reprint_receipt(actor, bill_id).await {
        Ok(copy) => copy,
        Err(error) => return error_response(&error),
    };
    // The buyer's details are read again from the subject store, never from the log. A record the
    // retention sweep has scrubbed leaves the copy without them, which is what the law asked for.
    let buyer = match copy.buyer_subject_id {
        Some(subject_id) => edge.buyer_of(subject_id).await.ok().flatten(),
        None => None,
    };
    let printed = match printers.as_deref() {
        Some(printers) => {
            // At the printer of the till the copy was asked for at (ADR-0160 decision 4), with
            // the template of its order's channel (ADR-0207).
            printers
                .print_bill_copy(&edge, actor, &copy, buyer.as_ref())
                .await
        }
        None => PrintOutcome::NoPrinter,
    };
    Json(ReprintResponse {
        bill_id: copy.bill_id,
        receipt_number: copy.receipt_number,
        copy_number: copy.copy_number,
        receipt_print: printed.as_wire(),
    })
    .into_response()
}

/// Whether a buyer's registration number is well formed for the country this binary carries.
///
/// A build with no `country-*` feature carries an empty registry and accepts anything: refusing
/// every corporate invoice because nobody compiled a country in would make the store *less* able to
/// trade than before the field existed. A build that does carry one applies it — format only.
fn tax_code_is_well_formed(tax_code: &str) -> bool {
    crate::countries::registry()
        .modules()
        .all(|module| module.is_valid_tax_code(tax_code))
}

/// Maps a bill command outcome to a response.
fn respond(outcome: Result<BillView, crate::app::AppError>) -> Response {
    match outcome {
        Ok(view) => Json(BillResponse::from(view)).into_response(),
        Err(error) => error_response(&error),
    }
}

/// A bill void as a till asks for it: the reason from the store's managed list, plus the manager's
/// badge and PIN — which, unlike a line's, are needed every time.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct VoidBillRequest {
    pub(crate) reason_code_id: ReasonCodeId,
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
}

impl VoidBillRequest {
    pub(crate) fn approval(&self) -> Option<Approval> {
        let code = self.approver_code.clone()?;
        let pin = self.approver_pin.clone()?;
        Some(Approval { code, pin })
    }
}

/// A fee waive as a till asks for it: the reason from the store's managed list, plus the badge
/// and PIN of somebody who holds `billing.fee.waive` where the person acting needs one
/// ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md) decision 5).
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct WaiveFeeRequest {
    reason_code_id: ReasonCodeId,
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
}

impl WaiveFeeRequest {
    fn approval(&self) -> Option<Approval> {
        let code = self.approver_code.clone()?;
        let pin = self.approver_pin.clone()?;
        Some(Approval { code, pin })
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/fees/{fee_id}/waive",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.fee.waive"))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
        ("fee_id" = String, Path, description = "The fee's id, a ULID"),
    ),
    request_body(
        content = WaiveFeeRequest, description = "`reason_code_id`, with `approver_code` and `approver_pin` of somebody who may waive \
                       the fee where the person acting may not. Both are secrets and are never logged",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = CheckResponse, description = "What the bill now owes, in the shape `GET /api/orders/{id}/check` \
                                      answers with, from the edge's own arithmetic"),
        (status = 400, description = "An id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; the waive \
                                      needs an approval that was missing or refused, or the approver is \
                                      locked out; or this box was superseded by a replacement"),
        (status = 409, description = "Refused: the fee is not waivable (`FEE_NOT_WAIVABLE`), the bill does \
                                      not charge it (`FEE_NOT_ON_BILL`), the bill is not open, or the person \
                                      lacks the permission. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/fees/{fee_id}/waive` — waive one of an open bill's fees, citing a reason
/// (ADR-0159 decision 5).
///
/// Answers with the bill as it now stands, in the shape of its check, so the till redraws it from
/// the edge's arithmetic and never subtracts the fee itself: the fee's tax goes with it. A fee
/// that is not waivable answers `409 FEE_NOT_WAIVABLE`, one the bill does not charge
/// `409 FEE_NOT_ON_BILL`, and a bill that is not open `409 TRANSITION_REFUSED`.
pub(crate) async fn waive_fee<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path((id, fee_id)): Path<(String, String)>,
    Json(request): Json<WaiveFeeRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    let Some(fee_id) = parse_ulid(&fee_id).map(FeeId::new) else {
        return bad_request("a fee id is a ULID");
    };
    let approval = request.approval();
    match edge
        .waive_fee(
            actor,
            bill_id,
            fee_id,
            request.reason_code_id,
            approval.as_ref(),
        )
        .await
    {
        Ok(totals) => Json(CheckResponse::of(&totals, &edge.session())).into_response(),
        Err(error) => error_response(&error),
    }
}

/// A discount as a till asks for it: how much, why, and the manager standing at the till for it.
///
/// How much is exactly one of `amount` and `rate`
/// ([ADR-0314](../../../../docs/adr/0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)
/// decision 1). The approval is optional in the shape: a discount within the person's ceiling
/// (ADR-0303) goes through without one, and the edge answers `403` when a manager is the missing
/// piece.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct DiscountRequest {
    /// How much comes off, in minor units, greater than zero. `billing.discount.applied` records
    /// an amount whichever way the discount was entered.
    #[serde(default)]
    amount: Option<Money>,
    /// Or what share of what is left to reduce on the bill comes off: an exact ratio above 0% and
    /// at most 100% (`{"numerator": 10, "denominator": 100}` is 10%). The edge turns it into an
    /// amount, once, by the store's `billing.discount_rate_rounding`, so the till never computes
    /// money (§14.2).
    #[serde(default)]
    rate: Option<Ratio>,
    reason_code_id: ReasonCodeId,
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
}

impl DiscountRequest {
    /// How the discount was entered, or why the request is malformed: neither or both of `amount`
    /// and `rate`, an amount not above zero, or a rate not above 0% and at most 100%.
    fn asked(&self) -> Result<DiscountAsked, &'static str> {
        match (self.amount, self.rate) {
            (Some(amount), None) if amount.amount_minor > 0 => Ok(DiscountAsked::Amount(amount)),
            // Nothing off is not a discount, and a negative one is a way to add to a bill without
            // selling anything. Both are malformed rather than refused by the domain.
            (Some(_), None) => Err("a discount is greater than zero"),
            (None, Some(rate))
                if rate.numerator() > 0
                    && rate.denominator().get() > 0
                    && rate.numerator() <= rate.denominator().get() =>
            {
                Ok(DiscountAsked::Rate(rate))
            }
            (None, Some(_)) => Err("a discount's rate is above 0% and at most 100%"),
            (None, None) | (Some(_), Some(_)) => {
                Err("a discount is exactly one of an amount and a rate")
            }
        }
    }

    fn approval(&self) -> Option<Approval> {
        let code = self.approver_code.clone()?;
        let pin = self.approver_pin.clone()?;
        Some(Approval { code, pin })
    }
}

/// What the bill comes to once the discount is on it — the edge's own arithmetic, so the till never
/// subtracts a discount from a total itself and arrives at a different tax.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct DiscountResponse {
    subtotal: Money,
    discount_total: Money,
    comp_total: Money,
    /// What the person-given discounts on the bill now come to, this one included: D in
    /// [ADR-0325](../../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md),
    /// from which the till redraws the person's headroom on this bill.
    manual_discount_total: Money,
    tax_total: Money,
    total_due: Money,
    /// Each fee on the bill once the discount is on it, as the check reads list them: a
    /// percentage taken after discounts moves with the discount (ADR-0159).
    fee_lines: Vec<CheckFeeLine>,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/discount",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["billing.discount.apply", "billing.discount.override_ceiling"]))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
    ),
    request_body(
        content = DiscountRequest, description = "Exactly one of `amount`, in minor units and greater than zero, and `rate`, \
                       an exact ratio above 0% and at most 100% of what is left to reduce (ADR-0314); \
                       `reason_code_id`; and `approver_code` and `approver_pin` where the discount needs \
                       a manager. Both are secrets and are never logged",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = DiscountResponse, description = "What the bill now owes, in the shape `GET /api/orders/{id}/check` \
                                      answers with, from the edge's own arithmetic"),
        (status = 400, description = "The id is not a ULID; neither or both of an amount and a rate; the amount is not \
                                      greater than zero; or the rate is not above 0% and at most 100%"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; the \
                                      discount needs a manager's approval that was missing or refused, or \
                                      the approver is locked out; or this box was superseded by a \
                                      replacement"),
        (status = 409, description = "Refused: the person lacks the permission, the record is not in a \
                                      state the command applies to, the store does not take a discount entered \
                                      that way (`DISCOUNT_ENTRY_OFF`), or the rate comes to nothing on this bill \
                                      (`DISCOUNT_ROUNDS_TO_NOTHING`). `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/discount` — take money off a bill before it settles (roadmap B2.2).
pub(crate) async fn discount_bill<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<DiscountRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    let asked = match request.asked() {
        Ok(asked) => asked,
        Err(malformed) => return bad_request(malformed),
    };
    let approval = request.approval();
    match edge
        .discount_bill_as(
            actor,
            bill_id,
            asked,
            request.reason_code_id,
            approval.as_ref(),
        )
        .await
    {
        Ok(totals) => {
            let session = edge.session();
            Json(DiscountResponse {
                subtotal: totals.subtotal,
                discount_total: totals.discount_total,
                comp_total: totals.comp_total,
                manual_discount_total: manual_discount_total(&totals),
                tax_total: totals.tax_total,
                total_due: totals.total_due,
                fee_lines: check_fee_lines(&totals, &session),
            })
            .into_response()
        }
        Err(error) => error_response(&error),
    }
}

/// The parts a split proposes, each the order lines one new bill will cover.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SplitRequest {
    parts: Vec<Vec<OrderLineId>>,
}

/// The bills a split produced, in the order the parts were given.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SplitResponse {
    bill_ids: Vec<String>,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/split",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.split"))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
    ),
    request_body(
        content = SplitRequest, description = "`parts`: two or more lists of the order line ids, each the lines one new bill covers",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = SplitResponse, description = "Split: the new `bill_ids`, in the order the parts were given"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the bill is not open, the parts are not a partition of its \
                                      lines (`SPLIT_NOT_A_PARTITION`), or the person lacks the permission. \
                                      `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/split` — partition a bill's lines into two or more bills
/// ([ADR-0128](../../../../docs/adr/0128-a-bill-splits-and-merges.md)).
///
/// No manager and no PIN, unlike the void beside it: a split partitions amounts that are already
/// captured and creates, forgives and moves nothing (decision 6). Everything that can refuse it is
/// the domain's — the bill must be open, and the parts must be a partition of what it covers.
pub(crate) async fn split_bill<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<SplitRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    match edge.split_bill(actor, bill_id, request.parts).await {
        Ok(bill_ids) => Json(SplitResponse {
            bill_ids: bill_ids.iter().map(ToString::to_string).collect(),
        })
        .into_response(),
        Err(error) => error_response(&error),
    }
}

/// The bills a merge folds into the target.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct MergeRequest {
    absorbed_bill_ids: Vec<BillId>,
}

/// The surviving bill and everything it now covers.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct MergeResponse {
    bill_id: String,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/merge",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.split"))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
    ),
    request_body(
        content = MergeRequest, description = "`absorbed_bill_ids`: at least one open bill, on the same table and order, to fold \
                       into this one",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = MergeResponse, description = "Merged: the `bill_id` of the bill that survives, the one the path \
                                      names"),
        (status = 400, description = "The id is not a ULID, or no bill is named to fold in"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/merge` — fold other bills into this one, which survives
/// ([ADR-0128](../../../../docs/adr/0128-a-bill-splits-and-merges.md) decision 5).
///
/// The path names the **target**: it is the bill the cashier is standing in front of, and it keeps
/// its identity. Every absorbed bill must be open and on the same table, which is a floor
/// restriction rather than a model one — settling moves a table, and a bill over two tables makes
/// "which table moved?" a question with two answers — and of the same order, which two counter
/// bills, sharing no table, need too: a settle charges a bill's lines from its own order, so
/// another order's would be charged nothing. Each is refused `409` before anything is written.
pub(crate) async fn merge_bills<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<MergeRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    if request.absorbed_bill_ids.is_empty() {
        // Merging nothing in is not a merge; it is the bill it already was. Malformed rather than
        // refused by the domain, in the same class as a path segment that is not a ULID.
        return bad_request("a merge names at least one bill to fold in");
    }
    match edge
        .merge_bills(actor, bill_id, request.absorbed_bill_ids)
        .await
    {
        Ok(bill_id) => Json(MergeResponse {
            bill_id: bill_id.to_string(),
        })
        .into_response(),
        Err(error) => error_response(&error),
    }
}
