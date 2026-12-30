// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The roster read (ADR-0070): the whole tenant unpaged, a page of it, its search and its sort.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::auth::admin::AdminRole;
use tower::ServiceExt;

use crate::{
    FakePeople, admin_cookie, get_with_cookie, json_body, people_app_with_audit, post_with_cookie,
    provisioned_admin, role_session_cookie, tenant,
};

/// Bounds outside the accepted range are refused by field, and an offset without a limit is refused
/// rather than read as a page of some default size — there is no default size (ADR-0098).
///
/// Its own test rather than a tail on the read above, because a refusal happens before any read: it
/// needs no roster at all, and asserting it against an empty tenant is what proves that.
#[tokio::test]
async fn the_paged_roster_refuses_a_bound_outside_the_range_and_an_offset_without_a_limit() {
    let router = people_app_with_audit(
        provisioned_admin(),
        FakePeople::default(),
        Arc::new(NoopAuditRecorder),
    );
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();

    for (bound, field) in [
        ("limit=100000", "limit"),
        ("limit=0", "limit"),
        ("offset=1", "offset"),
    ] {
        let refused = router
            .clone()
            .oneshot(get_with_cookie(
                &format!("/admin/employees?tenant_id={tenant_ulid}&{bound}"),
                &cookie,
            ))
            .await
            .expect("route a bad bound");
        assert_eq!(
            refused.status(),
            StatusCode::BAD_REQUEST,
            "{bound} is refused"
        );
        let body = json_body(refused).await;
        assert_eq!(
            body["error"]["details"][0]["field"], field,
            "{bound} names {field}"
        );
    }
}

/// `?q=` narrows the roster page to whoever a name or a staff code matches, and narrows `total` too.
///
/// This is what an assign picker needs before the People screen's table can be paged
/// ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md), B3-4): a picker that offers matches for
/// what the operator typed does not need the whole roster loaded, and one that does cannot survive
/// the table paging out from under it.
#[tokio::test]
async fn the_roster_search_narrows_the_page_and_its_total_by_name_or_code() {
    let router = people_app_with_audit(
        provisioned_admin(),
        FakePeople::default(),
        Arc::new(NoopAuditRecorder),
    );
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();
    for (code, name) in [("C01", "Mai Anh"), ("C02", "Bao"), ("MAI99", "Linh")] {
        let created = router
            .clone()
            .oneshot(post_with_cookie(
                "/admin/employees",
                &serde_json::json!({ "tenant_id": tenant_ulid, "code": code, "name": name }),
                &cookie,
            ))
            .await
            .expect("route create employee");
        assert_eq!(created.status(), StatusCode::CREATED);
    }

    // "mai" matches one person by name and a different one by code — case-insensitively, and the
    // total counts the match rather than the roster.
    let matched = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/employees?tenant_id={tenant_ulid}&limit=10&q=mai"),
            &cookie,
        ))
        .await
        .expect("route search");
    assert_eq!(matched.status(), StatusCode::OK);
    let body = json_body(matched).await;
    assert_eq!(
        body["total"], 2,
        "the total counts the match, not the roster: {body}"
    );
    let mut codes: Vec<String> = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|row| row["code"].as_str().expect("a code").to_owned())
        .collect();
    codes.sort();
    assert_eq!(
        codes,
        vec!["C01".to_owned(), "MAI99".to_owned()],
        "one matched on name, the other on code"
    );

    // No match is an empty page and a zero total, not an error — the one true zero.
    let none = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/employees?tenant_id={tenant_ulid}&limit=10&q=nobody"),
            &cookie,
        ))
        .await
        .expect("route search with no match");
    assert_eq!(none.status(), StatusCode::OK);
    let body = json_body(none).await;
    assert_eq!(body["total"], 0);
    assert!(body["items"].as_array().expect("items").is_empty());

    // `q` shapes a page, so it is refused on the unpaged read rather than silently ignored.
    let unpaged = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/employees?tenant_id={tenant_ulid}&q=mai"),
            &cookie,
        ))
        .await
        .expect("route search without a limit");
    assert_eq!(
        unpaged.status(),
        StatusCode::BAD_REQUEST,
        "a search with no limit is refused, not answered with the whole roster"
    );
    let body = json_body(unpaged).await;
    assert_eq!(body["error"]["details"][0]["field"], "q");
}

/// `?sort=` and `?order=` reorder the roster page, and an unknown token is refused by name.
///
/// The table's headers are what need this: they sort `name` and `code` client-side today, and a
/// server-paged table whose headers reordered only the visible twelve rows would be telling the
/// operator something false. A refusal that lists the tokens beats silently handing back the
/// default order (ADR-0096).
#[tokio::test]
async fn the_roster_page_sorts_by_name_or_code_and_refuses_an_unknown_token() {
    let router = people_app_with_audit(
        provisioned_admin(),
        FakePeople::default(),
        Arc::new(NoopAuditRecorder),
    );
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();
    // Created in an order that matches neither sort, so a page that came back in insertion order
    // would fail both.
    for (code, name) in [("C03", "Bao"), ("C01", "Mai"), ("C02", "An")] {
        let created = router
            .clone()
            .oneshot(post_with_cookie(
                "/admin/employees",
                &serde_json::json!({ "tenant_id": tenant_ulid, "code": code, "name": name }),
                &cookie,
            ))
            .await
            .expect("route create employee");
        assert_eq!(created.status(), StatusCode::CREATED);
    }

    // The URL is built outside the async block so the closure borrows `tenant_ulid` rather than
    // moving it, leaving it usable by the refusal cases below.
    let page_of = |query: &str| {
        let router = router.clone();
        let cookie = cookie.clone();
        let url = format!("/admin/employees?tenant_id={tenant_ulid}&limit=10&{query}");
        async move {
            let response = router
                .oneshot(get_with_cookie(&url, &cookie))
                .await
                .expect("route a sorted page");
            assert_eq!(response.status(), StatusCode::OK);
            json_body(response).await["items"]
                .as_array()
                .expect("items")
                .iter()
                .map(|row| row["name"].as_str().expect("a name").to_owned())
                .collect::<Vec<_>>()
        }
    };

    assert_eq!(
        page_of("sort=name").await,
        vec!["An".to_owned(), "Bao".to_owned(), "Mai".to_owned()],
        "by name, ascending"
    );
    assert_eq!(
        page_of("sort=name&order=desc").await,
        vec!["Mai".to_owned(), "Bao".to_owned(), "An".to_owned()],
        "and `desc` is the exact reverse, not a different order sharing a first column"
    );
    assert_eq!(
        page_of("sort=code").await,
        vec!["Mai".to_owned(), "An".to_owned(), "Bao".to_owned()],
        "by staff code — a different sequence from the name order, so one cannot pass for the other"
    );
    assert_eq!(
        page_of("sort=newest&order=asc").await.len(),
        3,
        "the default order names a token too, so a caller can ask for it explicitly"
    );

    // An unknown token is refused, naming the field and what it accepts.
    for (query, field) in [
        ("sort=hired", "sort"),
        ("sort=name&order=sideways", "order"),
    ] {
        let refused = router
            .clone()
            .oneshot(get_with_cookie(
                &format!("/admin/employees?tenant_id={tenant_ulid}&limit=10&{query}"),
                &cookie,
            ))
            .await
            .expect("route a bad token");
        assert_eq!(
            refused.status(),
            StatusCode::BAD_REQUEST,
            "{query} is refused"
        );
        let body = json_body(refused).await;
        assert_eq!(body["error"]["details"][0]["field"], field);
        assert_eq!(body["error"]["details"][0]["reason"], "INVALID_ENUM_VALUE");
    }

    // Both shape a page, so both are refused on the unpaged read rather than ignored.
    for (query, field) in [("sort=name", "sort"), ("order=desc", "order")] {
        let refused = router
            .clone()
            .oneshot(get_with_cookie(
                &format!("/admin/employees?tenant_id={tenant_ulid}&{query}"),
                &cookie,
            ))
            .await
            .expect("route an unpaged shaping param");
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            json_body(refused).await["error"]["details"][0]["field"],
            field
        );
    }
}

#[tokio::test]
async fn people_writes_require_manage_people_and_the_roster_needs_people_read() {
    let admin = provisioned_admin();
    let router = people_app_with_audit(
        admin.clone(),
        FakePeople::default(),
        Arc::new(NoopAuditRecorder),
    );
    let tenant_ulid = tenant().as_ulid().to_string();

    // A Viewer may not read the roster — a staff record needs console.people.read (ADR-0158)…
    let viewer = role_session_cookie(&admin, AdminRole::Viewer, "viewer-token").await;
    let read = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/employees?tenant_id={tenant_ulid}"),
            &viewer,
        ))
        .await
        .expect("route read");
    assert_eq!(
        read.status(),
        StatusCode::FORBIDDEN,
        "the roster needs console.people.read, not console.data.read"
    );

    // …still reads the role templates, which name nobody…
    let roles = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/roles?tenant_id={tenant_ulid}"),
            &viewer,
        ))
        .await
        .expect("route list roles");
    assert_eq!(
        roles.status(),
        StatusCode::OK,
        "role templates need only console.data.read"
    );

    // …and may not create an employee (that needs console.people.manage).
    let forbidden = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/employees",
            &serde_json::json!({ "tenant_id": tenant_ulid, "code": "C01", "name": "Alice" }),
            &viewer,
        ))
        .await
        .expect("route create");
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    // Ops cannot manage people either.
    let ops = role_session_cookie(&admin, AdminRole::Ops, "ops-token").await;
    let ops_forbidden = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/roles",
            &serde_json::json!({ "tenant_id": tenant_ulid, "name": "Cashier", "permissions": [] }),
            &ops,
        ))
        .await
        .expect("route create role");
    assert_eq!(ops_forbidden.status(), StatusCode::FORBIDDEN);
}
