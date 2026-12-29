// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /v1/qr/order_status` and its stream (ADR-0317): a guest with a signed table token follows
//! the order they sent, from the relay's row and what staff did with it, on a bounded stream.

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use http_body_util::BodyExt;
use pos_cloud::Cloud;
use pos_cloud::guest_progress::{MemoryProgress, ProgressObserver};
use pos_cloud::qr::{TableTokenSecret, mint_table_token};
use pos_cloud::qr_http::status::RelayLookup;
use pos_cloud::qr_http::{GuestServices, qr_router_serving};
use pos_cloud::relay::{AcceptanceRecord, MoneyPayload, OrderRelay, OrderStatus, StoreOutcome};
use pos_cloud::wake::SharedWake;
use pos_contract_tests::fixtures;
use pos_fakes::{FakeIntake, FakeStore};
use pos_ports::dynamic::BoxFuture;
use pos_proto::SalesChannel;
use pos_proto::events::{SalesOrderOpened, SalesOrderRejectedByStaff};
use pos_proto::ids::{OrderId, ReasonCodeId, StoreId, TenantId};
use pos_proto::wire_enum::Open;
use tower::ServiceExt;

use crate::{
    FakeConfigTrees, FakeDirectory, FakeOrderQueue, NOW_MS, clock, get, json_body, order_store,
    qr_table, seed_versions, tenant,
};

const ORDER: &str = "01J00000000000000000000RD1";
const REASON: &str = "01J0000000000000000000RSN1";

/// The relay's row for one reference, set by the test.
#[derive(Debug, Default)]
struct ScriptedRelay {
    row: Mutex<Option<OrderStatus>>,
    asked: Mutex<Vec<String>>,
}

impl ScriptedRelay {
    fn set(&self, row: OrderStatus) {
        if let Ok(mut held) = self.row.lock() {
            *held = Some(row);
        }
    }
}

impl RelayLookup for ScriptedRelay {
    fn outcome<'a>(
        &'a self,
        _tenant: TenantId,
        _store: StoreId,
        external_reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OrderStatus>, String>> {
        if let Ok(mut asked) = self.asked.lock() {
            asked.push(external_reference.to_owned());
        }
        let row = self.row.lock().map(|row| row.clone()).unwrap_or_default();
        Box::pin(async move { Ok(row) })
    }
}

fn accepted() -> OrderStatus {
    OrderStatus::Reported(StoreOutcome::Accepted(AcceptanceRecord {
        order_id: ORDER.to_owned(),
        created: true,
        queue_number: None,
        total: MoneyPayload {
            currency_code: "VND".to_owned(),
            amount_minor: 150_000,
        },
        repriced: false,
        awaiting_staff_confirmation: true,
    }))
}

/// A store with QR ordering on, a one-second status read, at most one stream, and a reason list
/// whose refusal reason has a Vietnamese name.
fn trees() -> FakeConfigTrees {
    let trees = FakeConfigTrees::default();
    seed_versions(
        &trees,
        tenant(),
        order_store(),
        &[(
            NOW_MS,
            serde_json::json!({
                "qr_ordering_enabled": true,
                "qr": { "status_poll_secs": 1, "status_streams_per_store": 1 },
                "locale": { "display_language": "en" },
                "reason_codes": { "codes": [{
                    "id": REASON,
                    "code": "KITCHEN_CLOSED",
                    "display_name": "Kitchen closed",
                    "display_name_translations": { "vi": "Bếp đã đóng" },
                    "applies_to": ["REASON_ACTION_REJECT_ORDER"],
                    "active": true
                }] }
            }),
        )],
    );
    trees
}

struct Guest {
    router: axum::Router,
    relay: Arc<ScriptedRelay>,
    cloud: Cloud<FakeStore>,
    token: String,
}

fn guest() -> Guest {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let relay = Arc::new(ScriptedRelay::default());
    let progress = Arc::new(MemoryProgress::new());
    let cloud = Cloud::new(FakeStore::new())
        .with_observer(Arc::new(ProgressObserver::new(Arc::clone(&progress))));
    let router = qr_router_serving(
        secret,
        None,
        FakeIntake::new(),
        trees(),
        clock(),
        GuestServices {
            relay: relay.clone(),
            progress,
            ..GuestServices::default()
        },
    );
    Guest {
        router,
        relay,
        cloud,
        token,
    }
}

/// A read of the order's status in `lang` with the guest's token in the `pos-table-token` header.
fn read_status(guest: &Guest, lang: &str) -> axum::http::Request<axum::body::Body> {
    axum::http::Request::builder()
        .uri(format!(
            "/v1/qr/order_status?reference=basket-1&lang={lang}"
        ))
        .header("pos-table-token", &guest.token)
        .body(axum::body::Body::empty())
        .expect("build the request")
}

async fn status(guest: &Guest, lang: &str) -> (StatusCode, serde_json::Value) {
    let response = guest
        .router
        .clone()
        .oneshot(read_status(guest, lang))
        .await
        .expect("route the status read");
    let code = response.status();
    (code, json_body(response).await)
}

fn event<P>(
    seed: u32,
    payload: &P,
) -> pos_proto::envelope::EventEnvelope<pos_proto::envelope::RawPayload>
where
    P: pos_proto::envelope::EventPayload + serde::Serialize,
{
    let mut event = fixtures::envelope(order_store(), seed, payload);
    event.tenant_id = tenant();
    event
}

fn opened() -> SalesOrderOpened {
    SalesOrderOpened {
        order_id: ORDER.parse::<OrderId>().expect("an id"),
        channel: Open::from_known(SalesChannel::Qr),
        table_id: Some(qr_table()),
        guest_count: None,
        package_version_id: None,
        vendor_id: None,
        subject_id: None,
        tab_number: None,
        opened_by_action_id: None,
        order_type: None,
        sale_source: None,
    }
}

#[tokio::test]
async fn a_guest_reads_the_stage_of_the_order_they_sent_and_why_it_was_refused() {
    let guest = guest();
    assert_eq!(
        status(&guest, "en").await.0,
        StatusCode::NOT_FOUND,
        "nothing sent yet"
    );
    guest.relay.set(OrderStatus::Pending);
    let (code, body) = status(&guest, "en").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["stage"], "GUEST_ORDER_STAGE_RECEIVED", "{body}");
    assert_eq!(body["poll_secs"], 1);
    // The relay is asked for the token's table's reference, never another table's.
    let asked = guest
        .relay
        .asked
        .lock()
        .map(|asked| asked.clone())
        .unwrap_or_default();
    assert_eq!(
        asked.last().map(String::as_str),
        Some(&*format!("{}:basket-1", qr_table()))
    );

    guest.relay.set(accepted());
    assert_eq!(
        status(&guest, "en").await.1["stage"],
        "GUEST_ORDER_STAGE_RECEIVED",
        "awaiting staff"
    );
    let reason: ReasonCodeId = REASON.parse().expect("an id");
    guest
        .cloud
        .ingest(&[
            event(1, &opened()),
            event(
                2,
                &SalesOrderRejectedByStaff {
                    order_id: ORDER.parse().expect("an id"),
                    reason_code_id: reason,
                },
            ),
        ])
        .await
        .expect("ingest");
    let (_, body) = status(&guest, "vi").await;
    assert_eq!(body["stage"], "GUEST_ORDER_STAGE_REFUSED", "{body}");
    assert_eq!(body["reason"], "Bếp đã đóng");
    assert_eq!(body["ended"], true);

    guest
        .relay
        .set(OrderStatus::Reported(StoreOutcome::Rejected {
            status: "failed_precondition".to_owned(),
            message: "an item is not available".to_owned(),
        }));
    let (_, body) = status(&guest, "en").await;
    assert_eq!(body["refusal"], "FAILED_PRECONDITION", "{body}");
    assert!(body.get("reason").is_none(), "{body}");
}

/// The stream sends the stage now and at its change, ends at a final stage, and a second stream for
/// the store past its bound of one is refused with when to read instead.
#[tokio::test]
async fn the_stream_sends_each_change_and_is_bounded_per_store() {
    let guest = guest();
    guest.relay.set(accepted());
    let uri = format!(
        "/v1/qr/order_status/stream?table_token={}&reference=basket-1&lang=en",
        guest.token
    );
    let response = guest
        .router
        .clone()
        .oneshot(get(&uri, None))
        .await
        .expect("route the stream");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let mut body = response.into_body();
    let first = next_event(&mut body).await;
    assert!(first.contains("GUEST_ORDER_STAGE_RECEIVED"), "{first}");

    let busy = guest
        .router
        .clone()
        .oneshot(get(&uri, None))
        .await
        .expect("route the stream");
    assert_eq!(busy.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(json_body(busy).await["retry_secs"], 1);

    guest
        .cloud
        .ingest(&[
            event(1, &opened()),
            event(
                2,
                &SalesOrderRejectedByStaff {
                    order_id: ORDER.parse().expect("an id"),
                    reason_code_id: REASON.parse().expect("an id"),
                },
            ),
        ])
        .await
        .expect("ingest");
    let mut changed = next_event(&mut body).await;
    while changed.starts_with(':') {
        changed = next_event(&mut body).await;
    }
    assert!(changed.contains("GUEST_ORDER_STAGE_REFUSED"), "{changed}");
    assert!(
        body.frame().await.is_none(),
        "a final stage ends the stream"
    );
}

/// The next frame of a stream, as text.
async fn next_event(body: &mut axum::body::Body) -> String {
    let frame = body.frame().await.expect("a frame").expect("no error");
    String::from_utf8(frame.into_data().expect("data").to_vec()).expect("text")
}

/// ADR-0324 decision 5: the status read takes the token in the `pos-table-token` header, as the
/// menu does, never from its address, and says its answer varies on it.
#[tokio::test]
async fn the_status_read_takes_the_token_in_its_header() {
    let guest = guest();
    guest.relay.set(OrderStatus::Pending);
    let response = guest
        .router
        .clone()
        .oneshot(read_status(&guest, "en"))
        .await
        .expect("route the status read");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["vary"], "pos-table-token");
    let response = guest
        .router
        .clone()
        .oneshot(get(
            &format!(
                "/v1/qr/order_status?table_token={}&reference=basket-1",
                guest.token
            ),
            None,
        ))
        .await
        .expect("route the status read");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

/// ADR-0348 decision 5: an order its store was never handed reads as the store being away, not as a
/// refusal of what the guest chose.
#[tokio::test]
async fn an_expired_order_tells_the_guest_the_store_is_away() {
    let guest = guest();
    guest
        .relay
        .set(OrderStatus::Reported(StoreOutcome::Rejected {
            status: "expired".to_owned(),
            message: String::new(),
        }));
    let (_, body) = status(&guest, "en").await;
    assert_eq!(body["stage"], "GUEST_ORDER_STAGE_REFUSED", "{body}");
    assert_eq!(body["refusal"], "UNAVAILABLE", "{body}");
    assert_eq!(body["ended"], true);
}

/// ADR-0348 decision 2 and ADR-0377 decision 1: an order is queued with an expiry, the store's or the
/// default, and a guest's has its own setting.
#[tokio::test(start_paused = true)]
async fn an_order_is_queued_with_the_expiry_of_its_channel() {
    use pos_ports::OrderIn as _;
    use pos_proto::ClockSource as _;

    let trees = |secs: u32| {
        let trees = FakeConfigTrees::default();
        let document = serde_json::json!({
            "qr": { "queued_order_expiry_secs": secs },
            "order_relay": { "queued_order_expiry_secs": secs + 1 },
        });
        seed_versions(&trees, tenant(), order_store(), &[(NOW_MS, document)]);
        trees
    };
    for (channel, secs, expected) in [
        (SalesChannel::Qr, 9, Some(60)),
        (SalesChannel::Qr, 300, Some(300)),
        (SalesChannel::Qr, 0, None),
        (SalesChannel::Delivery, 300, Some(301)),
        (SalesChannel::Delivery, 9, Some(600)),
    ] {
        let queue = FakeOrderQueue::new();
        let relay = OrderRelay::new(
            FakeDirectory {
                owner: Some(tenant()),
            },
            trees(secs),
            queue.clone(),
            clock(),
            SharedWake::new(),
        );
        let order = pos_ports::InboundOrder {
            external_reference: pos_ports::ExternalReference::parse("expiry-1")
                .expect("a reference"),
            sales_channel: Open::from_known(channel),
            store_id: order_store(),
            table_id: None,
            subject_id: None,
            vendor_id: None,
            lines: Vec::new(),
            placed_at: clock().now(),
        };
        let _unanswered = relay.submit(&order).await;
        let held = queue.entries.lock().expect("queue lock")[0].expires_after_secs;
        assert_eq!(held, expected, "{channel:?} {secs}");
    }
}
