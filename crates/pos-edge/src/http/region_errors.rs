// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /api/region_errors`: a till's count of the regions that showed their error state, written
//! to the edge's own log
//! ([ADR-0335](../../../../docs/adr/0335-the-till-reports-a-regions-error-state-to-its-edge-log-in-closed-fields.md)).
//!
//! A screen draws each region inside the kit's `Region`, which shows its own error state when the
//! region throws. The till counts those per component id and sends at most one request a minute
//! with the minute's counts. This route checks the body against closed fields only, sums it into a
//! bounded in-memory map keyed by `(component_id, ui_version, device_class)`, and writes one `INFO`
//! line per key a minute. Nothing is stored beyond that minute, and nothing goes to the cloud.
//!
//! # Closed fields, nothing personal
//!
//! The body names a release, a device class, the till's window start and up to
//! [`REPORTS_MAX`] `{ component_id, count }` pairs, and nothing else: an unknown field is refused,
//! so the shape cannot grow free text. The component id must be in this release's component
//! catalogue ([`pos_proto::screen::Component::find`]), and the device class a `DEVICE_CLASS_*`
//! value. The caller's device id is never read here and never written to a line.
//!
//! # Bounded
//!
//! The body is read up to [`BODY_BYTES_MAX`] and no further. The map holds at most [`KEYS_MAX`]
//! keys; a report past them adds to one overflow count written in the same minute. At most one
//! flush is pending at a time, a task that sleeps out the [`WINDOW`] and drains the map, so a
//! busy till cannot pile up tasks. The lock is a plain mutex held for a few map operations, never
//! across an `.await`.
//!
//! # The paired gate, and no second one
//!
//! A paired device's own errand ([`RouteGate::NoPerson`](super::route_permissions::RouteGate)): a
//! region can fail on the sign-in screen, before anyone is signed in.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde::Deserialize;

use pos_proto::WireEnum as _;
use pos_proto::devices::DeviceClass;
use pos_proto::screen::Component;
use pos_proto::time::Timestamp;

use super::bad_request;

/// The largest body the route reads, in bytes (decision 2).
const BODY_BYTES_MAX: usize = 2048;

/// The most `{ component_id, count }` pairs one request may carry (decision 2).
const REPORTS_MAX: usize = 16;

/// The longest `ui_version`, in characters (decision 2).
const UI_VERSION_CHARS_MAX: usize = 32;

/// The largest `count` one pair may carry (decision 2).
const COUNT_MAX: u32 = 10_000;

/// The most keys the edge sums at once; a report past them adds to the overflow count
/// (decision 3).
const KEYS_MAX: usize = 32;

/// How long the edge sums before it writes its lines (decision 3).
const WINDOW: Duration = Duration::from_secs(60);

/// What a till sends: the minute's error counts for its regions.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct RegionErrorReport {
    /// The till's release, at most 32 characters of `[0-9A-Za-z.+-]`.
    ui_version: String,
    /// The class of device the till draws for, a `DEVICE_CLASS_*` value.
    device_class: String,
    /// When the till's minute began, by the till's own clock. The edge's line time is the one to
    /// trust.
    #[expect(
        dead_code,
        reason = "checked by parsing and not logged: the edge's own line time is the one to trust"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    window_start_time: Timestamp,
    /// At most 16 regions and how many times each showed its error state.
    reports: Vec<RegionErrorCount>,
}

/// One region's count in a [`RegionErrorReport`].
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct RegionErrorCount {
    /// The region's component id, from this release's component catalogue.
    component_id: String,
    /// How many times it showed its error state in the minute, 1 to 10,000.
    count: u32,
}

/// A checked report's counts: each component id, from the catalogue, and its count.
type Counts = Vec<(&'static str, u32)>;

/// What a line is written for: a region, on a release, on a class of device.
type Key = (&'static str, String, &'static str);

/// The minute's sums.
#[derive(Debug, Default)]
struct Window {
    /// At most [`KEYS_MAX`] keys.
    counts: BTreeMap<Key, u64>,
    /// What arrived for a key past [`KEYS_MAX`].
    overflow: u64,
    /// Whether a flush is already waiting out the window.
    flush_pending: bool,
}

/// One line the edge writes at the end of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    /// A key's sum.
    Key {
        /// The region's component id.
        component_id: &'static str,
        /// The till's release.
        ui_version: String,
        /// The class of device.
        device_class: &'static str,
        /// How many times the region showed its error state.
        error_count: u64,
    },
    /// What arrived past [`KEYS_MAX`].
    Overflow {
        /// How many times, across every key that did not fit.
        error_count: u64,
    },
}

/// The edge's in-memory sums, bounded by [`KEYS_MAX`].
#[derive(Debug, Default)]
pub(crate) struct RegionTally {
    window: Mutex<Window>,
}

impl RegionTally {
    /// Adds a checked report. Answers whether the caller should schedule the window's flush: true
    /// for the first report of a window, false while one is already pending.
    fn add(
        &self,
        ui_version: &str,
        device_class: &'static str,
        counts: &[(&'static str, u32)],
    ) -> bool {
        if counts.is_empty() {
            return false;
        }
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        for &(component_id, count) in counts {
            let key = (component_id, ui_version.to_owned(), device_class);
            let fits = window.counts.len() < KEYS_MAX || window.counts.contains_key(&key);
            if fits {
                let sum = window.counts.entry(key).or_default();
                *sum = sum.saturating_add(u64::from(count));
            } else {
                window.overflow = window.overflow.saturating_add(u64::from(count));
            }
        }
        !std::mem::replace(&mut window.flush_pending, true)
    }

    /// Takes the window's sums, leaving an empty window with no flush pending.
    fn drain(&self) -> Vec<Line> {
        let window =
            std::mem::take(&mut *self.window.lock().unwrap_or_else(PoisonError::into_inner));
        let mut lines: Vec<Line> = window
            .counts
            .into_iter()
            .map(
                |((component_id, ui_version, device_class), error_count)| Line::Key {
                    component_id,
                    ui_version,
                    device_class,
                    error_count,
                },
            )
            .collect();
        if window.overflow > 0 {
            lines.push(Line::Overflow {
                error_count: window.overflow,
            });
        }
        lines
    }

    /// Writes the window's lines to the edge's log, one `INFO` line per key and one for the
    /// overflow.
    fn flush(&self) {
        for line in self.drain() {
            match line {
                Line::Key {
                    component_id,
                    ui_version,
                    device_class,
                    error_count,
                } => tracing::info!(
                    component_id,
                    ui_version,
                    device_class,
                    error_count,
                    "a till region showed its error state"
                ),
                Line::Overflow { error_count } => tracing::info!(
                    error_count,
                    keys_max = KEYS_MAX,
                    "till region errors past the key limit"
                ),
            }
        }
    }
}

/// The route, over its own tally. Merged behind the paired gate by
/// [`domain_router`](super::domain_router).
pub(super) fn router() -> Router {
    Router::new()
        .route("/api/region_errors", post(report_region_errors))
        .with_state(Arc::new(RegionTally::default()))
}

/// Whether `ui_version` is 1 to [`UI_VERSION_CHARS_MAX`] characters of `[0-9A-Za-z.+-]`.
fn is_ui_version(ui_version: &str) -> bool {
    !ui_version.is_empty()
        && ui_version.len() <= UI_VERSION_CHARS_MAX
        && ui_version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-'))
}

/// The report's pairs, each against the catalogue, or the refusal's reason.
fn checked(report: &RegionErrorReport) -> Result<(&'static str, Counts), &'static str> {
    if !is_ui_version(&report.ui_version) {
        return Err("ui_version must be 1 to 32 characters of [0-9A-Za-z.+-]");
    }
    let device_class = DeviceClass::from_wire(&report.device_class)
        .ok_or("device_class must be a DEVICE_CLASS_* value")?
        .as_wire();
    if report.reports.len() > REPORTS_MAX {
        return Err("reports may carry at most 16 regions");
    }
    let mut counts = Vec::with_capacity(report.reports.len());
    for pair in &report.reports {
        let component = Component::find(&pair.component_id)
            .ok_or("component_id must be in this release's component catalogue")?;
        if !(1..=COUNT_MAX).contains(&pair.count) {
            return Err("count must be 1 to 10000");
        }
        counts.push((component.component_id, pair.count));
    }
    Ok((device_class, counts))
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/region_errors",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("a paired device reports its own regions' error counts, \
                                                  before or after sign-in (ADR-0335)"))),
    request_body(content = RegionErrorReport, description = "The minute's error counts, at most 2 KiB; \
                                                             unknown fields are refused"),
    responses(
        (status = 204, description = "Counted; the edge writes it to its log within the minute"),
        (status = 400, description = "The body breaks a rule: over 2 KiB, an unknown field, a \
                                      ui_version, device_class, component_id or count out of bounds, \
                                      or more than 16 regions"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
    ),
    tag = "status",
))]
/// A till reports how many times each region showed its error state in the last minute.
pub(super) async fn report_region_errors(
    State(tally): State<Arc<RegionTally>>,
    body: Body,
) -> Response {
    let Ok(bytes) = axum::body::to_bytes(body, BODY_BYTES_MAX).await else {
        return bad_request("the body must be at most 2 KiB");
    };
    let Ok(report) = serde_json::from_slice::<RegionErrorReport>(&bytes) else {
        return bad_request("the body must be a region error report with no other fields");
    };
    let (device_class, counts) = match checked(&report) {
        Ok(checked) => checked,
        Err(why) => return bad_request(why),
    };
    if tally.add(&report.ui_version, device_class, &counts) {
        let tally = Arc::clone(&tally);
        tokio::spawn(async move {
            tokio::time::sleep(WINDOW).await;
            tally.flush();
        });
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt as _;

    use super::{BODY_BYTES_MAX, KEYS_MAX, Line, RegionTally, router};

    /// Two catalogue component ids.
    const MENU: &str = "menu_buttons";
    const BILL: &str = "order_bill";

    fn body(reports: &str) -> String {
        format!(
            r#"{{"ui_version":"1.4.0","device_class":"DEVICE_CLASS_TERMINAL","window_start_time":"2026-12-27T03:00:00Z","reports":{reports}}}"#
        )
    }

    async fn post(body: String) -> StatusCode {
        router()
            .oneshot(
                Request::post("/api/region_errors")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .expect("a request"),
            )
            .await
            .expect("an answer")
            .status()
    }

    #[tokio::test]
    async fn a_report_in_closed_fields_is_counted() {
        let reports = format!(
            r#"[{{"component_id":"{MENU}","count":3}},{{"component_id":"{BILL}","count":1}}]"#
        );
        assert_eq!(post(body(&reports)).await, StatusCode::NO_CONTENT);
        assert_eq!(
            post(body("[]")).await,
            StatusCode::NO_CONTENT,
            "nothing to count"
        );
    }

    #[tokio::test]
    async fn each_rule_refuses_with_400() {
        let ok = format!(r#"[{{"component_id":"{MENU}","count":1}}]"#);
        let cases = [
            (
                "ui_version too long",
                body(&ok).replace("1.4.0", &"9".repeat(33)),
            ),
            (
                "ui_version outside the charset",
                body(&ok).replace("1.4.0", "1.4 0"),
            ),
            ("ui_version empty", body(&ok).replace("1.4.0", "")),
            (
                "device_class not one",
                body(&ok).replace("DEVICE_CLASS_TERMINAL", "TERMINAL"),
            ),
            (
                "window_start_time not a time",
                body(&ok).replace("2026-12-27T03:00:00Z", "yesterday"),
            ),
            (
                "unknown component",
                body(r#"[{"component_id":"not_a_component","count":1}]"#),
            ),
            (
                "count zero",
                body(&format!(r#"[{{"component_id":"{MENU}","count":0}}]"#)),
            ),
            (
                "count too large",
                body(&format!(r#"[{{"component_id":"{MENU}","count":10001}}]"#)),
            ),
            (
                "unknown top field",
                body(&ok).replace(r#""reports""#, r#""device_id":"x","reports""#),
            ),
            (
                "unknown pair field",
                body(&format!(
                    r#"[{{"component_id":"{MENU}","count":1,"message":"x"}}]"#
                )),
            ),
            (
                "a field missing",
                body(&ok).replace(r#""device_class":"DEVICE_CLASS_TERMINAL","#, ""),
            ),
            ("not json", "nope".to_owned()),
        ];
        for (why, sent) in cases {
            assert_eq!(post(sent).await, StatusCode::BAD_REQUEST, "{why}");
        }
        let at_most = format!(r#"{{"component_id":"{MENU}","count":1}}"#);
        let sixteen = format!("[{}]", vec![at_most.as_str(); 16].join(","));
        assert_eq!(
            post(body(&sixteen)).await,
            StatusCode::NO_CONTENT,
            "16 regions"
        );
        let seventeen = format!("[{}]", vec![at_most.as_str(); 17].join(","));
        assert_eq!(
            post(body(&seventeen)).await,
            StatusCode::BAD_REQUEST,
            "17 regions"
        );
        let ten_thousand = body(&format!(r#"[{{"component_id":"{MENU}","count":10000}}]"#));
        assert_eq!(
            post(ten_thousand).await,
            StatusCode::NO_CONTENT,
            "the largest count"
        );
    }

    #[tokio::test]
    async fn a_body_over_two_kib_is_refused() {
        let padded = body("[]");
        let mut over = padded.clone();
        over.push_str(&" ".repeat(BODY_BYTES_MAX + 1 - padded.len()));
        assert_eq!(over.len(), BODY_BYTES_MAX + 1);
        assert_eq!(post(over).await, StatusCode::BAD_REQUEST);
        let mut at = padded.clone();
        at.push_str(&" ".repeat(BODY_BYTES_MAX - padded.len()));
        assert_eq!(post(at).await, StatusCode::NO_CONTENT, "2 KiB exactly");
    }

    #[test]
    fn the_tally_sums_per_key_and_schedules_one_flush_a_window() {
        let tally = RegionTally::default();
        assert!(
            tally.add("1.4.0", "DEVICE_CLASS_TERMINAL", &[(MENU, 2)]),
            "the first schedules"
        );
        assert!(
            !tally.add("1.4.0", "DEVICE_CLASS_TERMINAL", &[(MENU, 3)]),
            "one pending"
        );
        assert!(!tally.add("1.4.0", "DEVICE_CLASS_TABLET", &[(MENU, 1)]));
        let lines = tally.drain();
        assert_eq!(
            lines,
            vec![
                Line::Key {
                    component_id: MENU,
                    ui_version: "1.4.0".to_owned(),
                    device_class: "DEVICE_CLASS_TABLET",
                    error_count: 1,
                },
                Line::Key {
                    component_id: MENU,
                    ui_version: "1.4.0".to_owned(),
                    device_class: "DEVICE_CLASS_TERMINAL",
                    error_count: 5,
                },
            ]
        );
        assert!(tally.drain().is_empty(), "the window starts empty");
        assert!(
            !tally.add("1.4.0", "DEVICE_CLASS_TERMINAL", &[]),
            "nothing to flush"
        );
        assert!(
            tally.add("1.4.0", "DEVICE_CLASS_TERMINAL", &[(MENU, 1)]),
            "and schedules again"
        );
    }

    #[test]
    fn past_thirty_two_keys_a_report_adds_to_the_overflow() {
        let tally = RegionTally::default();
        let versions: Vec<String> = (0..=KEYS_MAX).map(|n| format!("1.{n}.0")).collect();
        for version in &versions {
            tally.add(version, "DEVICE_CLASS_TERMINAL", &[(MENU, 2)]);
        }
        tally.add(&versions[0], "DEVICE_CLASS_TERMINAL", &[(MENU, 1)]);
        tally.add(&versions[KEYS_MAX], "DEVICE_CLASS_TERMINAL", &[(BILL, 5)]);
        let lines = tally.drain();
        assert_eq!(lines.len(), KEYS_MAX + 1, "32 keys and the overflow");
        assert_eq!(lines.last(), Some(&Line::Overflow { error_count: 7 }));
        assert!(
            lines.iter().any(|line| matches!(
                line,
                Line::Key { ui_version, error_count: 3, .. } if *ui_version == versions[0]
            )),
            "a key already held still sums"
        );
    }

    /// A writer the test reads back.
    #[derive(Clone, Default)]
    struct Said(Arc<Mutex<Vec<u8>>>);

    impl Write for Said {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("the log").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_flush_writes_one_info_line_per_key_and_nothing_else() {
        let tally = RegionTally::default();
        tally.add("1.4.0", "DEVICE_CLASS_TERMINAL", &[(MENU, 2), (BILL, 1)]);
        let said = Said::default();
        let writer = said.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || tally.flush());
        let text = String::from_utf8_lossy(&said.0.lock().expect("the log")).into_owned();
        assert_eq!(text.matches(" INFO ").count(), 2, "{text}");
        assert!(text.contains("component_id=\"menu_buttons\""), "{text}");
        assert!(text.contains("error_count=2"), "{text}");
        assert!(
            !text.contains("device_id"),
            "never the caller's device: {text}"
        );
    }
}
