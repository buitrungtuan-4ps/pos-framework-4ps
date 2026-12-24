// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Cash-shift routes: open with a float, enter the blind count, close (P5, §6/§11.1). Cash paid in
//! and out of a shift's drawer, and the drawer opened outside a sale
//! ([ADR-0165](../../../../docs/adr/0165-cash-paid-in-and-out-is-counted-in-the-drawer-and-a-no-sale-opening-needs-a-manager.md)),
//! are [`super::cash_movements`]'s.
//!
//! The count is **blind** — the count request carries only the physical amount, and the response to
//! counting reveals no expectation or variance. Only the close response does. `expected_amount` and
//! `variance` are therefore absent from the JSON until the shift closes. What was paid in and out is
//! in every response, because the cashier entered it: it tells them nothing the close keeps blind.
//!
//! A store that turns `shift.blind_close` off
//! ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! decision 2) is sent `expected_amount` in every response, so the Shift screen can show it beside
//! the count. `variance` is still the close's alone.
//!
//! A store that keeps a drawer per till ([ADR-0167](../../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md)) runs a shift
//! on each. The till a device is comes from its print-agent binding, read only then; a request may
//! name another till's drawer, which also needs `cash.shift.manage_other_till`, and `GET
//! /api/shifts` lists every drawer. A paid in, a paid out and a no-sale opening are made at a till,
//! in its own drawer, and that drawer is the one that opens.
//!
//! What prints at a close is the store's `shift.close_report`: each drawer's report where it is
//! closed, one slip for several closed at once by `POST /api/shifts:batch_close`, or nothing.
//!
//! A close over or short by more than the store's `shift.variance_reason_minor` gives a reason
//! (ADR-0167 decision 12): a single close its `reason_code_id`, a batch close one per drawer in
//! `variance_reasons`. One still owed is refused `409 VARIANCE_REASON_REQUIRED` with a JSON body,
//! the one refusal with one: the sentence, and in `shifts` each drawer still owed a reason as its
//! close would show it, so the till can show the variance beside the reasons and send the close
//! again. The count is final by then, so this reveals what the close reveals, to the person
//! closing, and a blind close stays blind.
//!
//! A store that assigns drawers (`shift.drawer_access`, ADR-0167 decision 9) gives each drawer's
//! session to one person, and every response names them by `assigned_employee_id`, never by name.
//! Anybody else's act on that drawer takes `cash.drawer.override_assignment`, held directly or
//! approved by the same approver fields, and is otherwise refused `DRAWER_ASSIGNED_TO_ANOTHER`.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use pos_core::business_date::StoreTimeZone;
use pos_core::cash_count::CountBreakdown;
use pos_core::decision::Actor;
use pos_ports::event_store::EventStore;
use pos_proto::WireEnum;
use pos_proto::events::DenominationCount;
use pos_proto::ids::{DeviceId, EmployeeId, EventId, ReasonCodeId, ShiftId};
use pos_proto::money::Money;
use pos_proto::shift::{DrawerAccess, DrawerModel};
use pos_proto::text::DisplayName;
use pos_proto::time::Timestamp;

use crate::app::{AppError, Approval, DrawersView, Edge, EdgeSession, ShiftView, TillScope};
use crate::http::counter::wall_clock;
use crate::http::{ERROR_REASON_HEADER, bad_request, error_response, parse_ulid};
use crate::printing::{PrintOutcome, Printers, TillPrinting, published_terminals};

/// The code and PIN of somebody approving an act the person acting holds only with approval: both
/// halves, or no approval at all.
pub(super) fn approval(code: Option<&String>, pin: Option<&String>) -> Option<Approval> {
    Some(Approval {
        code: code?.clone(),
        pin: pin?.clone(),
    })
}

/// Opening a shift with a starting float, on the device's own till's drawer or the one it names.
/// Another till's also takes an approver where the person holds that only with approval
/// (ADR-0167 decision 3).
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct OpenRequest {
    opening_float: Money,
    /// Another till's drawer to open, where the store keeps one per till. Absent is the device's
    /// own, and where the store keeps one drawer it is ignored.
    #[serde(default)]
    terminal_device_id: Option<DeviceId>,
    /// The person another till's drawer is for, where the store assigns drawers: somebody on its
    /// roster. A drawer started at its own till is the starter's, and this is ignored there.
    #[serde(default)]
    assigned_employee_id: Option<EmployeeId>,
    /// The same person by their staff code, which is what a till types. Read only where
    /// `assigned_employee_id` is absent; a code nobody on the roster has names nobody.
    #[serde(default)]
    assigned_staff_code: Option<String>,
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
    /// The float note by note (ADR-0186), adding up to `opening_float` with `uncounted_amount`.
    #[serde(default)]
    denomination_counts: Vec<DenominationCount>,
    /// What `denomination_counts` does not name.
    #[serde(default)]
    uncounted_amount: Option<Money>,
    /// The shift just closed on this drawer, where this opening takes it over at a handover
    /// (ADR-0187 decision 2): `opening_float` is then the incoming count of that shift's cash.
    #[serde(default)]
    handed_over_from_shift_id: Option<ShiftId>,
}

/// The blind count: the physical cash counted, in minor units. Nothing about what was expected.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct CountRequest {
    counted_minor: i64,
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
    /// The count note by note (ADR-0186), adding up to `counted_minor` with `uncounted_amount`.
    #[serde(default)]
    denomination_counts: Vec<DenominationCount>,
    /// What `denomination_counts` does not name.
    #[serde(default)]
    uncounted_amount: Option<Money>,
}

/// A close's optional body: the approver for another till's drawer, and the reason for an over or
/// short the store asks one of (ADR-0167 decision 12).
#[derive(Debug, Default, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct CloseRequest {
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
    #[serde(default)]
    reason_code_id: Option<ReasonCodeId>,
}

/// Closing several counted drawers at once: their shifts, one approver for those that are other
/// tills' (ADR-0167 decision 10), and a reason for each drawer whose over or short the store asks
/// one of (decision 12).
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct BatchCloseRequest {
    shift_ids: Vec<ShiftId>,
    #[serde(default)]
    approver_code: Option<String>,
    #[serde(default)]
    approver_pin: Option<String>,
    #[serde(default)]
    variance_reasons: Vec<VarianceReason>,
}

/// The reason for one drawer's over or short, in a batch close.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct VarianceReason {
    shift_id: ShiftId,
    reason_code_id: ReasonCodeId,
}

/// What a close answers while a drawer it closes is still owed a reason for its over or short: the
/// English sentence, and each such drawer as its close would show it (ADR-0167 decision 12).
#[derive(Debug, Serialize)]
struct VarianceReasonsRequired {
    message: String,
    shifts: Vec<ShiftResponse>,
}

/// The `409 VARIANCE_REASON_REQUIRED` for `shifts`, the drawers still owed a reason, under the token
/// `reason` and the sentence `message`, with the JSON body only this refusal carries.
pub(crate) fn variance_reasons_required(
    reason: &'static str,
    message: String,
    shifts: &[ShiftView],
) -> Response {
    let body = VarianceReasonsRequired {
        message,
        shifts: shifts.iter().cloned().map(ShiftResponse::from).collect(),
    };
    let token = [(ERROR_REASON_HEADER, HeaderValue::from_static(reason))];
    (StatusCode::CONFLICT, token, Json(body)).into_response()
}

/// What a batch close answers: each drawer closed, and what came of the one slip for all of them
/// where the store combines its close report.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct BatchCloseResponse {
    shifts: Vec<ShiftResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    shift_report_print: Option<String>,
}

/// A shift as returned to a device after a command.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct ShiftResponse {
    shift_id: String,
    /// The till whose drawer it is, absent for the store's one drawer (ADR-0167).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    terminal_device_id: Option<String>,
    /// The person the drawer is assigned to for this session, where the store assigns drawers:
    /// an id, never a name. Absent where drawers are shared.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    assigned_employee_id: Option<String>,
    /// The shift's state (`SHIFT_STATE_OPEN`, `SHIFT_STATE_COUNTED`, `SHIFT_STATE_CLOSED`).
    state: String,
    /// Revealed at close (§11.1), and before it only where the store's count is not blind.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    expected_amount: Option<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    counted_amount: Option<Money>,
    /// Revealed only at close. Negative means short.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    variance: Option<Money>,
    /// The float the shift opened with, which the drawer list shows beside the till's default.
    opening_float: Money,
    /// The shift it took the drawer over from at a handover (ADR-0187), whose slip
    /// `POST /api/shifts/{id}/handover-slip/print` prints again. Absent for a float brought in.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    handed_over_from_shift_id: Option<String>,
    /// Cash paid into the drawer outside a sale so far (ADR-0165).
    paid_in_amount: Money,
    /// Cash paid out of it outside a sale so far.
    paid_out_amount: Money,
    /// Cash taken from the drawer to the safe so far (ADR-0186), apart from the paid out. Absent
    /// while there is none.
    #[serde(skip_serializing_if = "no_money")]
    dropped_amount: Money,
    print_shift_report: bool,
    /// What came of printing the shift report, on the close that asked for one — the same wire
    /// tokens a settle reports its receipt with. Absent on every other command.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    shift_report_print: Option<String>,
    /// What came of opening the drawer, on a paid in or a paid out: `OPENED`, `NO_DRAWER` or
    /// `DRAWER_UNAVAILABLE`. Absent on every other command.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false, value_type = Option<super::cash_movements::DrawerOutcomeSchema>))]
    pub(super) drawer_open: Option<String>,
    /// `true` while the shift is still open past the business day it opened on, which a till and
    /// the console flag (ADR-0167 decision 11). Absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    day_ended: bool,
    /// At its close, the paid bills voided at this drawer's till during the shift and the cash
    /// they handed back out of it, which the expected amount leaves out (ADR-0184). Absent before
    /// the close, so the count stays blind, and on a shift that voided none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    voided_after_payment: Option<VoidedAfterPaymentResponse>,
    /// At its close, the count note by note where it was counted so (ADR-0186), for the close
    /// card. Absent before the close and for a count typed as one amount.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    counted_denominations: Vec<DenominationCount>,
    /// At its close, what that count's rows do not name. Absent where there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    uncounted_amount: Option<Money>,
    /// On an opening that took a drawer over (ADR-0187), the incoming float less the outgoing
    /// count: zero where they agree. Absent on every other command.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    handover_difference: Option<Money>,
    /// What came of printing that opening's handover slip, as `shift_report_print` says of a
    /// report. Absent on every other command.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    handover_slip_print: Option<String>,
}

/// Whether a figure is nothing, so a field that is stays off the wire as before it existed.
fn no_money(amount: &Money) -> bool {
    amount.is_zero()
}

/// A closed shift's voids after payment, for its close card (ADR-0184).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct VoidedAfterPaymentResponse {
    /// How many paid bills were voided at the drawer's till.
    bills: u32,
    /// The cash they handed back out of the drawer.
    cash_returned: Money,
}

impl From<ShiftView> for ShiftResponse {
    fn from(view: ShiftView) -> Self {
        Self {
            shift_id: view.shift_id.to_string(),
            terminal_device_id: view.till.map(|till| till.to_string()),
            assigned_employee_id: view.owner.map(|owner| owner.to_string()),
            state: view.state.as_wire().to_owned(),
            expected_amount: view.expected_amount,
            counted_amount: view.counted_amount,
            variance: view.variance,
            opening_float: view.opening_float,
            handed_over_from_shift_id: view.handed_over_from.map(|from| from.to_string()),
            paid_in_amount: view.paid_in,
            paid_out_amount: view.paid_out,
            dropped_amount: view.dropped,
            print_shift_report: view.print_shift_report,
            shift_report_print: None,
            handover_difference: None,
            handover_slip_print: None,
            drawer_open: None,
            day_ended: view.day_ended,
            counted_denominations: view
                .report
                .as_ref()
                .map(|report| report.count_breakdown.denomination_counts.clone())
                .unwrap_or_default(),
            uncounted_amount: view
                .report
                .as_ref()
                .and_then(|report| report.count_breakdown.uncounted_amount),
            voided_after_payment: view.report.filter(|report| report.voided_bills > 0).map(
                |report| VoidedAfterPaymentResponse {
                    bills: report.voided_bills,
                    cash_returned: report.voided_cash,
                },
            ),
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/shifts",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["cash.shift.open", "cash.shift.manage_other_till"]))),
    request_body(
        content = OpenRequest, description = "`opening_float`, with optional `terminal_device_id` for another till's drawer, \
                       `assigned_employee_id` or `assigned_staff_code` for whom it is for, and \
                       `approver_code` and `approver_pin`. Both are secrets and are never logged. \
                       Optionally `denomination_counts` and `uncounted_amount`, the float note by \
                       note, which must add up to `opening_float` (ADR-0186). At a handover, \
                       `handed_over_from_shift_id`, the shift just closed on that drawer (ADR-0187)",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = ShiftResponse, description = "Opened: its id, till, assignee where the store assigns drawers, \
                                      `state`, what was paid in and out, and the expectation only where the \
                                      count is not blind. At a handover, `handover_difference` and \
                                      `handover_slip_print`"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; another \
                                      till's drawer needs an approval that was missing or refused, or the \
                                      approver is locked out; or this box was superseded by a replacement"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to, such as `NOT_THE_SHIFT_HANDED_OVER` for a \
                                      handover naming a shift other than the one just closed on that \
                                      drawer. `pos-error-reason` names which"),
        (status = 422, description = "`COUNT_DOES_NOT_ADD_UP`: the notes counted and the uncounted amount do \
                                      not add up to the amount (ADR-0186); nothing was recorded"),
        (status = 503, description = "The store is unavailable, or the till this device is could not be \
                                      read; nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "shifts",
))]
/// `POST /api/shifts` — open a shift with a starting float, on the device's own till's drawer or
/// the one the request names.
pub(crate) async fn open_shift<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Json(request): Json<OpenRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let scope = match till_scope(
        &edge,
        printers.as_deref(),
        actor,
        request.terminal_device_id,
    )
    .await
    {
        Ok(scope) => scope,
        Err(error) => return error_response(&error),
    };
    let approval = approval(
        request.approver_code.as_ref(),
        request.approver_pin.as_ref(),
    );
    let assignee = request.assigned_employee_id.or_else(|| {
        let code = request.assigned_staff_code.as_deref()?;
        edge.employee_with_code(code.trim())
    });
    let breakdown = CountBreakdown {
        denomination_counts: request.denomination_counts,
        uncounted_amount: request.uncounted_amount,
    };
    let handed_over_from = request.handed_over_from_shift_id;
    let view = match edge
        .open_shift_counted(
            actor,
            scope,
            (request.opening_float, breakdown.clone()),
            approval.as_ref(),
            assignee,
            handed_over_from,
        )
        .await
    {
        Ok(view) => view,
        Err(error) => return error_response(&error),
    };
    let slip = handed_over_from
        .and_then(|outgoing| edge.handover_slip(outgoing, view.shift_id, breakdown));
    let mut response = ShiftResponse::from(view);
    if let Some(slip) = slip {
        // After the commit, as a close's report: a printer that is down never undoes the opening.
        let at = printed_at(&edge.session(), scope);
        let outcome = match printers.as_deref() {
            // The incoming shift's id as the idempotency key: a retried opening prints one slip.
            Some(printers) => {
                let job_id = EventId::new(slip.incoming_shift_id.as_ulid());
                printers
                    .print_handover_slip(&edge.session(), &at, edge.store_id(), job_id, &slip)
                    .await
            }
            None => PrintOutcome::NoPrinter,
        };
        response.handover_difference = Some(slip.difference);
        response.handover_slip_print = Some(outcome.as_wire().to_owned());
    }
    Json(response).into_response()
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/shifts",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the shift list the drawer screens read; moves under reports.takings.view (ADR-0294 decision 3)"))),
    responses(
        (status = 200, body = DrawersResponse, description = "Every drawer the store keeps, each with its till, default float and \
                                      open shift; the drawer model the edge runs and any the store has \
                                      published while shifts are open; and the till this device is"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 503, description = "The till this device is could not be read"),
    ),
    tag = "shifts",
))]
/// `GET /api/shifts` — every drawer the store keeps: its till, its default float, and its shift
/// while one is open, as blind as the shift's own read; and the model, with the one the store has
/// published while open shifts keep the edge on the other (ADR-0167 decisions 3 and 8). Another
/// till's expectation shows only to a person whose own role grants `cash.shift.manage_other_till`.
pub(crate) async fn list_drawers<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    match till_scope(&edge, printers.as_deref(), actor, None).await {
        Ok(scope) => Json(DrawersResponse::of(
            edge.drawers(actor, scope),
            &edge.session().timezone,
        ))
        .into_response(),
        Err(error) => error_response(&error),
    }
}

/// What `GET /api/shifts` answers.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct DrawersResponse {
    /// The model the edge runs: `DRAWER_MODEL_PER_STORE` or `DRAWER_MODEL_PER_TERMINAL`.
    drawer_model: &'static str,
    /// The model the store has published, while open shifts keep the edge on the other.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    waiting_drawer_model: Option<&'static str>,
    /// The till this device is, whose drawer is its own, where the store keeps a drawer per till.
    /// Absent for a device that is no till, and where the store keeps one drawer.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    terminal_device_id: Option<String>,
    drawers: Vec<DrawerResponse>,
    /// `DRAWER_ACCESS_ASSIGNED` where each drawer is one person's for its session (ADR-0167
    /// decision 9), so the till asks whom another till's drawer is for and tells a person's own
    /// drawer by `assigned_employee_id`. Absent where drawers are shared, as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    drawer_access: Option<&'static str>,
}

/// One drawer: absent `terminal_device_id` and `name` for the store's one drawer.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct DrawerResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    terminal_device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    name: Option<DisplayName>,
    default_float: Money,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    opened_time: Option<Timestamp>,
    /// The shop's wall clock when its shift opened, `HH:MM` in the store's timezone, for the till to
    /// show as it is: a till's own clock may keep another zone. Absent while the drawer is closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    opened_clock: Option<String>,
    /// Its shift, `null` while the drawer is closed.
    #[cfg_attr(feature = "openapi", schema(required = true))]
    shift: Option<ShiftResponse>,
}

impl DrawersResponse {
    /// What `GET /api/shifts` answers for `view`, each opening on the wall clock of `zone`.
    fn of(view: DrawersView, zone: &StoreTimeZone) -> Self {
        Self {
            drawer_model: view.model.as_wire(),
            waiting_drawer_model: view.waiting.map(DrawerModel::as_wire),
            terminal_device_id: view.own.map(|till| till.to_string()),
            drawer_access: (view.access == DrawerAccess::Assigned).then(|| view.access.as_wire()),
            drawers: view
                .drawers
                .into_iter()
                .map(|drawer| DrawerResponse {
                    terminal_device_id: drawer.till.map(|till| till.to_string()),
                    name: drawer.name,
                    default_float: drawer.default_float,
                    opened_time: drawer.opened_time,
                    opened_clock: drawer
                        .opened_time
                        .and_then(|opened| wall_clock(opened, zone)),
                    shift: drawer.shift.map(ShiftResponse::from),
                })
                .collect(),
        }
    }
}

/// The till the device is, by its print-agent binding to a `TERMINAL` entry the store's `devices`
/// node lists, and the till the request names (ADR-0167 decisions 2 and 6). The binding is read
/// only where the edge keeps a drawer per till; where it keeps one, every device's drawer is the
/// store's. One that cannot be read refuses the act, `503`, rather than guess, as a till's paper is
/// refused.
pub(crate) async fn till_scope<S>(
    edge: &Edge<S>,
    printers: Option<&Arc<Printers>>,
    actor: Actor,
    named: Option<DeviceId>,
) -> Result<TillScope, AppError>
where
    S: EventStore + Send + Sync + 'static,
{
    if edge.drawer_model() != DrawerModel::PerTerminal {
        return Ok(TillScope { own: None, named });
    }
    let bound = match printers {
        Some(printers) => printers
            .terminal_of(actor.device_id)
            .await
            .map_err(AppError::Port)?,
        None => None,
    };
    let own = bound.filter(|terminal| {
        published_terminals(&edge.session().devices).any(|entry| entry.device_id == *terminal)
    });
    Ok(TillScope { own, named })
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/shifts/current",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the open shift a till takes cash on; its totals move under reports.takings.view (ADR-0294 decision 3)"))),
    responses(
        (status = 200, body = Option<ShiftResponse>, description = "The shift trading now on this device's drawer, or `null` when none is \
                                      open. Blind: no expectation or variance, unless the store turned the \
                                      blind count off"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 503, description = "The till this device is could not be read"),
    ),
    tag = "shifts",
))]
/// `GET /api/shifts/current` — the shift trading now, or `null` when none is open.
///
/// Until this read existed a shift lived in the browser that opened it: a reload, a second till or a
/// tablet that restarted mid-shift offered to *open* one, the edge refused because one was open, and
/// nothing could count or close it. `null` rather than `404` because no open shift is the ordinary
/// state before the first open of the day, not a missing resource.
///
/// Blind like the count: the expectation and the variance are never in this answer, only in the
/// close's — except the expectation, where the store has turned the blind close off.
///
/// Where the store keeps a drawer per till, the drawer is the device's own till's, and a device that
/// is no till has none.
pub(crate) async fn current_shift<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    match till_scope(&edge, printers.as_deref(), actor, None).await {
        Ok(scope) => Json(edge.current_shift_at(scope).map(ShiftResponse::from)).into_response(),
        Err(error) => error_response(&error),
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/shifts/{id}/count",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["cash.shift.close", "cash.shift.manage_other_till", "cash.drawer.override_assignment"]))),
    params(
        ("id" = String, Path, description = "The shift's id, a ULID"),
    ),
    request_body(
        content = CountRequest, description = "`counted_minor`, the cash counted in minor units, with `approver_code` and \
                       `approver_pin` for another till's drawer. Both are secrets and are never logged. \
                       Optionally `denomination_counts` and `uncounted_amount`, the count note by note, \
                       which must add up to `counted_minor` (ADR-0186)",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = ShiftResponse, description = "Counted: its id, till, assignee where the store assigns drawers, \
                                      `state`, what was paid in and out, and the expectation only where the \
                                      count is not blind"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; another \
                                      till's drawer needs an approval that was missing or refused, or the \
                                      approver is locked out; or this box was superseded by a replacement"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 422, description = "`COUNT_DOES_NOT_ADD_UP`: the notes counted and the uncounted amount do \
                                      not add up to the amount (ADR-0186); nothing was recorded"),
        (status = 503, description = "The store is unavailable, or the till this device is could not be \
                                      read; nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "shifts",
))]
/// `POST /api/shifts/{id}/count` — enter the blind count.
pub(crate) async fn count_shift<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(id): Path<String>,
    Json(request): Json<CountRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(shift_id) = parse_ulid(&id).map(ShiftId::new) else {
        return bad_request("a shift id is a ULID");
    };
    let scope = match till_scope(&edge, printers.as_deref(), actor, None).await {
        Ok(scope) => scope,
        Err(error) => return error_response(&error),
    };
    let approval = approval(
        request.approver_code.as_ref(),
        request.approver_pin.as_ref(),
    );
    let breakdown = CountBreakdown {
        denomination_counts: request.denomination_counts,
        uncounted_amount: request.uncounted_amount,
    };
    respond(
        edge.count_shift_counted(
            actor,
            scope,
            shift_id,
            (request.counted_minor, breakdown),
            approval.as_ref(),
        )
        .await,
    )
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/shifts/{id}/close",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["cash.shift.close", "cash.shift.manage_other_till", "cash.drawer.override_assignment"]))),
    params(
        ("id" = String, Path, description = "The shift's id, a ULID"),
    ),
    request_body(
        content = CloseRequest, description = "Optional: `approver_code` and `approver_pin` for another till's drawer, and \
                       `reason_code_id` for an over or short the store asks a reason for. The body may be \
                       empty",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = ShiftResponse, description = "Closed: the shift with its expectation, count and variance, and \
                                      `shift_report_print` where a report was printed"),
        (status = 400, description = "The id is not a ULID, or the body is not an approver and a reason"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; another \
                                      till's drawer needs an approval that was missing or refused, or the \
                                      approver is locked out; or this box was superseded by a replacement"),
        (status = 409, description = "Refused, with the reason in `pos-error-reason`. For \
                                      `VARIANCE_REASON_REQUIRED` the body is JSON: the `message`, and the \
                                      `shifts` still owed a reason"),
        (status = 503, description = "The store is unavailable, or the till this device is could not be \
                                      read; nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "shifts",
))]
/// `POST /api/shifts/{id}/close` — close a counted shift, revealing the variance, and print the
/// shift report when the domain asks for one.
///
/// The report prints after the commit, never before, for the reason a receipt does: a printer that
/// is down must not reopen a shift, and a close that failed must never have printed.
pub(crate) async fn close_shift<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(shift_id) = parse_ulid(&id).map(ShiftId::new) else {
        return bad_request("a shift id is a ULID");
    };
    // No body, as every close sent before another till's drawer could be closed, is no approver.
    let request: CloseRequest = if body.is_empty() {
        CloseRequest::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(request) => request,
            Err(_) => {
                return bad_request("a close's body is an approver's code and PIN, and a reason");
            }
        }
    };
    let scope = match till_scope(&edge, printers.as_deref(), actor, None).await {
        Ok(scope) => scope,
        Err(error) => return error_response(&error),
    };
    let approval = approval(
        request.approver_code.as_ref(),
        request.approver_pin.as_ref(),
    );
    let view = match edge
        .close_shift_at(
            actor,
            scope,
            shift_id,
            approval.as_ref(),
            request.reason_code_id,
        )
        .await
    {
        Ok(view) => view,
        Err(error) => return error_response(&error),
    };
    let at = printed_at(&edge.session(), scope);
    let printed = print_report(printers.as_deref(), &edge, &at, &view).await;
    let mut response = ShiftResponse::from(view);
    response.shift_report_print = printed;
    Json(response).into_response()
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/shifts:batch_close",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["cash.shift.close", "cash.shift.manage_other_till", "cash.drawer.override_assignment"]))),
    request_body(
        content = BatchCloseRequest, description = "`shift_ids` to close, every one or none, with optional `variance_reasons` (each a \
                       `shift_id` and `reason_code_id`) and one `approver_code` and `approver_pin` for the \
                       other tills' drawers. Both are secrets and are never logged",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = BatchCloseResponse, description = "Closed: each shift as its own close answers, and `shift_report_print` \
                                      where the store prints one slip for them all"),
        (status = 400, description = "No shift is named"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; other \
                                      tills' drawers need an approval that was missing or refused, or the \
                                      approver is locked out; or this box was superseded by a replacement"),
        (status = 409, description = "Refused, with the reason in `pos-error-reason`. For \
                                      `VARIANCE_REASON_REQUIRED` the body is JSON: the `message`, and the \
                                      `shifts` still owed a reason"),
        (status = 503, description = "The store is unavailable, or the till this device is could not be \
                                      read; nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "shifts",
))]
/// `POST /api/shifts:batch_close` — close several counted drawers in one act, every one or none,
/// and print what the store's `shift.close_report` asks for: one slip for them all, each drawer's
/// report, or nothing (ADR-0167 decision 10). One approver covers every other till's drawer named.
pub(crate) async fn batch_close_shifts<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Json(request): Json<BatchCloseRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    if request.shift_ids.is_empty() {
        return bad_request("a batch close names the shifts it closes");
    }
    let scope = match till_scope(&edge, printers.as_deref(), actor, None).await {
        Ok(scope) => scope,
        Err(error) => return error_response(&error),
    };
    let approval = approval(
        request.approver_code.as_ref(),
        request.approver_pin.as_ref(),
    );
    let reasons: Vec<(ShiftId, ReasonCodeId)> = request
        .variance_reasons
        .iter()
        .map(|given| (given.shift_id, given.reason_code_id))
        .collect();
    let closed = match edge
        .close_shifts_at(
            actor,
            scope,
            &request.shift_ids,
            approval.as_ref(),
            &reasons,
        )
        .await
    {
        Ok(closed) => closed,
        Err(error) => return error_response(&error),
    };
    let session = edge.session();
    let at = printed_at(&session, scope);
    let mut shifts = Vec::with_capacity(closed.shifts.len());
    for view in closed.shifts {
        let printed = print_report(printers.as_deref(), &edge, &at, &view).await;
        let mut response = ShiftResponse::from(view);
        response.shift_report_print = printed;
        shifts.push(response);
    }
    let mut shift_report_print = None;
    if let Some(combined) = closed.combined {
        // The first drawer's shift as the idempotency key: no close of its own prints under it.
        let job_id = combined.drawers.first().map_or_else(
            || edge.print_job_id(),
            |(_, report)| EventId::new(report.shift_id.as_ulid()),
        );
        let outcome = match printers.as_deref() {
            Some(printers) => {
                printers
                    .print_combined_report(&session, &at, edge.store_id(), job_id, &combined)
                    .await
            }
            None => PrintOutcome::NoPrinter,
        };
        shift_report_print = Some(outcome.as_wire().to_owned());
    }
    Json(BatchCloseResponse {
        shifts,
        shift_report_print,
    })
    .into_response()
}

/// Where a cash-up prints: the receipt printer of the till the device is, where the store keeps a
/// drawer per till, and the store's otherwise, as every report printed before (ADR-0167 decision
/// 10).
pub(super) fn printed_at(session: &EdgeSession, scope: TillScope) -> TillPrinting {
    scope
        .own
        .and_then(|own| published_terminals(&session.devices).find(|entry| entry.device_id == own))
        .map_or(TillPrinting::STORE, TillPrinting::of)
}

/// Prints a closed drawer's report at `at` where its close asks for one, and says what came of it.
async fn print_report<S>(
    printers: Option<&Arc<Printers>>,
    edge: &Edge<S>,
    at: &TillPrinting,
    view: &ShiftView,
) -> Option<String>
where
    S: EventStore + Send + Sync + 'static,
{
    let report = view.report.as_ref().filter(|_| view.print_shift_report)?;
    let outcome = match printers {
        // The shift's own id as the idempotency key: a close retried after an ambiguous failure
        // prints one report, not two.
        Some(printers) => {
            printers
                .print_shift_report(
                    &edge.session(),
                    at,
                    edge.store_id(),
                    EventId::new(report.shift_id.as_ulid()),
                    report,
                )
                .await
        }
        None => PrintOutcome::NoPrinter,
    };
    Some(outcome.as_wire().to_owned())
}

/// Maps a shift command outcome to a response.
fn respond(outcome: Result<ShiftView, AppError>) -> Response {
    match outcome {
        Ok(view) => Json(ShiftResponse::from(view)).into_response(),
        Err(error) => error_response(&error),
    }
}
