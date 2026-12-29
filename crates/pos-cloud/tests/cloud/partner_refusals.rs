// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a partner reads of an order its store refused, or was not handed in time (ADR-0377).

use axum::http::StatusCode;
use pos_cloud::auth::apikey::Scope;
use pos_cloud::orders::orders_router;
use pos_cloud::relay::{OrderRelay, OrderStatus, StoreOutcome};
use pos_cloud::wake::SharedWake;
use pos_fakes::vendors::known_menu_item;
use tower::ServiceExt;

use crate::fake_order_queue::FakeOrderQueue;
use crate::{
    EmptyConfigTrees, FakeDirectory, FakeKeys, clock, generous_intake_limit, get, issue_key,
    json_body, order_body, order_store, post_json_bearer, tenant,
};

/// ADR-0377 decisions 6 and 7: a partner reads a refusal, and which one, and gets the same answer when it
/// sends the reference again. An order still waiting stays a `404`.
#[tokio::test(start_paused = true)]
async fn a_partner_reads_why_its_order_was_refused() {
    let keys = FakeKeys::default();
    let place = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let queue = FakeOrderQueue::new();
    let (known, _price) = known_menu_item();
    let directory = FakeDirectory {
        owner: Some(tenant()),
    };
    let app = orders_router(
        OrderRelay::new(
            directory.clone(),
            EmptyConfigTrees,
            queue.clone(),
            clock(),
            SharedWake::new(),
        ),
        keys.clone(),
        clock(),
        directory,
        generous_intake_limit(),
    );
    let store = order_store();
    let read = |reference: &'static str| {
        let uri = format!(
            "/v1/orders?store_id={store}&sales_channel=SALES_CHANNEL_API&external_reference={reference}"
        );
        app.clone().oneshot(get(&uri, Some(&place)))
    };
    let send = |reference: &'static str| {
        app.clone().oneshot(post_json_bearer(
            "/v1/orders",
            &order_body(reference, known, None),
            &place,
        ))
    };
    for (reference, status, reason) in [
        ("late-1", "expired", "ORDER_EXPIRED"),
        ("shut-1", "failed_precondition", "ORDER_REFUSED"),
    ] {
        let first = send(reference).await.expect("route the order");
        assert_eq!(first.status(), StatusCode::SERVICE_UNAVAILABLE);
        let waiting = read(reference).await.expect("route the read");
        assert_eq!(waiting.status(), StatusCode::NOT_FOUND);
        queue
            .entries
            .lock()
            .expect("queue lock")
            .last_mut()
            .expect("queued")
            .status = OrderStatus::Reported(StoreOutcome::Rejected {
            status: status.to_owned(),
            message: "no".to_owned(),
        });
        for answer in [
            read(reference).await.expect("route the read"),
            send(reference).await.expect("route the repeat"),
        ] {
            assert_eq!(answer.status(), StatusCode::CONFLICT, "{reference}");
            let error = json_body(answer).await["error"].take();
            assert_eq!(error["details"][0]["reason"], reason);
        }
    }
}
