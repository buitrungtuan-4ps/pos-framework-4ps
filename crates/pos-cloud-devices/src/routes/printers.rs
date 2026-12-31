// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A printer an operator adds by its address, and an approved printer's settings: the terminal that
//! holds its transport, its cash drawer and its paper.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, mint_ulid, require_permission};
use pos_cloud_api::response::{api_error_with_details, parse_ulid_fields, service_unavailable};
use pos_proto::determinism::ClockSource;
use pos_proto::devices::PaperWidth;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::{ErrorStatus, WireEnum};
use serde::Deserialize;

use super::{DeviceState, ProposeDeviceResponse, device_error_response, device_write_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::devices::{
    DeviceKind, DeviceProposalId, DeviceProposalStatus, DeviceProposalStore,
    PersistedDeviceProposal,
};
use pos_cloud_api::conditional::if_match;
use pos_cloud_api::refusal::{accepted_tokens, enum_refusal};

/// An operator adds a printer they can read the address of.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct AddPrinterRequest {
    /// The tenant the store belongs to (a 26-character ULID).
    tenant_id: String,
    /// The store the printer stands in (a ULID).
    store_id: String,
    /// What to call it on every screen that names it.
    name: String,
    /// Where the store server reaches it: `192.168.1.50:9100` on the network (a bare address gets
    /// port 9100), or the device's path on the store server, such as `/dev/usb/lp0`.
    address: String,
}

#[utoipa::path(
    post,
    path = "/admin/devices/printers",
    extensions(("x-permission" = json!("console.devices.manage"))),
    security(("session_cookie" = [])),
    request_body(
        content = AddPrinterRequest, description = "`tenant_id`, the `store_id` the printer stands in, its `name` and its \
                       `address`: a network address, or a device path on the store server",
        content_type = "application/json",
    ),
    responses(
        (status = 201, body = ProposeDeviceResponse, description = "Added: its `id`, and `status` pending until it is approved, where how it is \
                                      attached and the station it serves are said. Audited"),
        (status = 400, description = "tenant_id or store_id is not a ULID, name or address is blank, or the \
                                      address is a web address or holds a space", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.devices.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The device store or the entropy source is unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "device onboarding",
)]
/// A super-admin adds a printer by its address.
///
/// Nothing in this release finds a printer on the shop's network, so without this a printer could be
/// proposed only by a call with a store's API key. It joins the queue a store's own proposal joins
/// ([ADR-0041](../../../docs/adr/0041-device-onboarding.md)), pending: approving it is still the act
/// that says how it is attached and what it prints.
pub(super) async fn add_printer<D, A, K, C>(
    State(state): State<DeviceState<D, A, K, C>>,
    headers: HeaderMap,
    Json(request): Json<AddPrinterRequest>,
) -> Response
where
    D: DeviceProposalStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageDevices,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, store_id) = match parse_ulid_fields([
        ("tenant_id", &request.tenant_id),
        ("store_id", &request.store_id),
    ]) {
        Ok([tenant_id, store_id]) => (TenantId::new(tenant_id), StoreId::new(store_id)),
        Err(refusal) => return refusal,
    };
    let (name, address) = (request.name.trim(), request.address.trim());
    let mut wrong: Vec<(&str, &str)> = Vec::with_capacity(2);
    if name.is_empty() {
        wrong.push(("name", "REQUIRED"));
    }
    if address.is_empty() {
        wrong.push(("address", "REQUIRED"));
    } else if address.contains("://") || address.contains(char::is_whitespace) {
        wrong.push(("address", "INVALID_FORMAT"));
    }
    if !wrong.is_empty() {
        return api_error_with_details(
            ErrorStatus::InvalidArgument,
            "a printer needs a name and an address such as 192.168.1.50:9100 or /dev/usb/lp0",
            &wrong,
        );
    }
    let Some(id) =
        mint_ulid(state.clock.now().as_milliseconds_since_epoch()).map(DeviceProposalId::new)
    else {
        tracing::error!("could not read OS entropy to mint a printer's device id");
        return service_unavailable("device");
    };
    let printer = PersistedDeviceProposal {
        id,
        tenant_id,
        store_id,
        kind: DeviceKind::Printer,
        name: name.to_owned(),
        address: address.to_owned(),
    };
    if let Err(error) = state.devices.propose(&printer).await {
        return device_error_response(&error);
    }
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "device_printer.create",
        "device_proposal",
        &id.to_string(),
        None,
        Some(serde_json::json!({
            "store_id": store_id.to_string(),
            "kind": DeviceKind::Printer.as_wire(),
            "address": printer.address,
        })),
    )
    .await;
    (
        StatusCode::CREATED,
        Json(ProposeDeviceResponse {
            id: id.to_string(),
            status: DeviceProposalStatus::Pending,
        }),
    )
        .into_response()
}

/// An operator points an approved device at the terminal that holds its transport, or clears it.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct SetPrintAgentRequest {
    /// The tenant the device belongs to (a 26-character ULID).
    tenant_id: String,
    /// The terminal whose agent will write this printer's bytes (a ULID), or `null` to go back to
    /// the edge opening the address itself.
    #[serde(default)]
    agent_device_id: Option<String>,
}

#[utoipa::path(
    post,
    path = "/admin/devices/proposals/{id}/agent",
    extensions(("x-permission" = json!("console.devices.manage"))),
    security(("session_cookie" = [])),
    params(
        ("id" = String, Path, description = "The approved printer's 26-character ULID"),
        ("If-Match" = String, Header, description = "The version the device was read at \
                                                     (ADR-0094). Required; a wildcard is refused"),
    ),
    request_body(
        content = SetPrintAgentRequest, description = "`tenant_id` and `agent_device_id`, the terminal whose print agent writes this \
                       printer's bytes (ADR-0112), or `null` for the store's edge to open the \
                       printer's address itself. Whether the id names a terminal is checked when \
                       the devices are published, since the terminal may be created after the pick",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Saved, and audited. It reaches the store on the next devices \
                                      publish"),
        (status = 400, description = "An id is not a ULID, the device names itself as its agent, or \
                                      If-Match is absent, malformed, or a wildcard", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.devices.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The tenant has no approved device with that id", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 412, description = "The device changed since you read it: re-read it and try \
                                      again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The device store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "printers",
)]
/// A super-admin picks (or clears) the print agent for an approved device
/// ([ADR-0112](../../../docs/adr/0112-print-agents.md)).
///
/// Behind `ManageDevices` with an `If-Match`
/// ([ADR-0094](../../../docs/adr/0094-console-optimistic-concurrency.md)) and an audit entry: two
/// managers picking different agents for one printer is the ordinary race, and last-write-wins would
/// leave the loser believing a decision that is not in the database.
///
/// It deliberately does **not** check that the id names a terminal. Resolvability is a property of
/// the set being published — the terminal may be created after this pick — so the check lives in
/// [`admin_publish_devices`], which sees the whole node at once and is the last gate before a store
/// hears about any of it.
pub(super) async fn set_print_agent<D, A, K, C>(
    State(state): State<DeviceState<D, A, K, C>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(request): Json<SetPrintAgentRequest>,
) -> Response
where
    D: DeviceProposalStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageDevices,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, id) = match parse_ulid_fields([("tenant_id", &request.tenant_id), ("id", &id)])
    {
        Ok([tenant_id, id]) => (TenantId::new(tenant_id), DeviceProposalId::new(id)),
        Err(refusal) => return refusal,
    };
    let agent = match request.agent_device_id.as_deref() {
        None => None,
        Some(raw) => match parse_ulid_fields([("agent_device_id", raw)]) {
            Ok([agent]) => Some(DeviceProposalId::new(agent)),
            Err(refusal) => return refusal,
        },
    };
    if agent == Some(id) {
        return api_error_with_details(
            ErrorStatus::InvalidArgument,
            "a device cannot be its own print agent",
            &[("agent_device_id", "SELF_REFERENCE")],
        );
    }
    let expected = match if_match(&headers) {
        Ok(expected) => expected,
        Err(refusal) => return refusal,
    };
    let written = state
        .devices
        .set_agent(tenant_id, id, agent, expected.as_str())
        .await;
    device_write_response(
        &state,
        &context,
        (tenant_id, id),
        "device_proposal.set_agent",
        serde_json::json!({ "agent_device_id": agent.map(|agent| agent.to_string()) }),
        written,
    )
    .await
}

/// An operator marks an approved printer as having a cash drawer wired to it, or clears the mark.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct SetDrawerRequest {
    /// The tenant the device belongs to (a 26-character ULID).
    tenant_id: String,
    /// Whether a cash drawer is on this printer's kick port.
    drawer_attached: bool,
}

#[utoipa::path(
    post,
    path = "/admin/devices/proposals/{id}/drawer",
    extensions(("x-permission" = json!("console.devices.manage"))),
    security(("session_cookie" = [])),
    params(
        ("id" = String, Path, description = "The approved printer's 26-character ULID"),
        ("If-Match" = String, Header, description = "The version the device was read at \
                                                     (ADR-0094). Required; a wildcard is refused"),
    ),
    request_body(
        content = SetDrawerRequest, description = "`tenant_id` and `drawer_attached`, whether a cash drawer is wired to the \
                       printer's kick port (ADR-0165 decision 4). It decides whether the till can \
                       open a drawer of cash",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Saved, and audited. It reaches the store on the next devices \
                                      publish"),
        (status = 400, description = "An id is not a ULID, or If-Match is absent, malformed, or a \
                                      wildcard", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.devices.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The tenant has no approved device with that id", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 412, description = "The device changed since you read it: re-read it and try \
                                      again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The device store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "printers",
)]
/// A super-admin ticks (or clears) **Cash drawer attached** on an approved printer
/// ([ADR-0165](../../../docs/adr/0165-cash-paid-in-and-out-is-counted-in-the-drawer-and-a-no-sale-opening-needs-a-manager.md)
/// decision 4).
///
/// The agent pick's guards, for the agent pick's reasons: `ManageDevices`, an `If-Match`, and an
/// audit entry. The mark decides whether a drawer full of cash can be sprung from the till, so who
/// set it, and when, is worth a row. It reaches a store on the next devices publish, as every other
/// fact about a device does.
pub(super) async fn set_drawer_attached<D, A, K, C>(
    State(state): State<DeviceState<D, A, K, C>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(request): Json<SetDrawerRequest>,
) -> Response
where
    D: DeviceProposalStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageDevices,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, id) = match parse_ulid_fields([("tenant_id", &request.tenant_id), ("id", &id)])
    {
        Ok([tenant_id, id]) => (TenantId::new(tenant_id), DeviceProposalId::new(id)),
        Err(refusal) => return refusal,
    };
    let expected = match if_match(&headers) {
        Ok(expected) => expected,
        Err(refusal) => return refusal,
    };
    let written = state
        .devices
        .set_drawer(tenant_id, id, request.drawer_attached, expected.as_str())
        .await;
    device_write_response(
        &state,
        &context,
        (tenant_id, id),
        "device_proposal.set_drawer",
        serde_json::json!({ "drawer_attached": request.drawer_attached }),
        written,
    )
    .await
}

/// An operator says what paper an approved printer takes and whether it cuts it.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct SetPaperRequest {
    /// The tenant the device belongs to (a 26-character ULID).
    tenant_id: String,
    /// The paper the printer takes, as its `PAPER_WIDTH_…` token.
    paper_width: String,
    /// Whether the printer cuts its paper: `false` for one with no cutter.
    cuts_paper: bool,
}

#[utoipa::path(
    post,
    path = "/admin/devices/proposals/{id}/paper",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.devices.manage"))),
    params(
        ("id" = String, Path, description = "The approved printer's 26-character ULID"),
        ("If-Match" = String, Header, description = "The version the printer was read at \
                                                     (ADR-0094). Required; a wildcard is refused"),
    ),
    request_body(
        content = SetPaperRequest, description = "`tenant_id`; `paper_width`, one of `PAPER_WIDTH_MILLIMETRES_80` (42 \
                       characters a line and a 576-dot raster), \
                       `PAPER_WIDTH_MILLIMETRES_80_COLUMNS_48` (48 characters, 576 dots) and \
                       `PAPER_WIDTH_MILLIMETRES_58` (32 characters, 384 dots); and `cuts_paper`, \
                       `false` for a printer with no cutter. A printer nobody has set prints as \
                       80 mm paper with a cutter",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Saved. It reaches the store on the next devices publish, \
                                      `POST /admin/devices/publish`"),
        (status = 400, description = "`paper_width` is not one of the three, an id is not a \
                                      ULID, or If-Match is absent, malformed, or a wildcard", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.devices.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The tenant has no approved device with that id", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 412, description = "The device changed since you read it: re-read it and try \
                                      again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The device store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "printers",
)]
/// A super-admin says what paper an approved printer takes and whether it cuts it
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
/// decision 2).
///
/// The drawer mark's guards, for the drawer mark's reasons: `ManageDevices`, an `If-Match`, and an
/// audit entry. The width decides how a receipt is laid out and how wide a raster is drawn, and the
/// cutter whether a printer is sent a cut, so who set them is worth a row. They reach a store on the
/// next devices publish, as every other fact about a device does. `PAPER_WIDTH_UNSPECIFIED` is
/// refused with every token this release does not know: it is what an older reader takes a newer
/// paper to be, never a choice.
pub(super) async fn admin_set_printer_paper<D, A, K, C>(
    State(state): State<DeviceState<D, A, K, C>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(request): Json<SetPaperRequest>,
) -> Response
where
    D: DeviceProposalStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageDevices,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, id) = match parse_ulid_fields([("tenant_id", &request.tenant_id), ("id", &id)])
    {
        Ok([tenant_id, id]) => (TenantId::new(tenant_id), DeviceProposalId::new(id)),
        Err(refusal) => return refusal,
    };
    let paper_width = match PaperWidth::from_wire(&request.paper_width) {
        Some(known) if known != PaperWidth::Unspecified => known,
        _ => return enum_refusal("paper_width", accepted_tokens::<PaperWidth>()),
    };
    let expected = match if_match(&headers) {
        Ok(expected) => expected,
        Err(refusal) => return refusal,
    };
    let written = state
        .devices
        .set_paper(
            tenant_id,
            id,
            paper_width,
            request.cuts_paper,
            expected.as_str(),
        )
        .await;
    device_write_response(
        &state,
        &context,
        (tenant_id, id),
        "device_proposal.set_paper",
        serde_json::json!({
            "paper_width": paper_width.as_wire(),
            "cuts_paper": request.cuts_paper,
        }),
        written,
    )
    .await
}
