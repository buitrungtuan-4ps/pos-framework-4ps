// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /api/sync` — what the status bar says about the cloud
//! ([ADR-0137](../../../../docs/adr/0137-a-deep-outbox-warns-and-never-refuses.md)).
//!
//! `docs/ui-ux.md` §4: a store that lost the internet reads *"Offline — selling normally"*, counts
//! its pending events, and blocks nothing. This is the read that lets a device say so.
//!
//! It also carries what the box last measured of its own clock (roadmap-v3 **PF4**,
//! [`crate::sntp`]), which the Devices screen draws. A second route would have been a second poll
//! for one more fact about the same box, and the fields are additive: a device that predates them
//! reads the outbox exactly as before.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use pos_proto::time::Timestamp;

use crate::app::Edge;
use crate::http::error_response;
use crate::sntp::{ClockReading, drift_alarm_ms};
use crate::sync_status::{OUTBOX_PLANNED_DEPTH, SyncReport};
use pos_edge_app::store::EdgeStore;

/// The cloud link and the outbox, as a device draws them.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SyncResponse {
    /// Events committed on this box and not yet acknowledged by the cloud.
    outbox_depth: u64,
    /// Of those, the settled bills (`billing.bill.settled`): what the till says as "N hóa đơn chờ
    /// gửi" ([ADR-0264](../../../../docs/adr/0264-the-outbox-counts-the-bills-waiting-to-be-sent.md)).
    outbox_bills: u64,
    /// The depth the warnings are graded against. Not a limit: the store sells past it.
    outbox_planned_depth: u64,
    /// `OUTBOX_LEVEL_NORMAL`, `_ELEVATED` (half the plan), `_HIGH` (four fifths) or `_BEYOND`.
    outbox_level: &'static str,
    /// `CLOUD_LINK_ONLINE`, `CLOUD_LINK_OFFLINE`, or `CLOUD_LINK_UNSPECIFIED` when nothing has tried.
    cloud_link: &'static str,
    /// When the outbox drain last reached the cloud; absent if it has not since the edge started.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    last_sync_time: Option<Timestamp>,
    /// `CLOCK_DRIFT_OK`, `CLOCK_DRIFT_ALARM` past `clock_drift_alarm_ms`, or
    /// `CLOCK_DRIFT_UNSPECIFIED` when no probe has succeeded since the edge started.
    clock_drift: &'static str,
    /// The offset either way past which the clock alarms, in milliseconds.
    clock_drift_alarm_ms: u64,
    /// This box's clock minus the time server's, in milliseconds; absent until measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    clock_offset_ms: Option<i64>,
    /// When that was measured, on this box's own clock; absent until measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    clock_measure_time: Option<Timestamp>,
    /// How many guest orders wait for a member of staff (ADR-0116), which every screen's bar says.
    guest_orders_waiting: usize,
}

impl SyncResponse {
    fn new(report: SyncReport, clock: Option<ClockReading>, guest_orders_waiting: usize) -> Self {
        Self {
            outbox_depth: report.outbox_depth,
            outbox_bills: report.outbox_bills,
            outbox_planned_depth: OUTBOX_PLANNED_DEPTH,
            outbox_level: report.outbox_level.as_wire(),
            cloud_link: report.cloud_link.as_wire(),
            last_sync_time: report.last_sync_time,
            clock_drift: clock.map_or("CLOCK_DRIFT_UNSPECIFIED", |reading| {
                reading.drift().as_wire()
            }),
            clock_drift_alarm_ms: drift_alarm_ms(),
            clock_offset_ms: clock.map(|reading| reading.offset_ms),
            clock_measure_time: clock.map(|reading| reading.measure_time),
            guest_orders_waiting,
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/sync",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the sync state every till shows in its status bar"))),
    responses(
        (status = 200, body = SyncResponse, description = "The outbox depth and its level against the planned depth, the cloud link, \
                                      when the outbox last reached the cloud, the box's measured clock offset, \
                                      and how many guest orders wait for staff. \
                                      The store sells at any depth"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
    ),
    tag = "status",
))]
/// `GET /api/sync` — the outbox depth, its level, the cloud link, and the box's clock.
pub(crate) async fn sync_status<S>(State(edge): State<Arc<Edge<S>>>) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    match edge.sync_report().await {
        Ok(report) => {
            let waiting = edge.orders_awaiting_staff_confirmation().len();
            let clock = edge.clock_status().reading();
            Json(SyncResponse::new(report, clock, waiting)).into_response()
        }
        Err(error) => error_response(&error),
    }
}
