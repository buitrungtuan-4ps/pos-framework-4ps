// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Subject-request tooling (`/admin/subjects`, ADR-0076): owner-only, audited lookup, export and
//! erasure.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::audit::{AuditRecorder, AuditSink, NoopAuditRecorder};
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::config_tree::ConfigTreeStore;
use pos_cloud::erasures::{SubjectHolder, SubjectHolders, prune_answered, requested};
use pos_cloud::retention::{RetentionError, SubjectRecord, SubjectStore};
use pos_cloud::{Cloud, http};
use pos_cloud_people::leavers::{Leavers, StaffErasure};
use pos_fakes::FakeStore;
use pos_ports::PortError;
use pos_ports::dynamic::BoxFuture;
use pos_proto::ids::{StoreId, SubjectId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    FakeAdmin, FakeAudit, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, NOW_MS, app_all,
    clock, get, get_with_cookie, json_body, post_with_cookie, provisioned_admin,
    role_session_cookie, tenant,
};

// --- Subject-request tooling (`/admin/subjects`, owner-only, ADR-0076) ---------------------------

/// An in-memory subject store: rows keyed by `(tenant, record)`. Only `fetch` and `save_masked` are
/// exercised by the tooling; `due_before` and `expired_by` are the cron's and return nothing here.
#[derive(Clone, Default)]
struct FakeSubjects {
    rows: Arc<Mutex<Vec<(TenantId, SubjectRecord)>>>,
}

impl FakeSubjects {
    fn with(tenant: TenantId, record: SubjectRecord) -> Self {
        Self {
            rows: Arc::new(Mutex::new(vec![(tenant, record)])),
        }
    }
}

impl SubjectStore for FakeSubjects {
    async fn due_before(
        &self,
        _cutoff: Timestamp,
        _limit: u32,
    ) -> Result<Vec<SubjectRecord>, RetentionError> {
        Ok(Vec::new())
    }

    async fn expired_by(
        &self,
        _now: Timestamp,
        _limit: u32,
    ) -> Result<Vec<SubjectRecord>, RetentionError> {
        Ok(Vec::new())
    }

    async fn save_masked(&self, masked: &[SubjectRecord]) -> Result<u64, RetentionError> {
        let mut rows = self.rows.lock().expect("lock");
        let mut saved = 0;
        for update in masked {
            if let Some(entry) = rows
                .iter_mut()
                .find(|(_, row)| row.subject_id == update.subject_id)
            {
                entry.1 = update.clone();
                saved += 1;
            }
        }
        Ok(saved)
    }

    async fn fetch(
        &self,
        tenant: TenantId,
        subject_id: SubjectId,
    ) -> Result<Option<SubjectRecord>, RetentionError> {
        let rows = self.rows.lock().expect("lock");
        Ok(rows
            .iter()
            .find(|(row_tenant, row)| *row_tenant == tenant && row.subject_id == subject_id)
            .map(|(_, row)| row.clone()))
    }
}

/// The stores holding a subject or asked to erase it, as `custom_subjects` holds them, and the tenant's
/// stores that hold nothing.
#[derive(Clone, Default)]
struct FakeHolders {
    rows: Arc<Mutex<Vec<(SubjectId, SubjectHolder)>>>,
    others: Vec<StoreId>,
}

/// A store whose events name a subject, and that has not been asked to erase it.
fn holds(store_id: StoreId) -> SubjectHolder {
    SubjectHolder {
        store_id,
        masked_time: None,
        named: true,
        answer: None,
        answer_time: None,
    }
}

impl FakeHolders {
    fn of(subject_id: SubjectId, store_id: StoreId) -> Self {
        let holders = Self::default();
        holders
            .rows
            .lock()
            .expect("lock")
            .push((subject_id, holds(store_id)));
        holders
    }

    /// The store's answer, as the projector folds it.
    fn answers(&self, store_id: StoreId, answer: &str, masked: bool) {
        let now = Timestamp::from_milliseconds_since_epoch(NOW_MS).ok();
        for (_, holder) in self.rows.lock().expect("lock").iter_mut() {
            if holder.store_id == store_id {
                holder.answer = Some(answer.to_owned());
                holder.answer_time = now;
                holder.masked_time = if masked { now } else { None };
            }
        }
    }
}

impl SubjectHolders for FakeHolders {
    async fn holders(
        &self,
        _tenant: TenantId,
        subject_id: SubjectId,
    ) -> Result<Vec<SubjectHolder>, PortError> {
        let rows = self.rows.lock().expect("lock");
        let held = rows.iter().filter(|(subject, _)| *subject == subject_id);
        Ok(held.map(|(_, holder)| holder.clone()).collect())
    }

    async fn request_erasure(
        &self,
        _tenant: TenantId,
        store_id: StoreId,
        subject_id: SubjectId,
        _asked: Timestamp,
    ) -> Result<bool, PortError> {
        let mut rows = self.rows.lock().expect("lock");
        if let Some((_, holder)) = rows
            .iter_mut()
            .find(|(subject, holder)| *subject == subject_id && holder.store_id == store_id)
        {
            holder.answer = None;
            holder.answer_time = None;
            return Ok(true);
        }
        let known = self.others.contains(&store_id);
        if known {
            let mut asked = holds(store_id);
            asked.named = false;
            rows.push((subject_id, asked));
        }
        Ok(known)
    }

    async fn answered_among(
        &self,
        _tenant: TenantId,
        store_id: StoreId,
        subject_ids: &[SubjectId],
    ) -> Result<Vec<SubjectId>, PortError> {
        let rows = self.rows.lock().expect("lock");
        let answered = rows.iter().filter(|(subject, holder)| {
            holder.store_id == store_id
                && holder.answer_time.is_some()
                && subject_ids.contains(subject)
        });
        Ok(answered.map(|(subject, _)| *subject).collect())
    }
}

/// The people of [`tenant`]: each id, and what erasing it finds. Nobody's name is here.
#[derive(Clone, Default)]
struct FakeLeavers(Arc<Mutex<Vec<(Ulid, StaffErasure)>>>);

impl Leavers for FakeLeavers {
    fn erase(&self, of: TenantId, person: Ulid) -> BoxFuture<'_, Result<StaffErasure, PortError>> {
        let mut rows = self.0.lock().expect("lock");
        let row = rows
            .iter_mut()
            .find(|(id, _)| of == tenant() && *id == person);
        let found = row.map_or(StaffErasure::Unknown, |row| {
            let found = row.1;
            if found == StaffErasure::Masked {
                row.1 = StaffErasure::AlreadyMasked;
            }
            found
        });
        Box::pin(async move { Ok(found) })
    }

    fn would_mask(&self, _of: TenantId, days: u32) -> BoxFuture<'_, Result<u64, PortError>> {
        Box::pin(async move { Ok(if days < 100 { 3 } else { 1 }) })
    }

    fn periods(&self) -> BoxFuture<'_, Result<Vec<(TenantId, u32)>, PortError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn mask_due(&self, _of: TenantId, _days: u32) -> BoxFuture<'_, Result<u64, PortError>> {
        Box::pin(async { Ok(0) })
    }
}

/// The main router (for the session guard) plus the subject-request sub-router.
fn subjects_app(admin: FakeAdmin, subjects: FakeSubjects) -> axum::Router {
    subjects_app_with(
        admin,
        subjects,
        FakeHolders::default(),
        FakeConfigTrees::default(),
    )
}

/// The subject-request routes over a tenant whose people are `staff`, recording to `audit`.
fn staff_app(admin: &FakeAdmin, staff: FakeLeavers, audit: Arc<dyn AuditRecorder>) -> axum::Router {
    let staff: Arc<dyn Leavers> = Arc::new(staff);
    let holders = (
        FakeHolders::default(),
        FakeConfigTrees::default(),
        Arc::clone(&staff),
    );
    http::subjects_router(
        FakeSubjects::default(),
        holders,
        admin.clone(),
        clock(),
        audit,
    )
    .merge(http::leavers_router(staff, admin.clone(), clock()))
}

/// [`subjects_app`] with the stores holding subjects and their config trees.
fn subjects_app_with(
    admin: FakeAdmin,
    subjects: FakeSubjects,
    holders: FakeHolders,
    config_trees: FakeConfigTrees,
) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::subjects_router(
        subjects,
        (holders, config_trees, Arc::new(FakeLeavers::default())),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

/// A synthetic subject record — placeholder values, never anything resembling a real person.
fn a_subject(subject_id: SubjectId) -> SubjectRecord {
    SubjectRecord {
        subject_id,
        collected_at: Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("valid"),
        fields: BTreeMap::from([
            ("name".to_owned(), "Test Subject".to_owned()),
            ("phone".to_owned(), "N/A".to_owned()),
        ]),
        masked_at: None,
    }
}

/// Lookup returns status without values; export returns values; erase masks; and every route is
/// owner-only (ADR-0076). An admin (not owner) is refused.
#[tokio::test]
async fn subject_lookup_export_and_erase_are_owner_only_and_audited() {
    let admin = provisioned_admin();
    let subject_id = SubjectId::new(Ulid::from_u128(0x0ABC));
    let subjects = FakeSubjects::with(tenant(), a_subject(subject_id));
    let router = subjects_app(admin.clone(), subjects);
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let non_owner = role_session_cookie(&admin, AdminRole::Admin, "admin-token").await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let sid = subject_id.to_string();
    let lookup_uri = format!("/admin/subjects/{sid}?tenant_id={tenant_ulid}");

    // An admin (not owner) is refused — owner-only, a 403 distinct from the 401 of no session.
    let denied = router
        .clone()
        .oneshot(get_with_cookie(&lookup_uri, &non_owner))
        .await
        .expect("route");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    // The owner looks up: metadata only, no field values.
    let looked = router
        .clone()
        .oneshot(get_with_cookie(&lookup_uri, &owner))
        .await
        .expect("route");
    assert_eq!(looked.status(), StatusCode::OK);
    let meta = json_body(looked).await;
    assert_eq!(meta["masked"], false);
    assert_eq!(meta["field_count"], 2);
    assert!(meta.get("fields").is_none(), "a lookup returns no values");

    // Export returns the field values — the portability payload.
    let exported = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/subjects/{sid}/export?tenant_id={tenant_ulid}"),
            &owner,
        ))
        .await
        .expect("route");
    assert_eq!(exported.status(), StatusCode::OK);
    assert_eq!(json_body(exported).await["fields"]["name"], "Test Subject");

    // Erase masks the record.
    let erased = router
        .clone()
        .oneshot(post_with_cookie(
            &format!("/admin/subjects/{sid}/erase?tenant_id={tenant_ulid}"),
            &serde_json::json!({}),
            &owner,
        ))
        .await
        .expect("route");
    assert_eq!(erased.status(), StatusCode::OK);
    assert_eq!(json_body(erased).await["already_masked"], false);

    // After erasure the lookup shows masked, and an export returns the redaction sentinel.
    let after = router
        .clone()
        .oneshot(get_with_cookie(&lookup_uri, &owner))
        .await
        .expect("route");
    assert_eq!(json_body(after).await["masked"], true);
    let re_export = router
        .oneshot(get_with_cookie(
            &format!("/admin/subjects/{sid}/export?tenant_id={tenant_ulid}"),
            &owner,
        ))
        .await
        .expect("route");
    assert_eq!(
        json_body(re_export).await["fields"]["name"],
        "[REDACTED]",
        "erasure masked the value"
    );
}

/// An unknown id is a 404, and the routes need a session.
#[tokio::test]
async fn subject_lookup_404s_for_an_unknown_id_and_needs_a_session() {
    let admin = provisioned_admin();
    let router = subjects_app(admin.clone(), FakeSubjects::default());
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let sid = Ulid::from_u128(0x0999).to_string();
    let uri = format!("/admin/subjects/{sid}?tenant_id={tenant_ulid}");

    let missing = router
        .clone()
        .oneshot(get_with_cookie(&uri, &owner))
        .await
        .expect("route");
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let no_session = router.oneshot(get(&uri, None)).await.expect("route");
    assert_eq!(no_session.status(), StatusCode::UNAUTHORIZED);
}

/// A subject only a store holds is erased at that store (ADR-0206 decision 4): its id goes on the
/// store's `erasures` node, the console sees it pending, and once the store confirms, the id comes
/// off the node.
#[tokio::test]
async fn a_subject_a_store_holds_is_erased_through_its_erasures_node() {
    let admin = provisioned_admin();
    let holding = StoreId::new(Ulid::from_u128(0x5701));
    let subject_id = SubjectId::new(Ulid::from_u128(0x0ACE));
    let holders = FakeHolders::of(subject_id, holding);
    let trees = FakeConfigTrees::default();
    let router = subjects_app_with(
        admin.clone(),
        FakeSubjects::default(),
        holders.clone(),
        trees.clone(),
    );
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let sid = subject_id.to_string();
    let stores_uri = format!("/admin/subjects/{sid}/stores?tenant_id={tenant_ulid}");

    let erased = router
        .clone()
        .oneshot(post_with_cookie(
            &format!("/admin/subjects/{sid}/erase?tenant_id={tenant_ulid}"),
            &serde_json::json!({}),
            &owner,
        ))
        .await
        .expect("route");
    assert_eq!(erased.status(), StatusCode::OK);
    let body = json_body(erased).await;
    assert_eq!(body["erased"], false, "the store has not masked it yet");
    assert_eq!(body["pending_store_ids"][0], holding.to_string());
    let node = trees.load(tenant(), holding).await.expect("loads");
    assert_eq!(
        requested(node.as_ref().map(|versioned| &versioned.record)),
        vec![subject_id],
        "the id is on the holding store's node"
    );

    let pending = router
        .clone()
        .oneshot(get_with_cookie(&stores_uri, &owner))
        .await
        .expect("route");
    assert_eq!(pending.status(), StatusCode::OK);
    let stores = json_body(pending).await;
    assert_eq!(stores["stores"][0]["erasure_pending"], true);
    assert_eq!(stores["stores"][0]["masked"], false);

    // The store confirms; the projector prunes.
    holders.answers(holding, "SUBJECT_ERASURE_MASKED", true);
    let pruned = prune_answered(&trees, &holders, &clock(), tenant(), holding)
        .await
        .expect("prunes");
    assert_eq!(pruned, 1);
    let node = trees.load(tenant(), holding).await.expect("loads");
    assert!(requested(node.as_ref().map(|versioned| &versioned.record)).is_empty());

    let done = router
        .oneshot(get_with_cookie(&stores_uri, &owner))
        .await
        .expect("route");
    let stores = json_body(done).await;
    assert_eq!(stores["stores"][0]["masked"], true);
    assert_eq!(stores["stores"][0]["erasure_pending"], false);
}

/// A subject neither the cloud nor any store holds is not found, and nothing is published.
#[tokio::test]
async fn erasing_a_subject_nobody_holds_is_not_found() {
    let admin = provisioned_admin();
    let router = subjects_app(admin.clone(), FakeSubjects::default());
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let sid = Ulid::from_u128(0x0998).to_string();
    let erased = router
        .oneshot(post_with_cookie(
            &format!("/admin/subjects/{sid}/erase?tenant_id={tenant_ulid}"),
            &serde_json::json!({}),
            &owner,
        ))
        .await
        .expect("route");
    assert_eq!(erased.status(), StatusCode::NOT_FOUND);
}

/// A delivery order's recipient (ADR-0215): the cloud holds the record and the store it was kept
/// for holds a copy. An erasure masks the cloud's record and puts the id on that store's
/// `erasures` node, pending until the store confirms.
#[tokio::test]
async fn erasing_a_subject_the_cloud_and_a_store_hold_reaches_both() {
    let admin = provisioned_admin();
    let holding = StoreId::new(Ulid::from_u128(0x5702));
    let subject_id = SubjectId::new(Ulid::from_u128(0x0ACF));
    let holders = FakeHolders::of(subject_id, holding);
    let subjects = FakeSubjects::with(tenant(), a_subject(subject_id));
    let trees = FakeConfigTrees::default();
    let router = subjects_app_with(admin.clone(), subjects.clone(), holders, trees.clone());
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let erased = router
        .oneshot(post_with_cookie(
            &format!(
                "/admin/subjects/{subject_id}/erase?tenant_id={}",
                tenant().as_ulid()
            ),
            &serde_json::json!({}),
            &owner,
        ))
        .await
        .expect("route");
    assert_eq!(erased.status(), StatusCode::OK);
    let body = json_body(erased).await;
    assert_eq!(body["erased"], false, "the store's copy is not masked yet");
    assert_eq!(body["already_masked"], false);
    assert_eq!(body["pending_store_ids"][0], holding.to_string());
    let cloud = subjects.rows.lock().expect("lock")[0].1.clone();
    assert!(cloud.masked_at.is_some(), "the cloud's record is masked");
    let node = trees.load(tenant(), holding).await.expect("loads");
    assert_eq!(
        requested(node.as_ref().map(|versioned| &versioned.record)),
        vec![subject_id]
    );
}

/// ADR-0359: what a till typed is named by no event, so the contact names the store. It is asked, shown as
/// asked and not as a holder, its answer is shown, and it is asked again on a new request.
#[tokio::test]
async fn an_erasure_may_name_the_store_and_shows_what_it_answered() {
    let admin = provisioned_admin();
    let shop = StoreId::new(Ulid::from_u128(0x5703));
    let subject_id = SubjectId::new(Ulid::from_u128(0x0AD0));
    let holders = FakeHolders {
        others: vec![shop],
        ..FakeHolders::default()
    };
    let trees = FakeConfigTrees::default();
    let subjects = FakeSubjects::default();
    let router = subjects_app_with(admin.clone(), subjects, holders.clone(), trees.clone());
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let tenant_id = tenant().as_ulid().to_string();
    let base = format!("/admin/subjects/{subject_id}");
    let erase = async |store: &str| {
        let uri = format!("{base}/erase?tenant_id={tenant_id}&store_id={store}");
        let request = post_with_cookie(&uri, &serde_json::json!({}), &owner);
        let answer = router.clone().oneshot(request).await.expect("route");
        (answer.status(), json_body(answer).await)
    };
    let standing = async || {
        let uri = format!("{base}/stores?tenant_id={tenant_id}");
        let request = get_with_cookie(&uri, &owner);
        let answer = router.clone().oneshot(request).await.expect("route");
        json_body(answer).await["stores"].clone()
    };
    let on_the_node = async || {
        let node = trees.load(tenant(), shop).await.expect("loads");
        requested(node.as_ref().map(|versioned| &versioned.record)).len()
    };

    // A store the tenant does not have, and one that is no id at all.
    let elsewhere = StoreId::new(Ulid::from_u128(0x5704)).to_string();
    assert_eq!(erase(&elsewhere).await.0, StatusCode::NOT_FOUND);
    assert_eq!(erase("a-shop").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(standing().await, serde_json::json!([]));

    for (answer, masked) in [
        ("SUBJECT_ERASURE_NOTHING_HELD", false),
        ("SUBJECT_ERASURE_REFUSED_INVOICE_BUYER", false),
        ("SUBJECT_ERASURE_MASKED", true),
    ] {
        let (status, body) = erase(&shop.to_string()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["pending_store_ids"][0], shop.to_string());
        let asked = standing().await;
        assert_eq!(asked[0]["erasure_pending"], true);
        assert_eq!(asked[0]["named"], false, "asked is not holding");
        assert!(
            asked[0].get("answer").is_none(),
            "the earlier answer is gone"
        );
        assert_eq!(on_the_node().await, 1);

        holders.answers(shop, answer, masked);
        let pruned = prune_answered(&trees, &holders, &clock(), tenant(), shop).await;
        assert_eq!(pruned.expect("prunes"), 1, "any answer takes the id off");
        let answered = standing().await;
        assert_eq!(answered[0]["answer"], answer);
        assert_eq!(answered[0]["masked"], masked);
        assert_eq!(answered[0]["erasure_pending"], false);
        assert_eq!(on_the_node().await, 0);
    }
    let (status, body) = erase(&shop.to_string()).await;
    assert_eq!(
        (status, body["erased"].clone()),
        (StatusCode::OK, true.into())
    );
    assert_eq!(on_the_node().await, 0, "a masked subject is final");
}

/// The Data Protection contact erases one archived person by the subject-request route (ADR-0362
/// decision 4): owner-only, audited by id, once; and somebody who still works here is refused.
#[tokio::test]
async fn an_archived_person_is_erased_by_their_id_and_an_active_one_is_refused() {
    let admin = provisioned_admin();
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let non_owner = role_session_cookie(&admin, AdminRole::Admin, "admin-token").await;
    let (left, works) = (Ulid::from_u128(0x0E01), Ulid::from_u128(0x0E02));
    let staff = FakeLeavers::default();
    staff.0.lock().expect("lock").extend([
        (left, StaffErasure::Masked),
        (works, StaffErasure::StillActive),
    ]);
    let audit = FakeAudit::default();
    let router = staff_app(&admin, staff, Arc::new(AuditSink::new(audit.clone())));
    let erase = |id: Ulid, cookie: &str| {
        let uri = format!("/admin/subjects/{id}/erase?tenant_id={}", tenant());
        router
            .clone()
            .oneshot(post_with_cookie(&uri, &serde_json::json!({}), cookie))
    };

    let denied = erase(left, &non_owner).await.expect("route");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    for already_masked in [false, true] {
        let erased = erase(left, &owner).await.expect("route");
        assert_eq!(erased.status(), StatusCode::OK);
        let answer = json_body(erased).await;
        assert_eq!(answer["erased"], true);
        assert_eq!(answer["already_masked"], already_masked);
    }
    let refused = erase(works, &owner).await.expect("route");
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(refused).await["error"]["details"][0]["reason"],
        "STILL_ACTIVE"
    );
    let nobody = erase(Ulid::from_u128(0x0E03), &owner).await.expect("route");
    assert_eq!(nobody.status(), StatusCode::NOT_FOUND);

    let entries = audit.entries.lock().expect("lock").clone();
    assert_eq!(entries.len(), 2, "only what was done is recorded");
    for entry in entries {
        assert_eq!(entry.action, "subject.erase");
        assert_eq!(entry.entity_type, "employee");
        assert_eq!(entry.entity_id, left.to_string());
    }
}

/// The count read before a period is saved: owner-only, for a period in range, and a number alone.
#[tokio::test]
async fn how_many_a_period_would_mask_is_counted_before_it_is_saved() {
    let admin = provisioned_admin();
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let non_owner = role_session_cookie(&admin, AdminRole::Admin, "admin-token").await;
    let router = staff_app(&admin, FakeLeavers::default(), Arc::new(NoopAuditRecorder));
    let count = |days: &str, cookie: &str| {
        let uri = format!(
            "/admin/people/leavers?tenant_id={}&archived_kept_days={days}",
            tenant()
        );
        router.clone().oneshot(get_with_cookie(&uri, cookie))
    };
    let denied = count("30", &non_owner).await.expect("route");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let counted = count("30", &owner).await.expect("route");
    assert_eq!(
        json_body(counted).await,
        serde_json::json!({ "archived_kept_days": 30, "would_mask": 3 })
    );
    for out in ["0", "36501", "-1", "soon"] {
        let refused = count(out, &owner).await.expect("route");
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{out}");
    }
}

/// An export never passes for the whole of what is held: a person only a store holds is answered with
/// the store to ask, and a record the cloud holds names the stores that hold more. A store that masked
/// the person, or that was only asked, holds nothing.
#[tokio::test]
async fn an_export_says_which_stores_hold_the_person() {
    let admin = provisioned_admin();
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let holding = StoreId::new(Ulid::from_u128(0x5701));
    let subject_id = SubjectId::new(Ulid::from_u128(0x0ACE));
    let holders = FakeHolders::of(subject_id, holding);
    let asked = SubjectHolder {
        named: false,
        ..holds(StoreId::new(Ulid::from_u128(0x5702)))
    };
    holders
        .rows
        .lock()
        .expect("lock")
        .push((subject_id, asked));
    let uri = format!("/admin/subjects/{subject_id}/export?tenant_id={}", tenant());
    let export = |subjects: FakeSubjects| {
        let router = subjects_app_with(
            admin.clone(),
            subjects,
            holders.clone(),
            FakeConfigTrees::default(),
        );
        let request = get_with_cookie(&uri, &owner);
        async move { router.oneshot(request).await.expect("route") }
    };

    let at_store = export(FakeSubjects::default()).await;
    assert_eq!(at_store.status(), StatusCode::CONFLICT);
    let error = json_body(at_store).await["error"].clone();
    assert_eq!(error["details"][0]["reason"], "HELD_AT_STORES");
    let message = error["message"].as_str().expect("a message");
    assert!(message.ends_with(&format!(": {holding}")), "{message}");

    let both = export(FakeSubjects::with(tenant(), a_subject(subject_id))).await;
    assert_eq!(both.status(), StatusCode::OK);
    let both = json_body(both).await;
    assert_eq!(both["fields"]["name"], "Test Subject");
    assert_eq!(both["store_ids"], serde_json::json!([holding.to_string()]));

    holders.answers(holding, "SUBJECT_ERASURE_MASKED", true);
    let masked = export(FakeSubjects::default()).await;
    assert_eq!(masked.status(), StatusCode::NOT_FOUND);
}
