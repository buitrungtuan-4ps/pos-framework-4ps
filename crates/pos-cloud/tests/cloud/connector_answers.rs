// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a delivery vendor is told through the cloud: a store's answers, each refusal until the vendor
//! takes it, and the run each one leaves (ADR-0083).

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::connectors::answer::DeliveryOrders;
use pos_cloud::connectors::demo::{DemoConnector, SIGNATURE_HEADER, sign};
use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::connectors::{
    ANSWERS, CONNECTION, FakeRecipients, SECRET, app, app_recording, body, connection,
    connection_answered_at, key, signed, store_scope, webhook,
};
use crate::integrations::FakeConnections;
use crate::{FakeKeys, FakeOrderQueue, clock, issue_store_key, order_store, tenant};

/// A vendor endpoint that records what it is sent and answers `status`.
struct Vendor {
    sent: Mutex<Vec<pos_cloud::gateway::call::OutboundRequest>>,
    status: u16,
}

impl pos_cloud::gateway::call::GatewayTransport for Vendor {
    async fn send(
        &self,
        request: &pos_cloud::gateway::call::OutboundRequest,
    ) -> Result<pos_cloud::gateway::call::TargetAnswer, String> {
        self.sent
            .lock()
            .expect("lock")
            .push(pos_cloud::gateway::call::OutboundRequest {
                method: request.method,
                url: request.url.clone(),
                headers: request.headers.clone(),
                body: request.body.clone(),
            });
        Ok(pos_cloud::gateway::call::TargetAnswer {
            status: self.status,
            body: Vec::new(),
        })
    }
}

/// ADR-0215 decision 4: a store answers its vendor through the cloud. The answer reaches the
/// connection's `answer_url` signed as the vendor's webhooks are, under the vendor's own reference,
/// with the same idempotency key on a retry; a malformed answer, a vendor that is not this store's
/// and a key without `relay_orders` are refused before anything is sent.
#[tokio::test]
async fn a_store_answers_its_delivery_vendor_through_the_cloud() {
    use pos_cloud::connectors::answer::delivery_answer_router;
    use pos_cloud::integration_runs::IntegrationRuns;

    let connections = FakeConnections::default();
    connection(
        &connections,
        CONNECTION,
        "delivery.demo",
        store_scope(),
        true,
    )
    .await;
    let keys = FakeKeys::default();
    let relay = issue_store_key(
        &keys,
        tenant(),
        order_store(),
        &[pos_cloud::auth::apikey::Scope::RelayOrders],
    );
    let other = issue_store_key(&keys, tenant(), order_store(), &[]);
    let vendor = Arc::new(Vendor {
        sent: Mutex::new(Vec::new()),
        status: 200,
    });
    let runs = Arc::new(pos_cloud::integration_runs::MemoryIntegrationRuns::default());
    let app = delivery_answer_router(
        (connections, FakeOrders),
        keys,
        clock(),
        Arc::clone(&vendor),
        vec![Arc::new(DemoConnector)],
        (
            Some(crate::sealing_keys::file_keys("connectors", &key())),
            Arc::clone(&runs) as Arc<dyn IntegrationRuns>,
        ),
    );
    let uri = format!("/sync/stores/{}/delivery/answers", order_store());
    let accept = serde_json::json!({ "vendor_id": CONNECTION,
        "external_reference": format!("{CONNECTION}:D-1001"), "answer": "DELIVERY_ANSWER_ACCEPT", "prep_minutes": 15 });
    for _ in 0..2 {
        let answered = app
            .clone()
            .oneshot(crate::post_json_bearer(&uri, &accept, &relay))
            .await
            .expect("answers");
        assert_eq!(answered.status(), StatusCode::NO_CONTENT);
    }
    let sent = std::mem::take(&mut *vendor.sent.lock().expect("lock"));
    assert_eq!(sent.len(), 2);
    let first = sent.first().expect("sent");
    assert_eq!(first.url, "https://vendor.example/answers");
    let body = first.body.clone().expect("a body");
    let read: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(read["order_ref"], "D-1001", "the vendor's own reference");
    assert_eq!(read["answer"], "accept");
    let header = |request: &pos_cloud::gateway::call::OutboundRequest, name: &str| {
        request
            .headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(header(first, SIGNATURE_HEADER), sign(&body, SECRET));
    assert_eq!(
        header(first, "Idempotency-Key"),
        header(sent.get(1).expect("retried"), "Idempotency-Key")
    );

    for (request, token, status) in [
        (
            serde_json::json!({ "vendor_id": CONNECTION, "external_reference": "x", "answer": "DELIVERY_ANSWER_REJECT" }),
            &relay,
            StatusCode::BAD_REQUEST,
        ),
        (
            serde_json::json!({ "vendor_id": CONNECTION, "answer": "DELIVERY_ANSWER_READY" }),
            &relay,
            StatusCode::BAD_REQUEST,
        ),
        (
            serde_json::json!({ "vendor_id": Ulid::from_u128(9).to_string(), "external_reference": "x", "answer": "DELIVERY_ANSWER_READY" }),
            &relay,
            StatusCode::NOT_FOUND,
        ),
        (accept.clone(), &other, StatusCode::FORBIDDEN),
    ] {
        let answered = app
            .clone()
            .oneshot(crate::post_json_bearer(&uri, &request, token))
            .await
            .expect("answers");
        assert_eq!(answered.status(), status, "{request}");
    }
    assert!(
        vendor.sent.lock().expect("lock").is_empty(),
        "nothing refused was sent"
    );
    answers_are_runs(&runs).await;

    answers_by_order_id(app, &uri, &relay, &vendor).await;
}

/// Each answer sent is a run of its connection (ADR-0270), tokens and a time only; nothing
/// refused before sending is one.
async fn answers_are_runs(runs: &pos_cloud::integration_runs::MemoryIntegrationRuns) {
    use pos_cloud::integration_runs::{IntegrationRuns, RunKind, RunOutcome};
    let kept = runs.list(tenant()).await.expect("lists");
    assert_eq!(kept.len(), 2, "got {kept:?}");
    assert!(kept.iter().all(|run| run.connection_id == CONNECTION
        && run.kind == RunKind::AnswerOut
        && run.outcome == RunOutcome::Ok
        && run.reason.is_none()));
}

/// A store that names the order by the id it gave it: the cloud finds the vendor's reference from
/// the acceptance the store reported, and refuses an order it reported none of.
async fn answers_by_order_id(app: axum::Router, uri: &str, relay: &str, vendor: &Vendor) {
    let by_order = |order_id: Ulid| {
        serde_json::json!({ "vendor_id": CONNECTION, "order_id": order_id.to_string(),
            "answer": "DELIVERY_ANSWER_REJECT", "reason_code_id": Ulid::from_u128(3).to_string() })
    };
    let answered = app
        .clone()
        .oneshot(crate::post_json_bearer(uri, &by_order(TAKEN_ORDER), relay))
        .await
        .expect("answers");
    assert_eq!(answered.status(), StatusCode::NO_CONTENT);
    let sent = std::mem::take(&mut *vendor.sent.lock().expect("lock"));
    let read: serde_json::Value =
        serde_json::from_slice(&sent[0].body.clone().expect("a body")).expect("json");
    assert_eq!(read["order_ref"], "D-1001");
    assert_eq!(read["answer"], "reject");
    let unknown = app
        .oneshot(crate::post_json_bearer(
            uri,
            &by_order(Ulid::from_u128(77)),
            relay,
        ))
        .await
        .expect("answers");
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
}

/// The one order the fake store took, as the id it gave it.
const TAKEN_ORDER: Ulid = Ulid::from_u128(0x0D1);

/// The orders a store took: [`TAKEN_ORDER`] at this connection's `D-1001`, for [`order_store`].
#[derive(Clone)]
struct FakeOrders;

impl DeliveryOrders for FakeOrders {
    async fn reference_of(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        order_id: pos_proto::ids::OrderId,
    ) -> Result<Option<String>, PortError> {
        Ok((tenant_id == tenant()
            && store_id == order_store()
            && order_id.as_ulid() == TAKEN_ORDER)
            .then(|| format!("{CONNECTION}:D-1001")))
    }
}

/// The refusals of ADR-0377 decision 4 still due, and the orders whose vendor has been told since.
#[derive(Default)]
struct Due {
    rows: Vec<store_postgres::RefusalDueRow>,
    told: Mutex<Vec<String>>,
}

impl pos_cloud::order_refusals::RefusalsDue for Due {
    async fn due(
        &self,
        _within: core::time::Duration,
        _limit: u32,
    ) -> Result<Vec<store_postgres::RefusalDueRow>, String> {
        let told = self.told.lock().expect("lock");
        let left = |row: &&store_postgres::RefusalDueRow| !told.contains(&row.queued_id);
        Ok(self.rows.iter().filter(left).cloned().collect())
    }

    async fn told(&self, _tenant_id: &str, queued_id: &str) -> Result<(), String> {
        self.told.lock().expect("lock").push(queued_id.to_owned());
        Ok(())
    }
}

/// ADR-0377 decisions 4 and 5: the cloud itself tells a vendor of a refusal, under the vendor's own
/// reference and with the framework's word for why. A vendor that does not take it is asked again with
/// the same idempotency key, one that has is not, and an order of no vendor of the store's stays due.
#[tokio::test]
async fn the_cloud_tells_a_vendor_of_each_refusal_until_it_is_taken() {
    use pos_cloud::connectors::answer::VendorCalls;
    use pos_cloud::order_refusals::tell_all;

    let connections = FakeConnections::default();
    connection(
        &connections,
        CONNECTION,
        "delivery.demo",
        store_scope(),
        true,
    )
    .await;
    let row = |queued: &str, vendor: &str, expired| store_postgres::RefusalDueRow {
        tenant_id: tenant().to_string(),
        store_id: order_store().to_string(),
        vendor_id: vendor.to_owned(),
        external_reference: format!("{vendor}:{queued}"),
        queued_id: queued.to_owned(),
        expired,
        age_secs: 0,
    };
    let due = Due {
        rows: vec![
            row("D-1", CONNECTION, true),
            row("D-2", CONNECTION, false),
            row("D-3", &Ulid::from_u128(9).to_string(), true),
        ],
        ..Due::default()
    };
    let pass = async |status: u16| {
        let vendor = Arc::new(Vendor {
            sent: Mutex::new(Vec::new()),
            status,
        });
        let calls = VendorCalls::new(
            connections.clone(),
            clock(),
            Arc::clone(&vendor),
            vec![Arc::new(DemoConnector)],
            (
                Some(crate::sealing_keys::file_keys("connectors", &key())),
                Arc::new(pos_cloud::integration_runs::MemoryIntegrationRuns::default()),
            ),
        );
        let told = tell_all(&due, &calls).await.expect("the queue is read");
        let sent = std::mem::take(&mut *vendor.sent.lock().expect("lock"));
        let mut sent: Vec<_> = sent
            .into_iter()
            .map(|request| {
                let body = request.body.expect("a body");
                let body: serde_json::Value = serde_json::from_slice(&body).expect("json");
                let key = request
                    .headers
                    .into_iter()
                    .find(|(name, _)| name == "Idempotency-Key");
                (body["order_ref"].to_string(), body, key)
            })
            .collect();
        sent.sort_by(|one, other| one.0.cmp(&other.0));
        (told, sent)
    };

    let (told, first) = pass(503).await;
    assert_eq!((told.told, told.untold), (0, 3));
    let said: Vec<_> = first
        .iter()
        .map(|(_, body, _)| (&body["order_ref"], &body["answer"], &body["reason"]))
        .collect();
    let expected =
        serde_json::json!(["D-1", "D-2", "reject", "STORE_UNAVAILABLE", "STORE_REFUSED"]);
    assert_eq!(
        said,
        [
            (&expected[0], &expected[2], &expected[3]),
            (&expected[1], &expected[2], &expected[4]),
        ]
    );
    let (told, again) = pass(200).await;
    assert_eq!((told.told, told.untold), (2, 1));
    assert_eq!(again, first, "the same calls, idempotency keys included");
    let (told, sent) = pass(200).await;
    assert_eq!((told.told, told.untold, sent.len()), (0, 1, 0));
}

/// The demo vendor, if it took no answers.
struct TakesNoAnswers;

impl pos_cloud::connectors::OrderConnector for TakesNoAnswers {
    fn provider_id(&self) -> &'static str {
        DemoConnector.provider_id()
    }

    fn verify(
        &self,
        headers: &axum::http::HeaderMap,
        body: &[u8],
        secret: &str,
        now: pos_proto::Timestamp,
    ) -> bool {
        DemoConnector.verify(headers, body, secret, now)
    }

    fn read(&self, body: &[u8]) -> Result<pos_cloud::connectors::VendorOrder, &'static str> {
        DemoConnector.read(body)
    }

    fn answer(
        &self,
        _reference: &str,
        _answer: &pos_cloud::connectors::answer::DeliveryAnswer,
        _secret: &str,
    ) -> Option<pos_cloud::connectors::answer::AnswerCall> {
        None
    }
}

/// ADR-0377 decision 4: a vendor that cannot be told, for its connection has no answer address or its
/// connector takes no answers, is done with at once, so no alert counts it. One whose connection was
/// switched off since stays due.
#[tokio::test]
async fn a_vendor_that_cannot_be_told_is_not_due_an_answer() {
    use pos_cloud::connectors::answer::VendorCalls;
    use pos_cloud::order_refusals::tell_all;

    const NO_ADDRESS: &str = "01J0000000000000000000CNN5";
    const OFF: &str = "01J0000000000000000000CNN6";
    let connections = FakeConnections::default();
    for (id, enabled, address) in [
        (CONNECTION, true, Some(ANSWERS)),
        (NO_ADDRESS, true, None),
        (OFF, false, Some(ANSWERS)),
    ] {
        connection_answered_at(
            &connections,
            id,
            "delivery.demo",
            store_scope(),
            enabled,
            address,
        )
        .await;
    }
    let row = |vendor: &str| store_postgres::RefusalDueRow {
        tenant_id: tenant().to_string(),
        store_id: order_store().to_string(),
        vendor_id: vendor.to_owned(),
        external_reference: format!("{vendor}:D-1"),
        queued_id: vendor.to_owned(),
        expired: true,
        age_secs: 0,
    };
    let due = Due {
        rows: vec![row(CONNECTION), row(NO_ADDRESS), row(OFF)],
        ..Due::default()
    };
    let vendor = Arc::new(Vendor {
        sent: Mutex::new(Vec::new()),
        status: 200,
    });
    let calls = VendorCalls::new(
        connections,
        clock(),
        Arc::clone(&vendor),
        vec![Arc::new(TakesNoAnswers)],
        (
            Some(crate::sealing_keys::file_keys("connectors", &key())),
            Arc::new(pos_cloud::integration_runs::MemoryIntegrationRuns::default()),
        ),
    );
    let pass = tell_all(&due, &calls).await.expect("the queue is read");
    assert_eq!((pass.told, pass.untold, pass.no_answers), (0, 1, 2));
    let mut done = due.told.lock().expect("lock").clone();
    done.sort();
    assert_eq!(done, [CONNECTION, NO_ADDRESS]);
    assert!(vendor.sent.lock().expect("lock").is_empty());
}

/// ADR-0377 decision 4: a webhook answered with the store server's refusal has told its vendor, so
/// nobody calls it. A partner's refusal has no vendor to tell.
#[tokio::test(start_paused = true)]
async fn a_webhook_answered_with_a_refusal_has_told_its_vendor() {
    let connections = FakeConnections::default();
    connection(
        &connections,
        CONNECTION,
        "delivery.demo",
        store_scope(),
        true,
    )
    .await;
    let queue = FakeOrderQueue::new();
    let app = app(connections, queue.clone(), FakeKeys::default());
    let send = async || {
        app.clone()
            .oneshot(signed(tenant(), CONNECTION, body("D-1001", "PIZZA-M")))
            .await
            .expect("route the webhook")
            .status()
    };
    assert_eq!(send().await, StatusCode::SERVICE_UNAVAILABLE);
    assert!(queue.told.lock().expect("lock").is_empty());
    let queued_id = {
        let mut entries = queue.entries.lock().expect("lock");
        entries[0].status =
            pos_cloud::relay::OrderStatus::Reported(pos_cloud::relay::StoreOutcome::Rejected {
                status: "expired".to_owned(),
                message: String::new(),
            });
        entries[0].queued_id
    };
    assert_eq!(send().await, StatusCode::CONFLICT);
    assert_eq!(*queue.told.lock().expect("lock"), [queued_id]);
}

/// Each webhook a connection receives is kept as one of its runs, so the console can say it works
/// or why it does not (ADR-0270): a bad signature is an error with its reason, a verified, mapped
/// order is OK whether or not the store is reachable right now.
/// Nothing of the body is kept.
#[tokio::test(start_paused = true)]
async fn each_webhook_is_kept_as_a_run_of_its_connection() {
    use pos_cloud::integration_runs::{IntegrationRuns, RunKind, RunOutcome, RunReason};

    let connections = FakeConnections::default();
    connection(
        &connections,
        CONNECTION,
        "delivery.demo",
        store_scope(),
        true,
    )
    .await;
    let runs = Arc::new(pos_cloud::integration_runs::MemoryIntegrationRuns::default());
    let keys = FakeKeys::default();
    issue_store_key(
        &keys,
        tenant(),
        order_store(),
        &[pos_cloud::auth::apikey::Scope::RelayOrders],
    );
    let app = app_recording(
        connections,
        FakeOrderQueue::new(),
        keys,
        (FakeRecipients::default(), Arc::clone(&runs)),
    );
    let refused = app
        .clone()
        .oneshot(webhook(
            tenant(),
            CONNECTION,
            body("D-1001", "PIZZA-M"),
            "sha256=00",
        ))
        .await
        .expect("route");
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    let accepted = app
        .oneshot(signed(tenant(), CONNECTION, body("D-1001", "PIZZA-M")))
        .await
        .expect("route");
    // The store is silent, so the relay queues it (`503`): the connection still did its part.
    assert_eq!(accepted.status(), StatusCode::SERVICE_UNAVAILABLE);

    let kept = runs.list(tenant()).await.expect("lists");
    assert_eq!(kept.len(), 2, "got {kept:?}");
    assert!(
        kept.iter()
            .all(|run| run.connection_id == CONNECTION && run.kind == RunKind::WebhookIn)
    );
    assert!(kept.iter().any(|run| run.outcome == RunOutcome::Ok));
    assert!(
        kept.iter()
            .any(|run| run.reason == Some(RunReason::BadSignature)),
        "got {kept:?}"
    );
}

/// ADR-0270: a vendor that refuses an answer leaves an `ERROR` run on its connection, with the
/// `INTEGRATION_REASON_VENDOR_REFUSED` token and nothing of what was sent or answered.
#[tokio::test]
async fn an_answer_the_vendor_refuses_is_an_error_run_of_its_connection() {
    use pos_cloud::connectors::answer::delivery_answer_router;
    use pos_cloud::integration_runs::{IntegrationRuns, RunKind, RunOutcome, RunReason};

    let connections = FakeConnections::default();
    connection(
        &connections,
        CONNECTION,
        "delivery.demo",
        store_scope(),
        true,
    )
    .await;
    let keys = FakeKeys::default();
    let relay = issue_store_key(
        &keys,
        tenant(),
        order_store(),
        &[pos_cloud::auth::apikey::Scope::RelayOrders],
    );
    let vendor = Arc::new(Vendor {
        sent: Mutex::new(Vec::new()),
        status: 500,
    });
    let runs = Arc::new(pos_cloud::integration_runs::MemoryIntegrationRuns::default());
    let app = delivery_answer_router(
        (connections, FakeOrders),
        keys,
        clock(),
        Arc::clone(&vendor),
        vec![Arc::new(DemoConnector)],
        (
            Some(crate::sealing_keys::file_keys("connectors", &key())),
            Arc::clone(&runs) as Arc<dyn IntegrationRuns>,
        ),
    );
    let uri = format!("/sync/stores/{}/delivery/answers", order_store());
    let ready = serde_json::json!({ "vendor_id": CONNECTION,
        "external_reference": format!("{CONNECTION}:D-1001"), "answer": "DELIVERY_ANSWER_READY" });
    let answered = app
        .oneshot(crate::post_json_bearer(&uri, &ready, &relay))
        .await
        .expect("answers");
    assert_eq!(answered.status(), StatusCode::SERVICE_UNAVAILABLE);
    let kept = runs.list(tenant()).await.expect("lists");
    assert_eq!(kept.len(), 1, "got {kept:?}");
    let run = kept.first().expect("a run");
    assert_eq!(run.kind, RunKind::AnswerOut);
    assert_eq!(run.outcome, RunOutcome::Error);
    assert_eq!(run.reason, Some(RunReason::VendorRefused));
    let text = serde_json::to_string(run).expect("serialises");
    assert!(
        !text.contains("D-1001"),
        "no reference or body is kept: {text}"
    );
}
