// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The people stores as one, the applications the people tests run on, and what a publish of them
//! holds (ADR-0158 decision 7).

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::config_tree::ConfigTreeStore;
use pos_cloud::fees::InMemoryFeeRules;
use pos_cloud::paging::{Page, PageRequest};
use pos_cloud::people::{
    Assignment, AssignmentId, AssignmentScope, AssignmentStore, AssignmentStoreError, Employee,
    EmployeeId, EmployeeListFilter, EmployeeStore, EmployeeStoreError, EmployeeUpdate,
    NewAssignment, NewEmployee, NewRoleTemplate, RoleTemplate, RoleTemplateId, RoleTemplateStore,
    RoleTemplateStoreError, RoleTemplateUpdate,
};
use pos_cloud::store_groups::StoreGroupId;
use pos_cloud::version::{UpdateOutcome, Version, Versioned};
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{
    FakeAdmin, FakeAssignments, FakeCampaigns, FakeCatalog, FakeConfigTrees, FakeEmployees,
    FakeFloor, FakeInventory, FakeKeys, FakeReasonCodes, FakeRegistry, FakeRoleTemplates,
    FakeRollups, FakeSettings, FakeStoreGroups, FakeTaxRates, FakeWebhooks, app_all, clock,
    json_body, post_with_cookie, seed_store, settings_compile_over, store_id, tenant,
};

/// The three people seams as one type — what a router that carries a single `people` state needs (the
/// binary's `PostgresPeople` implements all three). Delegates to the per-seam fakes above.
#[derive(Clone, Default)]
pub(crate) struct FakePeople {
    pub(crate) employees: FakeEmployees,
    pub(crate) roles: FakeRoleTemplates,
    pub(crate) assignments: FakeAssignments,
}

impl EmployeeStore for FakePeople {
    async fn create(&self, employee: &NewEmployee) -> Result<Version, EmployeeStoreError> {
        self.employees.create(employee).await
    }
    async fn list(&self, tenant: TenantId) -> Result<Vec<Versioned<Employee>>, EmployeeStoreError> {
        self.employees.list(tenant).await
    }
    async fn list_page(
        &self,
        tenant: TenantId,
        page: PageRequest,
        filter: &EmployeeListFilter,
    ) -> Result<Page<Versioned<Employee>>, EmployeeStoreError> {
        self.employees.list_page(tenant, page, filter).await
    }
    async fn get(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
    ) -> Result<Option<Versioned<Employee>>, EmployeeStoreError> {
        self.employees.get(tenant, employee_id).await
    }
    async fn update(
        &self,
        employee: &EmployeeUpdate,
        expected: &Version,
    ) -> Result<UpdateOutcome, EmployeeStoreError> {
        self.employees.update(employee, expected).await
    }
    async fn set_pin(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
        pin_phc: &str,
    ) -> Result<bool, EmployeeStoreError> {
        self.employees.set_pin(tenant, employee_id, pin_phc).await
    }
    async fn pin_phc(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
    ) -> Result<Option<String>, EmployeeStoreError> {
        self.employees.pin_phc(tenant, employee_id).await
    }
}

impl RoleTemplateStore for FakePeople {
    async fn create(&self, template: &NewRoleTemplate) -> Result<Version, RoleTemplateStoreError> {
        self.roles.create(template).await
    }
    async fn list(
        &self,
        tenant: TenantId,
    ) -> Result<Vec<Versioned<RoleTemplate>>, RoleTemplateStoreError> {
        self.roles.list(tenant).await
    }
    async fn get(
        &self,
        tenant: TenantId,
        role_template_id: RoleTemplateId,
    ) -> Result<Option<Versioned<RoleTemplate>>, RoleTemplateStoreError> {
        self.roles.get(tenant, role_template_id).await
    }
    async fn update(
        &self,
        template: &RoleTemplateUpdate,
        expected: &Version,
    ) -> Result<UpdateOutcome, RoleTemplateStoreError> {
        self.roles.update(template, expected).await
    }
}

impl FakePeople {
    /// A roster whose group assignments reach the stores `groups` holds — the store-group fake the
    /// same test's group routes write, so a membership change there moves who works where.
    pub(crate) fn over(groups: &FakeStoreGroups) -> Self {
        Self {
            assignments: FakeAssignments {
                groups: groups.clone(),
                ..FakeAssignments::default()
            },
            ..Self::default()
        }
    }

    /// The store groups this roster's group assignments reach through.
    pub(crate) fn groups(&self) -> FakeStoreGroups {
        self.assignments.groups.clone()
    }

    /// Fills in each assignment's `employee_name`/`employee_code` from the roster this fake also
    /// holds — the in-memory stand-in for the adapter's `LEFT JOIN`.
    ///
    /// It lives here and not in `FakeAssignments` for the same reason the join lives in the people
    /// module and not in a standalone assignments table: resolving the name needs both seams, and
    /// `FakePeople` is the type that has both. An employee the roster does not know stays `None`,
    /// which is what the left join yields for an assignment whose employee row is gone.
    async fn resolved(
        &self,
        tenant: TenantId,
        rows: Vec<Assignment>,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        let roster = self
            .employees
            .list(tenant)
            .await
            .map_err(|error| AssignmentStoreError::new(error.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let found = roster
                    .iter()
                    .find(|employee| employee.record.employee_id == row.employee_id);
                Assignment {
                    employee_name: found.map(|employee| employee.record.name.clone()),
                    employee_code: found.map(|employee| employee.record.code.clone()),
                    ..row
                }
            })
            .collect())
    }
}

impl AssignmentStore for FakePeople {
    async fn assign(&self, assignment: &NewAssignment) -> Result<(), AssignmentStoreError> {
        self.assignments.assign(assignment).await
    }
    async fn list_for_store(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        let rows = self.assignments.list_for_store(tenant, store_id).await?;
        self.resolved(tenant, rows).await
    }
    async fn list_for_group(
        &self,
        tenant: TenantId,
        store_group_id: StoreGroupId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        let rows = self
            .assignments
            .list_for_group(tenant, store_group_id)
            .await?;
        self.resolved(tenant, rows).await
    }
    async fn list_tenant_wide(
        &self,
        tenant: TenantId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        let rows = self.assignments.list_tenant_wide(tenant).await?;
        self.resolved(tenant, rows).await
    }
    async fn list_for_employee(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        let rows = self
            .assignments
            .list_for_employee(tenant, employee_id)
            .await?;
        self.resolved(tenant, rows).await
    }
    async fn list_for_role(
        &self,
        tenant: TenantId,
        role_template_id: RoleTemplateId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        let rows = self
            .assignments
            .list_for_role(tenant, role_template_id)
            .await?;
        self.resolved(tenant, rows).await
    }
    async fn get(
        &self,
        tenant: TenantId,
        assignment_id: AssignmentId,
    ) -> Result<Option<Assignment>, AssignmentStoreError> {
        let Some(row) = self.assignments.get(tenant, assignment_id).await? else {
            return Ok(None);
        };
        Ok(self.resolved(tenant, vec![row]).await?.into_iter().next())
    }
    async fn remove(
        &self,
        tenant: TenantId,
        assignment_id: AssignmentId,
    ) -> Result<bool, AssignmentStoreError> {
        self.assignments.remove(tenant, assignment_id).await
    }
}

/// The main app merged with the people router, wired to a caller-supplied audit recorder so a test can
/// assert the audit trail (ADR-0070). The registry holds the one store these tests assign people
/// to, active, so an assignment to it passes the route's checks.
pub(crate) fn people_app_with_audit(
    admin: FakeAdmin,
    people: FakePeople,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    let registry = FakeRegistry::default();
    seed_store(&registry, tenant(), store_id(), true);
    people_app(admin, people, registry, FakeConfigTrees::default(), audit)
}

/// The people routes and the people publish over one roster, one registry and one config-tree fake:
/// a test seeds the stores an assignment may name, and reads back the `permissions` node that a
/// removal or an archive publishes at once
/// ([ADR-0158](../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)
/// decision 7).
pub(crate) fn people_app(
    admin: FakeAdmin,
    people: FakePeople,
    registry: FakeRegistry,
    config: FakeConfigTrees,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    people_app_with_settings(
        admin,
        people,
        registry,
        config,
        FakeSettings::default(),
        audit,
    )
}

/// [`people_app`] over the tenant settings a test chooses, which the PIN route reads for the
/// fewest digits a PIN may have
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)).
pub(crate) fn people_app_with_settings<S>(
    admin: FakeAdmin,
    people: FakePeople,
    registry: FakeRegistry,
    config: FakeConfigTrees,
    settings: S,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router
where
    S: pos_cloud::settings::SettingsStore + Send + Sync + 'static,
{
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config.clone(),
        FakeWebhooks::default(),
    );
    http::router(app)
        .merge(http::people_router(
            people.clone(),
            registry,
            people.groups(),
            settings,
            config.clone(),
            admin.clone(),
            clock(),
            Arc::clone(&audit),
        ))
        .merge(http::people_publish_router(
            people,
            config,
            admin,
            clock(),
            audit,
        ))
}

/// Seeds one store's people directly through the seam: Alice (`C01`) with a PIN hash, a Cashier
/// role granting `billing.discount.apply`, and Alice assigned to `store` as a Cashier. Returns the
/// two ids, for the tests that address either one.
pub(crate) async fn seed_a_cashier(
    people: &FakePeople,
    store: StoreId,
) -> (EmployeeId, RoleTemplateId) {
    let mine = tenant();
    let alice = EmployeeId::new(Ulid::from_u128(0xA11));
    let cashier = RoleTemplateId::new(Ulid::from_u128(0xCA5));
    EmployeeStore::create(
        people,
        &NewEmployee {
            employee_id: alice,
            tenant_id: mine,
            code: "C01".to_owned(),
            name: "Alice".to_owned(),
        },
    )
    .await
    .expect("create employee");
    EmployeeStore::set_pin(people, mine, alice, "argon2id$phc$alice")
        .await
        .expect("set pin");
    RoleTemplateStore::create(
        people,
        &NewRoleTemplate {
            role_template_id: cashier,
            tenant_id: mine,
            name: "Cashier".to_owned(),
            permissions: vec!["billing.discount.apply".to_owned()],
            permissions_with_approval: Vec::new(),
            discount_ceiling_minor: None,
            discount_ceilings: Vec::new(),
        },
    )
    .await
    .expect("create role");
    AssignmentStore::assign(
        people,
        &NewAssignment {
            assignment_id: AssignmentId::new(Ulid::from_u128(1)),
            tenant_id: mine,
            employee_id: alice,
            scope: AssignmentScope::Store(store),
            role_template_id: cashier,
        },
    )
    .await
    .expect("assign");
    (alice, cashier)
}

/// The main app merged with the people-publish router, sharing one config-tree fake so the test can
/// read back the node the publish wrote.
pub(crate) fn people_publish_app(
    admin: FakeAdmin,
    people: FakePeople,
    config: FakeConfigTrees,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config.clone(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::people_publish_router(
        people,
        config,
        admin,
        clock(),
        audit,
    ))
}

/// The staff a store's `permissions` node lists on its Store layer now — none without a tree.
pub(crate) async fn staff_at(config: &FakeConfigTrees, store: StoreId) -> Vec<serde_json::Value> {
    config
        .load(tenant(), store)
        .await
        .expect("load the tree")
        .and_then(|tree| {
            tree.record.layers[2]["permissions"]["staff"]
                .as_array()
                .cloned()
        })
        .unwrap_or_default()
}

/// How many versions a store's tree has been published at.
pub(crate) async fn versions_at(config: &FakeConfigTrees, store: StoreId) -> usize {
    config
        .load(tenant(), store)
        .await
        .expect("load the tree")
        .map_or(0, |tree| tree.record.history.len())
}

/// Publishes a store's people the way the console's button does.
pub(crate) async fn publish_people(router: &axum::Router, cookie: &str, store: StoreId) {
    let published = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/people/publish",
            &serde_json::json!({
                "tenant_id": tenant().as_ulid().to_string(),
                "store_id": store.as_ulid().to_string(),
            }),
            cookie,
        ))
        .await
        .expect("route the publish");
    assert_eq!(published.status(), StatusCode::OK);
}

/// The `(store, outcome)` pairs a write that publishes at once answers with.
pub(crate) async fn publish_report(response: axum::response::Response) -> Vec<(String, String)> {
    json_body(response).await["stores"]
        .as_array()
        .expect("a stores array")
        .iter()
        .map(|row| {
            (
                row["store_id"].as_str().expect("a store id").to_owned(),
                row["outcome"].as_str().expect("an outcome").to_owned(),
            )
        })
        .collect()
}

/// A store as the report names one it published to.
pub(crate) fn applied(store: StoreId) -> (String, String) {
    (
        store.as_ulid().to_string(),
        "PERMISSIONS_PUBLISH_APPLIED".to_owned(),
    )
}

/// A `POST /admin/assignments` body for `employee` with `role`, at the target `fields` name.
pub(crate) fn assignment_body(
    employee: EmployeeId,
    role: RoleTemplateId,
    fields: &[(&str, String)],
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "employee_id": employee.as_ulid().to_string(),
        "role_template_id": role.as_ulid().to_string(),
    });
    for (field, value) in fields {
        body[*field] = serde_json::json!(value);
    }
    body
}

/// Assigns through the route, as the console does.
pub(crate) async fn post_assignment(
    router: &axum::Router,
    cookie: &str,
    body: &serde_json::Value,
) -> axum::response::Response {
    router
        .clone()
        .oneshot(post_with_cookie("/admin/assignments", body, cookie))
        .await
        .expect("route the assignment")
}

/// The people publish and both previews — the generic one and the campaigns one — over one roster
/// and one config-tree fake, so a test can publish a store's `permissions` node, change a person,
/// and ask what a publish would do next.
pub(crate) fn people_preview_app(
    admin: FakeAdmin,
    people: FakePeople,
    config: FakeConfigTrees,
) -> axum::Router {
    people_publish_app(
        admin.clone(),
        people.clone(),
        config.clone(),
        Arc::new(NoopAuditRecorder),
    )
    .merge(http::config_preview_router(
        config.clone(),
        http::batch_nodes(
            (
                FakeCatalog::default(),
                pos_cloud_config::package_pin::InMemoryReleases::new(),
            ),
            FakeTaxRates::default(),
            FakeCampaigns,
            FakeInventory::default(),
            FakeReasonCodes::default(),
            (people, config.clone()),
            FakeFloor::default(),
            InMemoryFeeRules::new(),
            FakeRegistry::default(),
        ),
        settings_compile_over(FakeRegistry::default(), config.clone(), admin.clone()),
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin.clone(),
        clock(),
    ))
    .merge(http::config_campaigns_router(
        FakeCampaigns,
        config,
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}
