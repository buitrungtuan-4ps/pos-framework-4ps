// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Order-line routes: add a line to a table, fire a line to the kitchen (P5).
//!
//! A fire prints the station's ticket after the commit, over the
//! [`Printers`](crate::printing::Printers) dispatcher the composition layers in
//! ([ADR-0100](../../../../docs/adr/0100-receipt-and-ticket-printing.md)). The kitchen display sees the
//! order either way — the paper is the part that can be missing, and the response says so rather than
//! letting the till imply a ticket came out.
//!
//! The edge prices a table's line itself, from the menu, tax table and channel it holds
//! ([ADR-0290](../../../../docs/adr/0290-the-edge-prices-a-tables-line-as-it-prices-every-other.md)):
//! the amounts, name and tax rate a device sends are accepted on the wire and not trusted, except an
//! open-price item's typed price within its bounds. A line's guest note reaches the
//! event log as a boolean (`note_present`) and never as its text — the text is personal data, held in
//! the edge's memory for the kitchen and printed on the ticket
//! ([ADR-0157](../../../../docs/adr/0157-a-guest-note-lives-in-the-stores-memory-for-the-service.md)).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use pos_core::decision::Actor;
use pos_core::menu::RequestedChoice;
use pos_ports::event_store::EventStore;
use pos_proto::WireEnum;
use pos_proto::ids::{
    CourseId, DeviceId, MenuItemId, OrderId, OrderLineId, ReasonCodeId, StationId, TableId,
    TaxClassId,
};
use pos_proto::money::{Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;

use pos_proto::ids::EventId;

use crate::app::{Approval, Edge, LineDraft, LineView};
use crate::http::{bad_request, error_response, parse_ulid};
use crate::line_notes::NoteText;
use crate::printing::{PrintOutcome, Printers};

pub(crate) mod order_checks;

/// A line as a device asks for it to be added. The amounts, name and tax rate are the device's copy
/// of the menu; the edge prices the line itself and reads them only for an open-price item's typed
/// price (ADR-0290).
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct LineRequest {
    menu_item_id: MenuItemId,
    display_name: DisplayName,
    quantity: Quantity,
    unit_price: Money,
    line_total: Money,
    tax_class_id: TaxClassId,
    tax_rate: Ratio,
    #[serde(default)]
    seat: Option<u16>,
    #[serde(default)]
    course_id: Option<CourseId>,
    /// The modifiers chosen for this line. Optional, so a device that sends none — or an older one
    /// that does not know the field — adds a bare line exactly as before. What it changes is the
    /// kitchen: a fired line consumes the base recipe **plus** one recipe per modifier (§8), so a
    /// line that omits them is a line whose extras are never taken off the shelf.
    #[serde(default)]
    modifier_menu_item_ids: Vec<MenuItemId>,
    /// Deprecated by `note`: a device that sends only the flag still records that a note exists.
    #[serde(default)]
    note_present: bool,
    /// The guest's note for the kitchen: at most 200 characters, one line (ADR-0157).
    #[serde(default)]
    note: Option<String>,
    /// The options chosen as a tree, each under the item or the option it is chosen for
    /// ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 10). Optional: a device that sends none, or does not know the field, adds a line
    /// from `modifier_menu_item_ids` exactly as before. With choices, `modifier_menu_item_ids` may
    /// be left empty, or must list the same items.
    #[serde(default)]
    modifier_choices: Vec<ChoiceRequest>,
}

/// One option a device chose on a line (ADR-0291 decision 10). The edge prices and names it from
/// its own menu.
#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct ChoiceRequest {
    /// The option's item.
    menu_item_id: MenuItemId,
    /// How many, per one of what it is chosen for; 1 when absent.
    #[serde(default = "one")]
    quantity: u16,
    /// The index, in the same list, of the earlier choice it is chosen for; absent for the line's
    /// own item.
    #[serde(default)]
    parent_index: Option<u16>,
}

const fn one() -> u16 {
    1
}

impl From<ChoiceRequest> for RequestedChoice {
    fn from(request: ChoiceRequest) -> Self {
        Self {
            menu_item_id: request.menu_item_id,
            quantity: request.quantity,
            parent_index: request.parent_index,
        }
    }
}

/// A request's choices, as the edge takes them.
pub(crate) fn requested_choices(choices: &[ChoiceRequest]) -> Vec<RequestedChoice> {
    choices.iter().copied().map(RequestedChoice::from).collect()
}

impl From<LineRequest> for LineDraft {
    fn from(request: LineRequest) -> Self {
        Self {
            menu_item_id: request.menu_item_id,
            display_name: request.display_name,
            quantity: request.quantity,
            unit_price: request.unit_price,
            line_total: request.line_total,
            tax_class_id: request.tax_class_id,
            tax_rate: request.tax_rate,
            seat: request.seat,
            course_id: request.course_id,
            modifier_menu_item_ids: request.modifier_menu_item_ids,
            note_present: request.note_present,
        }
    }
}

/// Which station a fire goes to. Optional: the edge derives the station from the published routing
/// (ADR-0072), and this is only the fallback for a store with no station plan yet — an absent field
/// lets the plan decide entirely.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct FireRequest {
    #[serde(default)]
    station_id: Option<StationId>,
}

/// A line as returned to a device after a command.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct LineResponse {
    order_id: String,
    order_line_id: String,
    /// The line's state (`ORDER_LINE_STATE_ADDED`, `ORDER_LINE_STATE_FIRED`, …).
    state: String,
    /// The station the published routing sent this fire to, absent on an add (ADR-0072).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    station_id: Option<String>,
    /// What came of the kitchen ticket: `PRINTED`, `NO_PRINTER`, `PRINTER_UNAVAILABLE` or
    /// `UNPRINTABLE_TEXT`. Absent on an add, which prints nothing (ADR-0100).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    ticket_print: Option<String>,
    /// What came of its order's order check, the one slip per order the fire printed for the pass
    /// where the store's print bindings ask for one (ADR-0297), as `ticket_print` says it. Absent
    /// where none was printed, which is every store with no such binding.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    order_check_print: Option<String>,
}

impl From<LineView> for LineResponse {
    fn from(view: LineView) -> Self {
        Self {
            order_id: view.order_id.to_string(),
            order_line_id: view.order_line_id.to_string(),
            state: view.state.as_wire().to_owned(),
            station_id: view
                .fired
                .as_ref()
                .map(|fired| fired.station_id.to_string()),
            ticket_print: None,
            order_check_print: None,
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/tables/{id}/lines",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.line.add"))),
    params(
        ("id" = String, Path, description = "The table's id, a ULID"),
    ),
    request_body(
        content = LineRequest, description = "The line as the till captured it from the menu it holds: `menu_item_id`, \
                       `display_name`, `quantity` (in thousandths), `unit_price`, `line_total`, \
                       `tax_class_id` and `tax_rate`, with optional `seat`, `course_id`, \
                       `modifier_menu_item_ids`, `modifier_choices` and `note`. The edge prices the line from its own \
                       menu and tax table (ADR-0290): the amounts, name and rate sent are not \
                       trusted, except an open-price item's typed `unit_price` within its bounds",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = LineResponse, description = "The line: `order_id`, `order_line_id`, its `state`, and `station_id` \
                                      once fired"),
        (status = 400, description = "The id is not a ULID, or a note longer than 200 characters or with a \
                                      control character"),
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
/// `POST /api/tables/{id}/lines` — add a line to the order the table holds.
pub(crate) async fn add_table_line<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<LineRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(table_id) = parse_ulid(&id).map(TableId::new) else {
        return bad_request("a table id is a ULID");
    };
    let note = match NoteText::parse(request.note.as_deref()) {
        Ok(note) => note,
        Err(refused) => return bad_request(refused.message()),
    };
    let choices = requested_choices(&request.modifier_choices);
    respond(
        edge.add_chosen_line(actor, table_id, request.into(), &choices, note)
            .await,
    )
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/lines/{id}/fire",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.line.fire"))),
    params(
        ("id" = String, Path, description = "The order line's id, a ULID"),
    ),
    request_body(
        content = FireRequest, description = "Optional `station_id`, to send the food to that station rather than the one the line \
                       routes to. `{}` routes as published",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = LineResponse, description = "The line, as a line command answers, with `ticket_print`: what came of \
                                      printing its station's ticket"),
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
    tag = "kitchen",
))]
/// `POST /api/lines/{id}/fire` — fire a line to its station.
pub(crate) async fn fire_line<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(id): Path<String>,
    Json(request): Json<FireRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_line_id) = parse_ulid(&id).map(OrderLineId::new) else {
        return bad_request("an order line id is a ULID");
    };
    let outcome = edge
        .fire_line(actor, order_line_id, request.station_id)
        .await;
    let Ok(view) = outcome else {
        return respond(outcome);
    };

    // After the commit: a printer that is down must not un-fire a line the kitchen is already
    // making, and a rolled-back fire must never have printed.
    let mut response = LineResponse::from(view.clone());
    if let Some(fired) = view.fired.as_ref() {
        let printed = print_ticket_for(printers.as_deref(), &edge, &view, fired).await;
        response.ticket_print = Some(printed.as_wire().to_owned());
    }
    if let Some(printers) = printers.as_deref() {
        let device = Some(actor.device_id);
        let checks =
            order_checks::print_order_checks(printers, &edge, device, std::slice::from_ref(&view))
                .await;
        response.order_check_print = checks
            .first()
            .map(|(_, outcome)| outcome.as_wire().to_owned());
    }
    Json(response).into_response()
}

/// How many a line should now be.
///
/// A quantity and nothing else. Unlike an add, no money crosses this boundary: the edge holds the
/// unit price the device captured when the line was added, so it extends the line itself rather than
/// being told what the line comes to. One less number a caller can get wrong, and one less way for a
/// guest to be charged a total that does not follow from the price they were quoted.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct QuantityRequest {
    quantity: Quantity,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/lines/{id}/quantity",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.line.add"))),
    params(
        ("id" = String, Path, description = "The order line's id, a ULID"),
    ),
    request_body(
        content = QuantityRequest, description = "`quantity`, in thousandths, greater than zero",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = LineResponse, description = "The line: `order_id`, `order_line_id`, its `state`, and `station_id` \
                                      once fired"),
        (status = 400, description = "The id is not a ULID, or the quantity is not greater than zero"),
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
/// `POST /api/lines/{id}/quantity` — change how many, while the line is still editable.
///
/// A non-positive quantity is refused here rather than by the domain, and the distinction is
/// deliberate: zero is not a business rule anybody argued about, it is a malformed request, in the
/// same class as a path segment that is not a ULID. "Take this off the order" is a **void** — a
/// different act, with its own event, its own reason code and its own permission once the kitchen
/// has seen it — and a quantity of zero must not become a quiet way to perform one.
pub(crate) async fn set_quantity<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<QuantityRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_line_id) = parse_ulid(&id).map(OrderLineId::new) else {
        return bad_request("an order line id is a ULID");
    };
    if request.quantity.as_milli() <= 0 {
        return bad_request("a quantity is greater than zero; removing a line is a void");
    }
    respond(
        edge.set_line_quantity(actor, order_line_id, request.quantity)
            .await,
    )
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/orders/{id}/fire",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.line.fire"))),
    params(
        ("id" = String, Path, description = "The order's id, a ULID"),
    ),
    request_body(
        content = FireRequest, description = "Optional `station_id`, to send the food to that station rather than the one the line \
                       routes to. `{}` routes as published",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = Vec<LineResponse>, description = "Each line fired, as a line command answers, with `ticket_print`: what \
                                      came of printing its station's ticket"),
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
    tag = "kitchen",
))]
/// `POST /api/orders/{id}/fire` — send every unsent line on an order, in one transaction.
///
/// The operator's act is "send this order". Firing line by line made it one tap and one round trip
/// each, and a failure halfway left half the order with the kitchen. The commit is all or nothing;
/// the tickets print afterwards, one per line, exactly as the single-line route does — a printer
/// that is down must not un-fire food the kitchen is already making.
///
/// An order with nothing unsent answers `200` with an empty list rather than a refusal: two devices
/// tapping send on the same table is an ordinary race, and the second one finding the work done is
/// the right outcome.
pub(crate) async fn fire_order<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(id): Path<String>,
    Json(request): Json<FireRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_id) = parse_ulid(&id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    let views = match edge.fire_order(actor, order_id, request.station_id).await {
        Ok(views) => views,
        Err(error) => return error_response(&error),
    };

    Json(fired_with_tickets(printers.as_deref(), &edge, Some(actor.device_id), views).await)
        .into_response()
}

/// Prints a ticket per fired line, then an order check per order where the store's bindings ask
/// for one, and returns the responses, for every fire route. `device` is the till that fired, whose
/// printer a till-bound order check prints at; `None` for a fire no person's device made.
///
/// After the commit, never inside it: a printer that is down must not un-fire food the kitchen is
/// already making, which is why this runs over views the transaction has already produced.
pub(super) async fn fired_with_tickets<S>(
    printers: Option<&Arc<Printers>>,
    edge: &Arc<Edge<S>>,
    device: Option<DeviceId>,
    views: Vec<LineView>,
) -> Vec<LineResponse>
where
    S: EventStore + Send + Sync + 'static,
{
    let mut body = Vec::with_capacity(views.len());
    for view in &views {
        let mut response = LineResponse::from(view.clone());
        if let Some(fired) = view.fired.as_ref() {
            let printed = print_ticket_for(printers, edge, view, fired).await;
            response.ticket_print = Some(printed.as_wire().to_owned());
        }
        body.push(response);
    }
    let Some(printers) = printers else {
        return body;
    };
    let checks = order_checks::print_order_checks(printers, edge, device, &views).await;
    for (response, view) in body.iter_mut().zip(&views) {
        response.order_check_print = checks
            .iter()
            .find(|(order_id, _)| *order_id == view.order_id && view.fired.is_some())
            .map(|(_, outcome)| outcome.as_wire().to_owned());
    }
    body
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/orders/{id}/fire/{course_id}",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.line.fire"))),
    params(
        ("id" = String, Path, description = "The order's id, a ULID"),
        ("course_id" = String, Path, description = "The course's id, a ULID"),
    ),
    request_body(
        content = FireRequest, description = "Optional `station_id`, to send the food to that station rather than the one the line \
                       routes to. `{}` routes as published",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = Vec<LineResponse>, description = "Each line fired, as a line command answers, with `ticket_print`: what \
                                      came of printing its station's ticket"),
        (status = 400, description = "An id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "kitchen",
))]
/// `POST /api/orders/{id}/fire/{course_id}` — send every unsent line on one course (ADR-0130).
///
/// [`fire_order`] narrowed to one course: "starters away" rather than "send the order". A separate
/// route rather than a field on the fire body, because they are two different operator acts and one
/// of them is gated — burying that in an optional field would make whether the store needs
/// `courses_enabled` depend on what happened to be in the JSON.
///
/// A store with courses off is refused here rather than answered with an empty list, so an operator
/// who taps a course control that should not exist learns why. A course with nothing unsent on it
/// answers `200` with an empty list, for the reason [`fire_order`] does: two devices sending the
/// starters is an ordinary race.
///
/// Tickets print afterwards, one per line, exactly as the other two fire routes do.
pub(crate) async fn fire_course<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path((id, course)): Path<(String, String)>,
    Json(request): Json<FireRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_id) = parse_ulid(&id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    let Some(course_id) = parse_ulid(&course).map(CourseId::new) else {
        return bad_request("a course id is a ULID");
    };
    let views = match edge
        .fire_course(actor, order_id, course_id, request.station_id)
        .await
    {
        Ok(views) => views,
        Err(error) => return error_response(&error),
    };
    Json(fired_with_tickets(printers.as_deref(), &edge, Some(actor.device_id), views).await)
        .into_response()
}

/// Runs the kitchen-ticket effect and says what came of it.
///
/// A composition with no dispatcher layered in reports `NO_PRINTER` — the truth for it.
async fn print_ticket_for<S>(
    printers: Option<&Arc<Printers>>,
    edge: &Arc<Edge<S>>,
    view: &LineView,
    fired: &crate::app::FiredLine,
) -> PrintOutcome
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(printers) = printers else {
        return PrintOutcome::NoPrinter;
    };
    let session = edge.session();
    let reference = crate::printing::short_reference(&view.order_id.to_string());
    let note = edge.line_note(view.order_line_id);
    let grid = edge.label_grid();
    // As the store's print bindings plan it (ADR-0297); with none, the one ticket it always was.
    let ticket = crate::printing::FiredTicket {
        store_id: edge.store_id(),
        // The line's own id as the idempotency key: a fire retried after an ambiguous failure
        // reuses it, and the kitchen gets one ticket rather than making the dish twice. A bound
        // copy's key derives from it, so a retry prints each copy once.
        job_id: EventId::new(view.order_line_id.as_ulid()),
        reference: &reference,
        fired,
        note: note.as_ref(),
        channel: edge.order_sales_channel(view.order_id),
        grid: &grid,
    };
    printers.print_planned_tickets(&session, &ticket).await
}

/// Maps a line command outcome to a response.
fn respond(outcome: Result<LineView, crate::app::AppError>) -> Response {
    match outcome {
        Ok(view) => Json(LineResponse::from(view)).into_response(),
        Err(error) => error_response(&error),
    }
}

/// A void as a till asks for it: the reason from the store's managed list, plus the manager's badge
/// and PIN when the line has already fired.
///
/// The approval is optional in the shape and required by the act — a line that never fired needs
/// none, and one that has cannot proceed without it. Making it optional here rather than splitting
/// the route in two keeps the till's one control talking to one endpoint: the till does not have to
/// know the fired/unfired rule, and the edge, which does, answers `403` when the PIN is the missing
/// piece.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct VoidLineRequest {
    reason_code_id: ReasonCodeId,
    /// The approving manager's badge code, when one is needed.
    #[serde(default)]
    approver_code: Option<String>,
    /// The approving manager's PIN. Never logged and never stored.
    #[serde(default)]
    approver_pin: Option<String>,
}

impl VoidLineRequest {
    /// The step-up pair, when the caller sent both halves. One half without the other is no
    /// approval at all rather than a refusal of its own — the act's own gate then answers.
    fn approval(&self) -> Option<Approval> {
        let code = self.approver_code.clone()?;
        let pin = self.approver_pin.clone()?;
        Some(Approval { code, pin })
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/lines/{id}/void",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["sales.line.add", "sales.line.void_fired"]))),
    params(
        ("id" = String, Path, description = "The order line's id, a ULID"),
    ),
    request_body(
        content = VoidLineRequest, description = "`reason_code_id`, a void reason from the managed list, and, where the void needs a \
                       manager, `approver_code` and `approver_pin`. Both are secrets and are never logged",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = LineResponse, description = "The line: `order_id`, `order_line_id`, its `state`, and `station_id` \
                                      once fired"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; the void \
                                      needs a manager's approval that was missing or refused, or the \
                                      approver is locked out; or this box was superseded by a replacement"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "orders",
))]
/// `POST /api/lines/{id}/void` — void a line, citing a reason from the store's managed list
/// (ADR-0115, roadmap B2.2).
///
/// A fired line needs [`pos_core::permission::Permission::VoidFiredLine`] and a manager's PIN with
/// it; an unfired one is an ordinary cancel. The edge decides which, so the till sends the same
/// request either way.
pub(crate) async fn void_line<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<VoidLineRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_line_id) = parse_ulid(&id).map(OrderLineId::new) else {
        return bad_request("an order line id is a ULID");
    };
    let approval = request.approval();
    respond(
        edge.void_line(
            actor,
            order_line_id,
            request.reason_code_id,
            approval.as_ref(),
        )
        .await,
    )
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct VoidComponentRequest {
    /// Which component, counted from 0 in the order the line's `component_shares` list them.
    component_index: u16,
    reason_code_id: ReasonCodeId,
    /// The approving manager's badge code, when one is needed.
    #[serde(default)]
    approver_code: Option<String>,
    /// The approving manager's PIN. Never logged and never stored.
    #[serde(default)]
    approver_pin: Option<String>,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/lines/{id}/components/void",
    security(("till_session" = [])),
    extensions(("x-permission" = json!(["sales.line.add", "sales.line.void_fired"]))),
    params(
        ("id" = String, Path, description = "The combo line's id, a ULID"),
    ),
    request_body(
        content = VoidComponentRequest, description = "`component_index`, then what a line void takes: \
                       `reason_code_id` and, where the void needs a manager, `approver_code` and \
                       `approver_pin`, which are never logged",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = LineResponse, description = "The combo line, repriced without the component; \
                                      the last component voids the line"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired"),
        (status = 403, description = "Nobody is signed in, or the needed manager approval was missing or refused"),
        (status = 404, description = "The edge holds no such line"),
        (status = 409, description = "Refused: `COMBO_COMPONENT_VOID_REFUSED` (not a combo, no such \
                                      component, or the rule is to void the whole combo), a reason \
                                      that is not a void reason, or what voiding the line would refuse"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "orders",
))]
/// `POST /api/lines/{id}/components/void` — void one component of a combo, its share taken off
/// the line (ADR-0295 decision 9).
pub(crate) async fn void_combo_component<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<VoidComponentRequest>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_line_id) = parse_ulid(&id).map(OrderLineId::new) else {
        return bad_request("an order line id is a ULID");
    };
    let approval = request
        .approver_code
        .zip(request.approver_pin)
        .map(|(code, pin)| Approval { code, pin });
    let component = usize::from(request.component_index);
    let reason = request.reason_code_id;
    respond(
        edge.void_combo_component(actor, order_line_id, component, reason, approval.as_ref())
            .await,
    )
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/lines/{id}/remove",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.line.add"))),
    params(
        ("id" = String, Path, description = "The order line's id, a ULID"),
    ),
    responses(
        (status = 200, body = LineResponse, description = "The line, now `ORDER_LINE_STATE_VOIDED`: off the order"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box was \
                                      superseded by a replacement"),
        (status = 404, description = "The edge holds no such line"),
        (status = 409, description = "Refused: the person lacks `sales.line.add`, or the line was already sent to \
                                      the kitchen, which is a void with its reason, or is gone. `pos-error-reason` \
                                      names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "orders",
))]
/// `POST /api/lines/{id}/remove` — take a line the kitchen never saw off the order, with no reason
/// ([ADR-0263](../../../../docs/adr/0263-a-line-never-sent-to-the-kitchen-is-removed-without-a-reason.md)).
///
/// It takes no body. A sent line is refused, and stays `POST /api/lines/{id}/void`'s.
pub(crate) async fn remove_line<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let Some(order_line_id) = parse_ulid(&id).map(OrderLineId::new) else {
        return bad_request("an order line id is a ULID");
    };
    respond(edge.remove_line(actor, order_line_id).await)
}

#[cfg(test)]
mod tests {
    use super::{LineRequest, requested_choices};

    const LINE: &str = r#"{
        "menu_item_id": "01JQ0000000000000000000011",
        "display_name": "Set lunch",
        "quantity": {"milli": 1000},
        "unit_price": {"currency_code": "VND", "amount_minor": 200000},
        "line_total": {"currency_code": "VND", "amount_minor": 200000},
        "tax_class_id": "01JQ0000000000000000000012",
        "tax_rate": {"numerator": 800, "denominator": 10000}
    }"#;

    /// An older till sends no choices, and its line reads as it always did (ADR-0291 decision 10).
    #[test]
    fn a_line_without_choices_still_reads_and_one_with_them_defaults_each_quantity_to_one() {
        let older: LineRequest = serde_json::from_str(LINE).expect("an older till's line reads");
        assert!(older.modifier_choices.is_empty());

        let mut newer: serde_json::Value = serde_json::from_str(LINE).expect("json");
        newer["modifier_choices"] = serde_json::json!([
            {"menu_item_id": "01JQ0000000000000000000013"},
            {"menu_item_id": "01JQ0000000000000000000014", "quantity": 2, "parent_index": 0},
        ]);
        let newer: LineRequest = serde_json::from_value(newer).expect("a newer till's line reads");
        let choices = requested_choices(&newer.modifier_choices);
        assert_eq!(
            choices
                .iter()
                .map(|choice| (choice.quantity, choice.parent_index))
                .collect::<Vec<_>>(),
            [(1, None), (2, Some(0))]
        );
    }
}
