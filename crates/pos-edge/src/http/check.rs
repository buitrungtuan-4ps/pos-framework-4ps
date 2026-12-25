// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The running-check read route (roadmap-v3 slice E5).
//!
//! `GET /api/tables/{id}/check` answers "what does this table owe right now" with the **edge's** own
//! figure. Until this route the operator UI computed the running total itself, from a tax rate
//! hardcoded at 10% — so a store on any other rate, or with more than one tax class, showed the guest
//! one number and settled against another.
//!
//! It is a pure read of [`Edge::check_totals`](crate::app::Edge::check_totals), which runs the same
//! `billing::assemble` the settle path runs, over the same projection and the same session. One
//! calculation, in one place, with the domain as its home ([ADR-0028](../../../../docs/adr/0028-settlement-and-payment-invariant.md)):
//! the till displays, it does not decide.

use crate::app::PrintedObjects;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use pos_core::billing::BillTotals;
use pos_core::decision::Actor;
use pos_core::permission::Permission;
use pos_ports::event_store::EventStore;
use pos_ports::subject_store::SubjectStore;
use pos_proto::WireEnum;
use pos_proto::events::BillFeeLine;
use pos_proto::ids::{BillId, OrderId, TableId};
use pos_proto::money::Money;
use pos_proto::time::Timestamp;

use crate::app::{
    AppError, CheckPrinted, Edge, EdgeSession, PreBill, TakenPayment, fee_records_in,
};
use crate::http::{bad_request, error_response, parse_ulid};
use crate::printing::{PrintOutcome, Printers, TillPrinting, short_reference};

/// What a table owes, as the till shows it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct CheckResponse {
    /// The sum of the order's live line totals, before tax.
    subtotal: Money,
    /// What has been taken off, once a bill is open to take it off. Two figures rather than one,
    /// because the receipt prints them on two lines and for two different reasons — a discount is
    /// a price decision, a comp is food given away. Zero until something is applied, which is every
    /// bill until somebody reduces one.
    discount_total: Money,
    comp_total: Money,
    /// What the person-given discounts on the bill come to: D in
    /// [ADR-0325](../../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md),
    /// the figure a person's discount ceiling bounds, whoever gave them. Comps, fee waives and
    /// campaign discounts are not in it. The till's headroom on this bill is the session's
    /// `discount_ceiling` less this, and never below zero. A fact about the bill, not about a
    /// person; on a table or order read that covers several bills, their sum.
    manual_discount_total: Money,
    /// The tax on those lines, each class rounded once by the domain.
    tax_total: Money,
    /// What the guest owes — the figure the bill will settle against.
    total_due: Money,
    /// Each fee charged ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md) decision 4),
    /// in rule order: the rule, its code and its name, what it charged and the tax on it, as the
    /// settle records them, except that the name is the store's display language where the
    /// current rule translates it. Part by part for a table whose bill is split, as each part
    /// computes its own. Empty where no fee applies, which is every bill at a store with no
    /// `fees` node. The till shows each line, and its total is still `total_due`. A fee waived on
    /// the bill charges nothing and is not listed (decision 5).
    fee_lines: Vec<CheckFeeLine>,
    /// The last check printed for this order, or for this part of its split bill
    /// ([ADR-0218](../../../../docs/adr/0218-a-printed-check-is-an-event-every-till-sees.md)), on
    /// every till: when, what it showed, which copy, and whether the order has changed since
    /// (`stale`). Absent until one is printed, and once the order is paid.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    check_printed: Option<CheckPrintedResponse>,
    /// What has been paid towards it so far, one payment at a time
    /// ([ADR-0220](../../../../docs/adr/0220-a-bill-takes-its-payments-one-at-a-time.md) decision
    /// 3), on every till. Absent until a payment is taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    paid_total: Option<Money>,
    /// What it still owes: `total_due` less `paid_total`. Absent until a payment is taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    remaining: Option<Money>,
    /// Each payment taken towards it while it is open, in the order taken: how, how much and
    /// when, naming nobody (ADR-0220 decision 3). Empty until a payment is taken.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    payments: Vec<CheckPayment>,
}

/// One payment taken towards an open bill, as the till lists it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct CheckPayment {
    /// The tender, a `PAYMENT_METHOD_*` value.
    method: String,
    /// What it applied to the bill, change and tip apart.
    amount: Money,
    /// When it was taken, in milliseconds since the epoch.
    taken_time: Timestamp,
    /// How many equal shares an even split asked for, when it was one of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    split_ways: Option<u8>,
}

/// A printed check's marker, as the till shows it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct CheckPrintedResponse {
    /// When it printed, in milliseconds since the epoch.
    printed_time: Timestamp,
    /// What it showed as owed.
    total_due: Money,
    /// Which check of the order or part it was, from 1.
    copy: u32,
    /// Whether the order has changed since it printed, so the paper no longer shows what is owed.
    stale: bool,
}

/// One fee as the till shows it: the line the settle records, and whether staff may waive it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct CheckFeeLine {
    #[serde(flatten)]
    line: BillFeeLine,
    /// Whether the fee's rule, as the bill froze it, lets staff waive it on one bill
    /// ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md) decision 5). The till offers
    /// **Waive** only on an open bill's waivable fee, and the edge refuses any other.
    waivable: bool,
}

/// Each fee on `totals` as the till shows it, named in the store's display language.
pub(crate) fn check_fee_lines(totals: &BillTotals, session: &EdgeSession) -> Vec<CheckFeeLine> {
    totals
        .fee_lines
        .iter()
        .zip(fee_records_in(
            totals,
            session,
            session.display_language.as_deref(),
        ))
        .map(|(fee, line)| CheckFeeLine {
            line,
            waivable: fee.waivable,
        })
        .collect()
}

/// What the person-given discounts on the bill come to (ADR-0325 decision 5): the bill-level
/// discount the edge assembled. Every bill-level discount the edge writes is a person's — a campaign
/// reduction is priced into its lines before the bill — so it is the whole discount total.
pub(crate) const fn manual_discount_total(totals: &BillTotals) -> Money {
    totals.discount_total
}

impl CheckResponse {
    /// The till's reading of `totals`, its fees named in the store's display language.
    pub(crate) fn of(totals: &BillTotals, session: &EdgeSession) -> Self {
        Self {
            subtotal: totals.subtotal,
            discount_total: totals.discount_total,
            comp_total: totals.comp_total,
            manual_discount_total: manual_discount_total(totals),
            tax_total: totals.tax_total,
            total_due: totals.total_due,
            fee_lines: check_fee_lines(totals, session),
            check_printed: None,
            paid_total: None,
            remaining: None,
            payments: Vec::new(),
        }
    }

    /// The same, with what has been paid towards `order_id`'s open bills, or `bill_id` alone where
    /// one is named, what remains, and each payment (ADR-0220 decision 3).
    fn with_paid<S: EventStore>(
        mut self,
        edge: &Edge<S>,
        order_id: Option<OrderId>,
        bill_id: Option<BillId>,
    ) -> Self {
        let Some(order_id) = order_id else {
            return self;
        };
        let paid = edge.paid_towards(order_id, bill_id);
        self.remaining = paid.and_then(|paid| self.total_due.checked_sub(paid).ok());
        self.paid_total = paid;
        self.payments = edge
            .payments_towards(order_id, bill_id)
            .into_iter()
            .map(|payment: TakenPayment| CheckPayment {
                method: payment.method.as_wire().to_owned(),
                amount: payment.amount,
                taken_time: payment.taken_time,
                split_ways: payment.split_ways,
            })
            .collect();
        self
    }

    /// The same, with the marker of the last check printed for it.
    fn with_check(mut self, check: Option<CheckPrinted>) -> Self {
        self.check_printed = check.map(|check| CheckPrintedResponse {
            printed_time: check.printed_time,
            total_due: check.total_due,
            copy: check.copy,
            stale: check.stale,
        });
        self
    }
}

/// What one bill owes, where it has got to, and which lines it covers.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct BillCheckResponse {
    /// `BILL_STATE_OPEN` while it still owes. A settled, voided, split or merged bill owes nothing
    /// more, and the figures are then what its lines came to rather than a sum to collect.
    state: String,
    /// The order lines it covers ([ADR-0128](../../../../docs/adr/0128-a-bill-splits-and-merges.md)
    /// decision 1), so a till can show a guest what their part of a split table is for.
    order_line_ids: Vec<String>,
    /// The same figures and fee lines the table and order reads answer with, so a till draws all
    /// three the same way.
    #[serde(flatten)]
    totals: CheckResponse,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/tables/{id}/check",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the check a server shows the guest before paying"))),
    params(
        ("id" = String, Path, description = "The table's id, a ULID"),
    ),
    responses(
        (status = 200, body = CheckResponse, description = "What the table owes, in the shape `GET /api/orders/{id}/check` answers \
                                      with, read through its open bills where it has any. Zero for a free \
                                      table"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 409, description = "The figures cannot be assembled, for instance a line whose tax class \
                                      the store has published no rate for. `pos-error-reason` names why"),
    ),
    tag = "floor",
))]
/// `GET /api/tables/{id}/check` — the running check, assembled by the edge.
pub(crate) async fn table_check<S>(
    State(edge): State<Arc<Edge<S>>>,
    Path(table_id): Path<String>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(table_id) = parse_ulid(&table_id).map(TableId::new) else {
        return bad_request("a table id is a ULID");
    };
    let order_id = edge.order_for_table(table_id);
    let check = order_id.and_then(|order_id| edge.check_printed(order_id, None));
    match edge.check_totals(table_id) {
        Ok(totals) => (
            StatusCode::OK,
            Json(
                CheckResponse::of(&totals, &edge.session())
                    .with_check(check)
                    .with_paid(&edge, order_id, None),
            ),
        )
            .into_response(),
        // The one real failure is a line whose tax class the store has published no rate for. That is
        // a configuration error, and the till showing it beats the till inventing a number.
        Err(error) => error_response(&error),
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/orders/{id}/check",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the check a server shows the guest before paying"))),
    params(
        ("id" = String, Path, description = "The order's id, a ULID"),
    ),
    responses(
        (status = 200, body = CheckResponse, description = "What the order owes: subtotal, discount and comp totals, tax, \
                                      `total_due`, and each fee charged. Zero for an order with nothing on \
                                      it"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 409, description = "The figures cannot be assembled, for instance a line whose tax class \
                                      the store has published no rate for. `pos-error-reason` names why"),
    ),
    tag = "orders",
))]
/// `GET /api/orders/{id}/check` — the running check for one order, table or no table.
///
/// The counter's read. A takeaway order sits on no table
/// ([ADR-0093](../../../../docs/adr/0093-bill-keyed-on-order.md)), so the table-keyed route above
/// cannot answer for it, and the cashier needs the figure before taking money as much on a counter
/// order as on a floor one. Same [`Edge::order_totals`](crate::app::Edge::order_totals) the settle
/// path assembles from.
pub(crate) async fn order_check<S>(
    State(edge): State<Arc<Edge<S>>>,
    Path(order_id): Path<String>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_id) = parse_ulid(&order_id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    match edge.order_totals(order_id) {
        Ok(totals) => (
            StatusCode::OK,
            Json(
                CheckResponse::of(&totals, &edge.session())
                    .with_check(edge.check_printed(order_id, None))
                    .with_paid(&edge, Some(order_id), None),
            ),
        )
            .into_response(),
        Err(error) => error_response(&error),
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/bills/{id}/check",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the check a server shows the guest before paying"))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
    ),
    responses(
        (status = 200, body = BillCheckResponse, description = "What one bill owes, in the shape `GET /api/orders/{id}/check` answers \
                                      with, plus its `state` and the `order_line_ids` it covers"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 409, description = "The edge knows no such bill (`UNKNOWN_BILL`), or its figures cannot be \
                                      assembled. `pos-error-reason` names why"),
    ),
    tag = "bills",
))]
/// `GET /api/bills/{id}/check` — what one bill owes, where it has got to, and the lines it covers.
///
/// The read a split needs ([ADR-0128](../../../../docs/adr/0128-a-bill-splits-and-merges.md)). Once a
/// table's bill is split, the table read answers for every part still open, and the guest at the
/// till is asking about **theirs** — so the till reads the part it is about to settle, by its id.
/// Same [`Edge::bill_totals`](crate::app::Edge::bill_totals) the settle path assembles from.
pub(crate) async fn bill_check<S>(
    State(edge): State<Arc<Edge<S>>>,
    Path(bill_id): Path<String>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&bill_id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    match edge.bill_check(bill_id) {
        Ok(check) => (
            StatusCode::OK,
            Json(BillCheckResponse {
                state: check.state.as_wire().to_owned(),
                order_line_ids: check
                    .order_line_ids
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
                totals: CheckResponse::of(&check.totals, &edge.session())
                    .with_check(
                        edge.order_for_bill(bill_id)
                            .and_then(|order_id| edge.check_for_bill(order_id, bill_id)),
                    )
                    .with_paid(&edge, edge.order_for_bill(bill_id), Some(bill_id)),
            }),
        )
            .into_response(),
        Err(error) => error_response(&error),
    }
}

/// What printing pre-bills came to: one outcome per document, in the order they were sent.
///
/// A list because a split table prints one pre-bill per open part, and a printer can take the first
/// and jam on the second; the till says which.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct PrintResponse {
    prints: Vec<String>,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/tables/{id}/check/print",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.open"))),
    params(
        ("id" = String, Path, description = "The table's id, a ULID"),
    ),
    responses(
        (status = 200, body = PrintResponse, description = "`prints`: what came of printing each pre-bill, one per open part of a \
                                      split table, in the order they were sent"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 409, description = "Refused: the person lacks the permission to open a bill, or there is \
                                      nothing to print (`NOTHING_TO_PRINT`). `pos-error-reason` names which"),
    ),
    tag = "floor",
))]
/// `POST /api/tables/{id}/check/print` — print the table's pre-bill (roadmap-v3 B2.1): one per open
/// part once its bill is split.
///
/// Printing a pre-bill is presenting the bill, so it needs `billing.bill.open`, as opening one does
/// (ADR-0158), on all three print routes.
pub(crate) async fn print_table_check<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(table_id): Path<String>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
{
    let Some(table_id) = parse_ulid(&table_id).map(TableId::new) else {
        return bad_request("a table id is a ULID");
    };
    if let Err(refused) = edge.authorise(actor, Permission::OpenBill) {
        return error_response(&refused);
    }
    let Some(order_id) = edge.order_for_table(table_id) else {
        return error_response(&AppError::NothingToPrint);
    };
    let pre_bills = edge.pre_bills_for_order(order_id);
    print_all(printers.as_deref(), &edge, actor, order_id, pre_bills).await
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/orders/{id}/check/print",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.open"))),
    params(
        ("id" = String, Path, description = "The order's id, a ULID"),
    ),
    responses(
        (status = 200, body = PrintResponse, description = "`prints`: what came of printing each pre-bill, in the order they were \
                                      sent"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 409, description = "Refused: the person lacks the permission to open a bill, or there is \
                                      nothing to print (`NOTHING_TO_PRINT`). `pos-error-reason` names which"),
    ),
    tag = "orders",
))]
/// `POST /api/orders/{id}/check/print` — the same for an order, table or no table: a counter order
/// the guest wants to see priced before paying.
pub(crate) async fn print_order_check<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(order_id): Path<String>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
{
    let Some(order_id) = parse_ulid(&order_id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    if let Err(refused) = edge.authorise(actor, Permission::OpenBill) {
        return error_response(&refused);
    }
    let pre_bills = edge.pre_bills_for_order(order_id);
    print_all(printers.as_deref(), &edge, actor, order_id, pre_bills).await
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/check/print",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.open"))),
    params(
        ("id" = String, Path, description = "The bill's id, a ULID"),
    ),
    responses(
        (status = 200, body = PrintResponse, description = "`prints`: what came of printing the bill's pre-bill, one outcome"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 409, description = "Refused: the person lacks the permission to open a bill, the edge \
                                      knows no such bill, or there is nothing to print (`NOTHING_TO_PRINT`). \
                                      `pos-error-reason` names which"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/check/print` — one open bill's pre-bill, for the guest paying that part of
/// a split table.
pub(crate) async fn print_bill_check<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(bill_id): Path<String>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&bill_id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    if let Err(refused) = edge.authorise(actor, Permission::OpenBill) {
        return error_response(&refused);
    }
    let Some(order_id) = edge.order_for_bill(bill_id) else {
        return error_response(&AppError::UnknownBill);
    };
    let pre_bill = edge.pre_bill_for_bill(bill_id).map(|one| vec![one]);
    print_all(printers.as_deref(), &edge, actor, order_id, pre_bill).await
}

/// Prints each pre-bill under the order's short reference — the one its kitchen tickets carry — at
/// the printer of the till `device` is, and says what came of each.
///
/// Nothing to print is a `409 NOTHING_TO_PRINT` rather than an empty success, because a till that
/// pressed the button and got a blank list would tell the server the paper is on its way.
async fn print_all<S>(
    printers: Option<&Arc<Printers>>,
    edge: &Arc<Edge<S>>,
    actor: Actor,
    order_id: OrderId,
    pre_bills: Result<Vec<PreBill>, AppError>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
{
    let pre_bills = match pre_bills {
        Ok(pre_bills) if pre_bills.is_empty() => {
            return error_response(&AppError::NothingToPrint);
        }
        Ok(pre_bills) => pre_bills,
        Err(error) => return error_response(&error),
    };
    // Recorded before any paper moves (ADR-0218 decision 1): every till then sees the check, and a
    // printer that fails afterwards leaves the record standing.
    if let Err(error) = edge.record_checks(actor, order_id, &pre_bills).await {
        return error_response(&error);
    }
    let device = actor.device_id;
    let reference = short_reference(&order_id.to_string());
    let session = edge.session();
    // The till's own receipt printer and languages, where its terminal names them (ADR-0160
    // decision 4), the same for each part of a split table.
    let till = match printers {
        Some(printers) => printers.till_for(&session, device).await,
        None => TillPrinting::STORE,
    };
    // The receipt template of the order's channel (ADR-0207). A pre-bill left on a table is never
    // the person's own copy, so a personal field prints its label alone.
    let template = match printers {
        Some(printers) => {
            printers
                .template_for(edge, &session, &till, PrintedObjects::Order(order_id), None)
                .await
        }
        None => None,
    };
    let mut prints = Vec::with_capacity(pre_bills.len());
    for pre_bill in &pre_bills {
        let outcome = match printers {
            // A fresh id each time: a table that asks twice gets two pieces of paper.
            Some(printers) => {
                printers
                    .print_pre_bill(
                        &session,
                        &till,
                        edge.store_id(),
                        edge.print_job_id(),
                        &reference,
                        pre_bill,
                        template.as_ref(),
                    )
                    .await
            }
            None => PrintOutcome::NoPrinter,
        };
        prints.push(outcome.as_wire().to_owned());
    }
    Json(PrintResponse { prints }).into_response()
}
