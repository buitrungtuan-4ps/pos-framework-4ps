// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory audit trail (ADR-0069), and reading what a test wrote in it.

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::audit::{AuditEntry, AuditQuery, AuditStore, AuditStoreError, TrailOrder};
use pos_cloud::paging::{Page, PageRequest};
use pos_proto::ids::TenantId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{json_body, post_with_cookie};

/// The audit trail as an in-memory append-only list — the binary appends to a real table, but the
/// seam and its recent-first, tenant-scoped read are the same code here.
#[derive(Clone, Default)]
pub(crate) struct FakeAudit {
    pub(crate) entries: Arc<Mutex<Vec<AuditEntry>>>,
}

impl AuditStore for FakeAudit {
    async fn append(&self, entry: &AuditEntry) -> Result<(), AuditStoreError> {
        self.entries.lock().expect("lock").push(entry.clone());
        Ok(())
    }

    async fn list(
        &self,
        tenant: Option<TenantId>,
        limit: u32,
    ) -> Result<Vec<AuditEntry>, AuditStoreError> {
        let mut rows: Vec<AuditEntry> = self
            .entries
            .lock()
            .expect("lock")
            .iter()
            .filter(|entry| tenant.is_none() || entry.tenant_id == tenant)
            .cloned()
            .collect();
        rows.reverse(); // stored oldest-first; the read is newest-first.
        rows.truncate(limit as usize);
        Ok(rows)
    }

    async fn query(
        &self,
        filter: &AuditQuery,
        limit: u32,
    ) -> Result<Vec<AuditEntry>, AuditStoreError> {
        let mut rows = self.matching(filter);
        rows.truncate(limit as usize);
        Ok(rows)
    }

    async fn query_page(
        &self,
        filter: &AuditQuery,
        page: PageRequest,
        order: TrailOrder,
    ) -> Result<Page<AuditEntry>, AuditStoreError> {
        let mut matching = self.matching(filter);
        let total = u32::try_from(matching.len()).unwrap_or(u32::MAX);
        // `matching` is newest-first. Reversing the whole matching set before the window, never the
        // window after it, is what the adapter's `ORDER BY … LIMIT … OFFSET` does — reversing after
        // would flip 25 rows in place and leave every page holding the same rows it did before.
        match order {
            TrailOrder::Newest => {}
            TrailOrder::Oldest => matching.reverse(),
        }
        let items = matching
            .into_iter()
            .skip(page.offset() as usize)
            .take(page.limit() as usize)
            .collect();
        Ok(Page::new(items, total))
    }
}

impl FakeAudit {
    /// Every entry matching `filter`, newest-first and unbounded.
    ///
    /// Shared by both filtered reads so the page cannot match a different set than its own total
    /// counts — the divergence the store-postgres impl avoids by having both queries read one
    /// `AUDIT_FILTERS` string.
    fn matching(&self, filter: &AuditQuery) -> Vec<AuditEntry> {
        let mut rows: Vec<AuditEntry> = self
            .entries
            .lock()
            .expect("lock")
            .iter()
            .filter(|entry| filter.tenant.is_none() || entry.tenant_id == filter.tenant)
            .filter(|entry| {
                filter
                    .entity_type
                    .as_ref()
                    .is_none_or(|value| &entry.entity_type == value)
            })
            .filter(|entry| {
                filter
                    .entity_id
                    .as_ref()
                    .is_none_or(|value| &entry.entity_id == value)
            })
            .filter(|entry| {
                filter
                    .action
                    .as_ref()
                    .is_none_or(|value| &entry.action == value)
            })
            .filter(|entry| {
                filter
                    .actor_admin_id
                    .as_ref()
                    .is_none_or(|value| &entry.actor.admin_id == value)
            })
            .filter(|entry| {
                filter
                    .since_ms
                    .is_none_or(|since| entry.at.as_milliseconds_since_epoch() >= since)
            })
            .filter(|entry| {
                filter
                    .until_ms
                    .is_none_or(|until| entry.at.as_milliseconds_since_epoch() <= until)
            })
            .cloned()
            .collect();
        rows.reverse(); // stored oldest-first; the read is newest-first.
        rows
    }
}

/// Creates a tenant through the route, the way the console does, and returns its id.
pub(crate) async fn create_tenant(
    router: &axum::Router,
    cookie: &str,
    body: &serde_json::Value,
) -> TenantId {
    let created = router
        .clone()
        .oneshot(post_with_cookie("/admin/tenants", body, cookie))
        .await
        .expect("route create tenant");
    assert_eq!(created.status(), StatusCode::CREATED);
    json_body(created).await["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .parse::<Ulid>()
        .map(TenantId::new)
        .expect("a ULID")
}

/// The most recent trail entry for `action`, or `None`.
pub(crate) async fn last_trail_entry(audit: &FakeAudit, action: &str) -> Option<AuditEntry> {
    audit
        .list(None, 50)
        .await
        .expect("read the trail")
        .into_iter()
        .find(|entry| entry.action == action)
}
