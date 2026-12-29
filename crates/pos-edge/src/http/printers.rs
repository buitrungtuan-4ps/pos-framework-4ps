// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store's printers, and a test page on one (the setup plan's step 1.3).
//!
//! A new store's printers arrive in the published `devices` node, and until now the only way to
//! learn whether one was wired right was to sell something and watch for paper. `GET /api/printers`
//! lists what was published; `POST /api/printers/{device_id}/test` prints a page that names the
//! printer, through the same dispatch a receipt takes — direct, or through the device that owns its
//! transport (ADR-0112) — so a page that prints proves the path the guest's receipt will take.
//!
//! The test page needs [`Permission::ManageDevices`], like binding a print agent: it is paper and
//! noise at the counter, and on an agent-routed printer it is a job on a queue.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use pos_core::decision::Actor;
use pos_core::permission::Permission;
use pos_proto::ClockSource;
use pos_proto::ids::DeviceId;
use pos_proto::time::Timestamp;

use crate::app::{Edge, EdgeSession};
use crate::clock::SystemClock;
use crate::http::{bad_request, parse_ulid};
use crate::printing::{Printers, published_printers};
use pos_edge_app::store::EdgeStore;

/// One published printer, as the Devices screen lists it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct PrinterResponse {
    device_id: String,
    name: String,
    /// The station it serves, absent for the receipt printer.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    station_id: Option<String>,
}

/// What came of a test page: the same token a receipt's print reports (`PRINTED`, `NO_PRINTER`,
/// `PRINTER_UNAVAILABLE`, …).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct TestPrintResponse {
    print: &'static str,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/printers",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the published printers a till routes to"))),
    responses(
        (status = 200, body = Vec<PrinterResponse>, description = "The printers this store published, in publication order"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
    ),
    tag = "published configuration",
))]
/// `GET /api/printers` — the printers this store published, in publication order.
pub(crate) async fn list_printers<S>(State(edge): State<Arc<Edge<S>>>) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let session = edge.session();
    let printers: Vec<PrinterResponse> = published_printers(&session.devices)
        .into_iter()
        .map(|device| PrinterResponse {
            device_id: device.device_id.to_string(),
            name: device.name.as_str().to_owned(),
            station_id: device.station_id.map(|station| station.to_string()),
        })
        .collect();
    Json(printers).into_response()
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/printers/{id}/test",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("admin.device.manage"))),
    params(
        ("id" = String, Path, description = "The printer's device id, a ULID"),
    ),
    responses(
        (status = 200, body = TestPrintResponse, description = "`print`: what came of printing a page that names the printer"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or the \
                                      person's role does not grant managing devices (`PERMISSION_DENIED`)"),
    ),
    tag = "printing",
))]
/// `POST /api/printers/{device_id}/test` — print a page that names the printer.
pub(crate) async fn test_printer<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<Printers>>>,
    Path(id): Path<String>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let Some(device_id) = parse_ulid(&id).map(DeviceId::new) else {
        return bad_request("a printer id is a ULID");
    };
    let session = edge.session();
    if !session
        .staff
        .grants(actor.employee_id, Permission::ManageDevices)
    {
        return (
            StatusCode::FORBIDDEN,
            [(crate::http::ERROR_REASON_HEADER, "PERMISSION_DENIED")],
            "printing a test page needs a manager signed in on this device",
        )
            .into_response();
    }
    // A composition with no dispatcher layered in (a route test, the fakes example) has nothing to
    // print on, which is the truth to report rather than a silent success.
    let outcome = match printers {
        Some(Extension(printers)) => {
            printers
                .print_test_page(
                    &session,
                    edge.store_id(),
                    edge.print_job_id(),
                    device_id,
                    &printed_at(SystemClock.now(), &session),
                )
                .await
        }
        None => crate::printing::PrintOutcome::NoPrinter,
    };
    Json(TestPrintResponse {
        print: outcome.as_wire(),
    })
    .into_response()
}

/// When a test page printed, as the shop's wall clock reads it: the store's timezone, named.
///
/// A store PC's clock usually keeps UTC, so the instant's own text told somebody in Ho Chi Minh City
/// that a page printed at lunchtime came out at five in the morning.
fn printed_at(now: Timestamp, session: &EdgeSession) -> String {
    match (session.written_time(now), session.timezone.iana_name()) {
        (Some(local), Some(name)) => format!("{local} ({name})"),
        (Some(local), None) => local,
        // Unreachable for a clock reading. The instant is still the truth, so print that.
        (None, _) => now.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use pos_core::business_date::StoreTimeZone;

    use pos_proto::locale::{DateFormat, DateOrder};

    use super::printed_at;
    use crate::app::EdgeSession;

    #[test]
    fn a_test_page_prints_the_shop_s_time_and_names_its_zone() {
        let mut session = EdgeSession {
            timezone: StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("a real zone"),
            ..EdgeSession::bootstrap()
        };
        let now = "2026-09-24T05:40:00Z".parse().expect("an instant");
        assert_eq!(
            printed_at(now, &session),
            "2026-09-24 12:40 (Asia/Ho_Chi_Minh)"
        );
        // Dated as the country writes it, once it says how (ADR-0370).
        session.date_format = DateFormat {
            date_order: DateOrder::DayMonthYear,
            separator: '/',
            invoice_confirmed: false,
        };
        assert_eq!(
            printed_at(now, &session),
            "24/09/2026 12:40 (Asia/Ho_Chi_Minh)"
        );
    }
}
