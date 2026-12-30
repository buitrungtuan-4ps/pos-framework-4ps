// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Reconciliation (`/internal/reconcile`, `/sync/stores/{store_id}/reconcile`,
//! `/admin/reconcile`): the ids the cloud is missing, and the runs a diff recorded.

use std::collections::HashSet;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use pos_cloud::auth::apikey::Scope;
use pos_cloud::reconcile::{DayGap, HeldDay};
use pos_cloud::{Cloud, http};
use pos_contract_tests::fixtures;
use pos_fakes::FakeStore;
use pos_proto::BusinessDate;
use pos_proto::chain::{ChainHash, ChainLink};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{BrandId, EventId, StoreId, TenantId};
use pos_proto::ulid::Ulid;
use sha2::{Digest as _, Sha256};
use tower::ServiceExt;

use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakeReconcile, FakeRollups, FakeWebhooks, admin_cookie,
    app_all, clock, event_ulid, internal_secret, issue_store_key, json_body, post_internal,
    post_json, post_json_bearer, provisioned_admin, store_id, tenant,
};

/// The main router (for `/admin/login`) merged with the reconcile sub-router, one shared admin store.
fn reconcile_app(admin: FakeAdmin, store: FakeReconcile) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::reconcile_router(
        store,
        admin,
        clock(),
        Some(internal_secret()),
        FakeKeys::default(),
    ))
}

#[tokio::test]
async fn reconcile_returns_only_the_ids_the_cloud_is_missing() {
    // The cloud holds 1 and 3; the edge reports holding 1, 2, 3, 4 — so 2 and 4 must be re-pushed.
    let present: HashSet<EventId> = [1_u128, 3]
        .into_iter()
        .map(|n| EventId::new(Ulid::from_u128(n)))
        .collect();
    let store = FakeReconcile::with_present(present);
    let router = http::reconcile_router(
        store.clone(),
        provisioned_admin(),
        clock(),
        Some(internal_secret()),
        FakeKeys::default(),
    );
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store_id().as_ulid().to_string(),
        "event_ids": [event_ulid(1), event_ulid(2), event_ulid(3), event_ulid(4)],
    });
    let response = router
        .oneshot(post_internal("/internal/reconcile", &body))
        .await
        .expect("route the reconcile");
    assert_eq!(response.status(), StatusCode::OK);
    let missing = json_body(response).await["missing"]
        .as_array()
        .expect("a missing array")
        .iter()
        .map(|value| value.as_str().expect("a string").to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        missing,
        vec![event_ulid(2), event_ulid(4)],
        "only the ids the cloud lacks are returned, in the manifest's order"
    );
    // The diff also recorded a run: four ids offered, two missing.
    let recorded = store.recorded();
    assert_eq!(recorded.len(), 1, "one run was recorded for the diff");
    let (recorded_tenant, run) = &recorded[0];
    assert_eq!(*recorded_tenant, tenant());
    assert_eq!(run.store, store_id());
    assert_eq!(run.candidates_offered, 4);
    assert_eq!(run.missing_found, 2);
}

#[tokio::test]
async fn a_store_reconciles_over_sync_with_its_own_key() {
    // Production-readiness R3. ADR-0040 called reconciliation edge-initiated and put it on
    // `/internal/*` — which the shipped proxy denies to every off-box caller, and a store is one by
    // definition. The store's own door takes no shared secret: its tenant is the grant's and its
    // store is the path's, checked against the key's binding.
    let present: HashSet<EventId> = [1_u128, 3]
        .into_iter()
        .map(|n| EventId::new(Ulid::from_u128(n)))
        .collect();
    let store = FakeReconcile::with_present(present);
    let keys = FakeKeys::default();
    let router = http::reconcile_router(
        store.clone(),
        provisioned_admin(),
        clock(),
        Some(internal_secret()),
        keys.clone(),
    );
    let store_ulid = store_id().as_ulid().to_string();
    let uri = format!("/sync/stores/{store_ulid}/reconcile");
    let manifest = serde_json::json!({
        "event_ids": [event_ulid(1), event_ulid(2), event_ulid(3), event_ulid(4)],
    });

    // No bearer at all, and a key scoped to another store, are both closed.
    let anon = router
        .clone()
        .oneshot(post_json(&uri, &manifest))
        .await
        .expect("route");
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
    let elsewhere = issue_store_key(
        &keys,
        tenant(),
        StoreId::new(Ulid::from_u128(0x0000_E15E)),
        &[Scope::ReadConfig],
    );
    let wrong_store = router
        .clone()
        .oneshot(post_json_bearer(&uri, &manifest, &elsewhere))
        .await
        .expect("route");
    assert_eq!(
        wrong_store.status(),
        StatusCode::FORBIDDEN,
        "a key bound to another store cannot reconcile this one's log"
    );

    // This store's own key gets the same diff `/internal/reconcile` gives.
    let token = issue_store_key(&keys, tenant(), store_id(), &[Scope::ReadConfig]);
    let response = router
        .oneshot(post_json_bearer(&uri, &manifest, &token))
        .await
        .expect("route the reconcile");
    assert_eq!(response.status(), StatusCode::OK);
    let missing = json_body(response).await["missing"]
        .as_array()
        .expect("a missing array")
        .iter()
        .map(|value| value.as_str().expect("a string").to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        missing,
        vec![event_ulid(2), event_ulid(4)],
        "the same diff, through the door a store can actually reach"
    );
    let recorded = store.recorded();
    assert_eq!(
        recorded.len(),
        1,
        "and it records a run like the other door"
    );
    let (recorded_tenant, run) = &recorded[0];
    assert_eq!(
        *recorded_tenant,
        tenant(),
        "the tenant is the grant's, never a body's"
    );
    assert_eq!(run.store, store_id());
    assert_eq!(run.candidates_offered, 4);
    assert_eq!(run.missing_found, 2);
}

#[tokio::test]
async fn reconcile_rejects_a_malformed_id() {
    let store = FakeReconcile::default();
    let router = http::reconcile_router(
        store.clone(),
        provisioned_admin(),
        clock(),
        Some(internal_secret()),
        FakeKeys::default(),
    );
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store_id().as_ulid().to_string(),
        "event_ids": ["not-a-ulid"],
    });
    let response = router
        .oneshot(post_internal("/internal/reconcile", &body))
        .await
        .expect("route the reconcile");
    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "a manifest carrying a non-ULID id is rejected, not silently dropped"
    );
    assert!(
        store.recorded().is_empty(),
        "a rejected manifest records no run"
    );
}

#[tokio::test]
async fn reconcile_history_lists_the_runs_a_diff_recorded() {
    let store = FakeReconcile::with_present(HashSet::new());
    let router = reconcile_app(provisioned_admin(), store);
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let store_ulid = store_id().as_ulid().to_string();

    // Run a diff so there is a run to read back: two ids offered, both missing (empty cloud).
    let body = serde_json::json!({
        "tenant_id": tenant_ulid,
        "store_id": store_ulid,
        "event_ids": [event_ulid(7), event_ulid(9)],
    });
    let diff = router
        .clone()
        .oneshot(post_internal("/internal/reconcile", &body))
        .await
        .expect("route the reconcile");
    assert_eq!(diff.status(), StatusCode::OK);

    // The console read lists it.
    let listed = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/admin/reconcile?tenant_id={tenant_ulid}"))
                .header("cookie", &cookie)
                .body(Body::empty())
                .expect("build the request"),
        )
        .await
        .expect("route the history read");
    assert_eq!(listed.status(), StatusCode::OK);
    let runs = json_body(listed).await;
    let runs = runs.as_array().expect("a runs array");
    assert_eq!(runs.len(), 1, "the one recorded run is listed");
    assert_eq!(runs[0]["store_id"], store_ulid);
    assert_eq!(runs[0]["candidates_offered"], 2);
    assert_eq!(runs[0]["missing_found"], 2);
}

#[tokio::test]
async fn reconcile_history_needs_a_session() {
    let router = reconcile_app(provisioned_admin(), FakeReconcile::default());
    let tenant_ulid = tenant().as_ulid().to_string();
    let response = router
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/admin/reconcile?tenant_id={tenant_ulid}"))
                .body(Body::empty())
                .expect("build the request"),
        )
        .await
        .expect("route the history read");
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "the reconciliation history is behind a session"
    );
}

/// Three days of one store's chained log, two events a day, as its box commits them.
fn three_days() -> Vec<EventEnvelope<RawPayload>> {
    let mut previous = ChainHash::genesis();
    let mut events = fixtures::activations(store_id(), 1, 6);
    for (seq, event) in (1_u64..).zip(events.iter_mut()) {
        // A box does not know who owns it, so it stamps and hashes nobody (ADR-0101).
        event.tenant_id = TenantId::new(Ulid::NIL);
        event.brand_id = BrandId::new(Ulid::NIL);
        let day = u8::try_from(seq.div_ceil(2)).expect("small");
        event.business_date = BusinessDate::from_ymd(2026, 12, day).expect("a date");
        let link = ChainLink {
            seq,
            prev_hash: previous.clone(),
        };
        previous = event
            .chain_hash(&link, |bytes| Sha256::digest(bytes).into())
            .expect("hashes");
        event.chain = Some(link);
    }
    events
}

/// What the cloud holds of the days of `events`, whose last one a store's own total names.
fn held(events: &[EventEnvelope<RawPayload>]) -> Vec<HeldDay> {
    let mut days: Vec<HeldDay> = Vec::new();
    for event in events {
        match days.last_mut() {
            Some(day) if day.business_date == event.business_date => {
                day.events += 1;
                day.last_event = Some(event.clone());
            }
            _ => days.push(HeldDay {
                business_date: event.business_date,
                events: 1,
                last_event: Some(event.clone()),
            }),
        }
    }
    days
}

/// A store's totals, as it sends them.
fn totals(events: &[EventEnvelope<RawPayload>], resent: Option<u32>) -> serde_json::Value {
    let days: Vec<_> = held(events)
        .iter()
        .map(|day| {
            let last = day.last_event.as_ref().expect("a last event");
            let hash = last
                .chain_hash(last.chain.as_ref().expect("a link"), |bytes| {
                    Sha256::digest(bytes).into()
                })
                .expect("hashes");
            serde_json::json!({
                "business_date": day.business_date,
                "events": day.events,
                "last_event_id": last.event_id,
                "last_hash": hash.as_str(),
            })
        })
        .collect();
    serde_json::json!({ "days": days, "resent": resent })
}

fn days_uri() -> String {
    format!("/sync/stores/{}/reconcile/days", store_id())
}

/// A store's box with a key of its own, asking `store`.
async fn ask_days(store: &FakeReconcile, body: &serde_json::Value) -> (StatusCode, Vec<String>) {
    let keys = FakeKeys::default();
    let token = issue_store_key(&keys, tenant(), store_id(), &[Scope::ReadConfig]);
    let router = http::reconcile_router(
        store.clone(),
        provisioned_admin(),
        clock(),
        Some(internal_secret()),
        keys,
    );
    let response = router
        .oneshot(post_json_bearer(&days_uri(), body, &token))
        .await
        .expect("route the days");
    let status = response.status();
    let differing = json_body(response).await["differing"]
        .as_array()
        .map(|days| {
            days.iter()
                .map(|day| day.as_str().expect("a date").to_owned())
                .collect()
        })
        .unwrap_or_default();
    (status, differing)
}

/// ADR-0381: an equal log is told so; a day the cloud is short of is named, and kept for the alert only once
/// the store has sent again what it can; a later comparison that finds the day whole lets go of it.
#[tokio::test]
async fn a_stores_days_are_compared_and_a_day_still_short_is_kept() {
    let mut log = three_days();
    // The cloud stamps the owner on what it stores (ADR-0101), and still finds the store's own hash.
    let sent = totals(&log, None);
    for event in &mut log {
        event.tenant_id = tenant();
    }
    let store = FakeReconcile::default();
    let holds = |events: &[EventEnvelope<RawPayload>]| {
        *store.days.lock().expect("lock") = held(events);
    };
    let kept = || store.gaps.lock().expect("lock").clone();

    holds(&log);
    assert_eq!(ask_days(&store, &sent).await, (StatusCode::OK, vec![]));

    // It lost the first event of day 2. The last one of each day is still there, so only the count tells.
    let mut short = log.clone();
    short.remove(2);
    holds(&short);
    let day_2 = vec!["2026-12-02".to_owned()];
    assert_eq!(ask_days(&store, &sent).await.1, day_2);
    assert_eq!(kept(), [], "the store may still hold it");
    let mut again = sent.clone();
    again["resent"] = 4.into();
    assert_eq!(ask_days(&store, &again).await.1, day_2);
    let gap = DayGap {
        business_date: BusinessDate::from_ymd(2026, 12, 2).expect("a date"),
        store_events: 2,
        cloud_events: 1,
    };
    assert_eq!(kept(), [gap]);

    holds(&log);
    assert_eq!(ask_days(&store, &sent).await.1, Vec::<String>::new());
    assert_eq!(kept(), [], "the day is whole again");

    // The runs are in the history: six events compared, one missing in the second and the third, and in the
    // third what the store says it sent again.
    let runs: Vec<_> = store
        .recorded()
        .iter()
        .map(|(_, run)| (run.candidates_offered, run.missing_found, run.events_resent))
        .collect();
    assert_eq!(runs, [(6, 0, 0), (6, 1, 0), (6, 1, 4), (6, 0, 0)]);
}

/// The rest of ADR-0381 decisions 4 and 7: another last event is a difference whatever the count, more than
/// the store counted is one but no loss, and a day the cloud leaves out, archived, is not compared.
#[tokio::test]
async fn a_changed_end_is_a_gap_more_is_not_and_an_archived_day_is_left_out() {
    let log = three_days();
    let mut days = held(&log);
    days[0].events = 9;
    if let Some(last) = days[1].last_event.as_mut() {
        last.data = RawPayload::encode(&serde_json::json!({ "changed": true })).expect("a payload");
    }
    days.remove(2);
    let store = FakeReconcile::default();
    *store.days.lock().expect("lock") = days;
    let (status, differing) = ask_days(&store, &totals(&log, Some(0))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(differing, ["2026-12-02", "2026-12-01"], "newest first");
    let kept = store.gaps.lock().expect("lock").clone();
    let kept: Vec<_> = kept.iter().map(|gap| gap.business_date.day()).collect();
    assert_eq!(kept, [2]);
}

#[tokio::test]
async fn a_stores_days_are_refused_to_a_stranger_and_when_they_do_not_read() {
    let body = totals(&three_days(), None);
    let store = FakeReconcile::default();
    let keys = FakeKeys::default();
    let router = http::reconcile_router(
        store.clone(),
        provisioned_admin(),
        clock(),
        Some(internal_secret()),
        keys.clone(),
    );
    let elsewhere = StoreId::new(Ulid::from_u128(0x0000_E15E));
    let other_store = issue_store_key(&keys, tenant(), elsewhere, &[Scope::ReadConfig]);
    let other_scope = issue_store_key(&keys, tenant(), store_id(), &[Scope::RelayOrders]);
    for (request, status) in [
        (post_json(&days_uri(), &body), StatusCode::UNAUTHORIZED),
        (
            post_json_bearer(&days_uri(), &body, &other_store),
            StatusCode::FORBIDDEN,
        ),
        (
            post_json_bearer(&days_uri(), &body, &other_scope),
            StatusCode::FORBIDDEN,
        ),
    ] {
        let response = router.clone().oneshot(request).await.expect("route");
        assert_eq!(response.status(), status);
    }
    let day = body["days"][0].clone();
    let twice = serde_json::json!({ "days": [day.clone(), day.clone()] });
    let mut undated = serde_json::json!({ "days": [day.clone()] });
    undated["days"][0]["business_date"] = "yesterday".into();
    let mut unnamed = serde_json::json!({ "days": [day.clone()] });
    unnamed["days"][0]["last_event_id"] = "not-a-ulid".into();
    let too_many = serde_json::json!({ "days": vec![day; 101] });
    for refused in [twice, undated, unnamed, too_many] {
        assert_eq!(ask_days(&store, &refused).await.0, StatusCode::BAD_REQUEST);
    }
    assert!(store.recorded().is_empty(), "nothing was compared");
}
