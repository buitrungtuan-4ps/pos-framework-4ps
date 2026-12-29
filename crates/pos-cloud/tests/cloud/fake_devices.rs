// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory device stores, onboarding and activation (ADR-0050), and the applications their
//! tests run on.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::activation::{
    ActivationCodeStore, ActivationStoreError, DeviceCredential, IssuedCode,
};
use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::config_tree::{ConfigLevel, ConfigTreeStore};
use pos_cloud::devices::{
    DeviceKind, DeviceProposalError, DeviceProposalId, DeviceProposalStatus, DeviceProposalStore,
    DeviceProposalSummary, DeviceWriteOutcome, PersistedDeviceProposal,
};
use pos_cloud::version::Version;
use pos_cloud::{Cloud, http};
use pos_core::activation::CodeStatus;
use pos_fakes::FakeStore;
use pos_proto::devices::{DeviceConnection, PaperWidth};
use pos_proto::ids::{DeviceId, StationId, StoreId, TenantId};
use pos_proto::printing::{ReceiptLanguage, ReceiptSecondLanguage};
use pos_proto::wire_enum::WireEnum as _;
use tower::ServiceExt as _;

use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, app_all, clock, get,
    get_with_cookie, json_body, post_json_bearer, post_with_cookie, provisioned_admin,
};

/// One stored proposal, carrying the status a bare `PersistedDeviceProposal` does not.
#[derive(Clone)]
pub(crate) struct DeviceRow {
    id: DeviceProposalId,
    tenant: TenantId,
    store: StoreId,
    kind: DeviceKind,
    name: String,
    address: String,
    /// Recorded at approval, not at discovery (ADR-0100).
    connection: Option<DeviceConnection>,
    station_id: Option<StationId>,
    /// Picked in the console, never discovered (ADR-0112). `None` — the ordinary case — means the
    /// edge opens the address itself.
    agent_device_id: Option<DeviceProposalId>,
    /// Ticked in the console, never discovered (ADR-0165). `false` until somebody does.
    drawer_attached: bool,
    /// Chosen in the console, never discovered (ADR-0160). `None` until somebody does.
    paper_width: Option<PaperWidth>,
    cuts_paper: Option<bool>,
    /// A till's own receipts, chosen in the console (ADR-0160 decision 4). `None` is the store's.
    receipt_printer_id: Option<DeviceProposalId>,
    receipt_language: Option<ReceiptLanguage>,
    receipt_second_language: Option<ReceiptSecondLanguage>,
    /// A till's own float, set in the console (ADR-0167 decision 4). `None` is the store's.
    opening_float_minor: Option<i64>,
    /// A till's device class token, set in the console (ADR-0201 decision 3). `None` is the
    /// screen's.
    device_class: Option<String>,
    status: DeviceProposalStatus,
    /// This row's version, as the adapter's `xmin::text` is: a token, not a number a caller may
    /// reason about. Bumped by every write that changes the row.
    version: Version,
}

/// The device-proposal store as a flat list, exactly as the real table reads.
#[derive(Clone, Default)]
pub(crate) struct FakeDevices {
    rows: Arc<Mutex<Vec<DeviceRow>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeDevices {
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }

    /// Applies `change` to the tenant's **approved** row `id` if it is still at `expected`, as the
    /// adapter's conditional `UPDATE … WHERE xmin::text = $n` does.
    fn write_approved(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        expected: &str,
        change: impl FnOnce(&mut DeviceRow),
    ) -> DeviceWriteOutcome {
        let mut rows = self.rows.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.tenant == tenant && row.id == id && row.status == DeviceProposalStatus::Approved
        }) else {
            return DeviceWriteOutcome::NotFound;
        };
        if row.version.as_str() != expected {
            return DeviceWriteOutcome::VersionMismatch;
        }
        change(row);
        row.version = self.mint();
        DeviceWriteOutcome::Updated
    }
}

impl DeviceProposalStore for FakeDevices {
    async fn propose(&self, proposal: &PersistedDeviceProposal) -> Result<(), DeviceProposalError> {
        self.rows.lock().expect("lock").push(DeviceRow {
            id: proposal.id,
            tenant: proposal.tenant_id,
            store: proposal.store_id,
            kind: proposal.kind,
            name: proposal.name.clone(),
            address: proposal.address.clone(),
            // Pending genuinely does not know these: discovery cannot find how a printer is attached
            // or which station it serves (ADR-0100). Approval fills them in.
            connection: None,
            station_id: None,
            agent_device_id: None,
            drawer_attached: false,
            paper_width: None,
            cuts_paper: None,
            receipt_printer_id: None,
            receipt_language: None,
            receipt_second_language: None,
            opening_float_minor: None,
            device_class: None,
            status: DeviceProposalStatus::Pending,
            version: self.mint(),
        });
        Ok(())
    }

    async fn list(
        &self,
        tenant: TenantId,
        store: Option<StoreId>,
        status: DeviceProposalStatus,
    ) -> Result<Vec<DeviceProposalSummary>, DeviceProposalError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| {
                row.tenant == tenant
                    && row.status == status
                    && store.is_none_or(|only| row.store == only)
            })
            .map(|row| DeviceProposalSummary {
                id: row.id.to_string(),
                store_id: row.store.to_string(),
                kind: row.kind.as_wire().to_owned(),
                name: row.name.clone(),
                address: row.address.clone(),
                connection: row.connection.map(|kind| kind.short_name().to_owned()),
                station_id: row.station_id.map(|id| id.to_string()),
                agent_device_id: row.agent_device_id.map(|id| id.to_string()),
                drawer_attached: row.drawer_attached,
                paper_width: row.paper_width.map(|paper| paper.as_wire().to_owned()),
                cuts_paper: row.cuts_paper,
                receipt_printer_id: row.receipt_printer_id.map(|id| id.to_string()),
                receipt_language: row
                    .receipt_language
                    .map(|language| language.as_wire().to_owned()),
                receipt_second_language: row
                    .receipt_second_language
                    .map(|language| language.as_wire().to_owned()),
                opening_float_minor: row.opening_float_minor,
                device_class: row.device_class.clone(),
                status: row.status.as_wire().to_owned(),
                version: row.version.to_string(),
            })
            .collect())
    }

    async fn resolve(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        approved: bool,
        connection: Option<DeviceConnection>,
        station: Option<StationId>,
    ) -> Result<bool, DeviceProposalError> {
        let mut rows = self.rows.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.tenant == tenant && row.id == id && row.status == DeviceProposalStatus::Pending {
                row.status = if approved {
                    DeviceProposalStatus::Approved
                } else {
                    DeviceProposalStatus::Rejected
                };
                row.connection = connection;
                row.station_id = station;
                row.version = self.mint();
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn create_terminal(
        &self,
        proposal: &PersistedDeviceProposal,
    ) -> Result<(), DeviceProposalError> {
        self.rows.lock().expect("lock").push(DeviceRow {
            id: proposal.id,
            tenant: proposal.tenant_id,
            store: proposal.store_id,
            kind: proposal.kind,
            name: proposal.name.clone(),
            address: proposal.address.clone(),
            // A terminal has neither: nothing dials it, and it serves no station — it is the thing
            // that *writes* to a printer, not a thing a fired line routes to.
            connection: None,
            station_id: None,
            agent_device_id: None,
            drawer_attached: false,
            paper_width: None,
            cuts_paper: None,
            receipt_printer_id: None,
            receipt_language: None,
            receipt_second_language: None,
            opening_float_minor: None,
            device_class: None,
            // Created resolved. The console write by a named admin *is* the decision, because
            // nothing on a LAN announces itself as a till for anyone to approve (ADR-0112).
            status: DeviceProposalStatus::Approved,
            version: self.mint(),
        });
        Ok(())
    }

    async fn set_agent(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        agent: Option<DeviceProposalId>,
        expected: &str,
    ) -> Result<DeviceWriteOutcome, DeviceProposalError> {
        Ok(self.write_approved(tenant, id, expected, |row| {
            row.agent_device_id = agent;
        }))
    }

    async fn set_drawer(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        drawer_attached: bool,
        expected: &str,
    ) -> Result<DeviceWriteOutcome, DeviceProposalError> {
        Ok(self.write_approved(tenant, id, expected, |row| {
            row.drawer_attached = drawer_attached;
        }))
    }

    async fn set_paper(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        paper_width: PaperWidth,
        cuts_paper: bool,
        expected: &str,
    ) -> Result<DeviceWriteOutcome, DeviceProposalError> {
        Ok(self.write_approved(tenant, id, expected, |row| {
            row.paper_width = Some(paper_width);
            row.cuts_paper = Some(cuts_paper);
        }))
    }

    async fn set_receipt(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        printer: Option<DeviceProposalId>,
        language: Option<ReceiptLanguage>,
        second_language: Option<ReceiptSecondLanguage>,
        expected: &str,
    ) -> Result<DeviceWriteOutcome, DeviceProposalError> {
        Ok(self.write_approved(tenant, id, expected, |row| {
            row.receipt_printer_id = printer;
            row.receipt_language = language;
            row.receipt_second_language = second_language;
        }))
    }

    async fn set_float(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        opening_float_minor: Option<i64>,
        expected: &str,
    ) -> Result<DeviceWriteOutcome, DeviceProposalError> {
        Ok(self.write_approved(tenant, id, expected, |row| {
            row.opening_float_minor = opening_float_minor;
        }))
    }

    async fn set_device_class(
        &self,
        tenant: TenantId,
        id: DeviceProposalId,
        device_class: Option<pos_proto::devices::DeviceClass>,
        expected: &str,
    ) -> Result<DeviceWriteOutcome, DeviceProposalError> {
        Ok(self.write_approved(tenant, id, expected, |row| {
            row.device_class = device_class.map(|class| class.as_wire().to_owned());
        }))
    }
}

/// The main router (for `/admin/login`) and the device sub-router, sharing one admin and one key
/// store, plus the read_config-issuing key store — production's `merge`, in a test.
pub(crate) fn device_app(admin: FakeAdmin, keys: FakeKeys, devices: FakeDevices) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        keys.clone(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::device_router(
        devices,
        admin,
        keys,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

/// The propose+approve surface and the publish surface over one device store and one config tree —
/// production's two `merge`s, in a test.
pub(crate) fn device_publish_app(keys: &FakeKeys, trees: FakeConfigTrees) -> axum::Router {
    device_publish_app_with(
        keys,
        trees,
        FakeRollups::default(),
        Arc::new(NoopAuditRecorder),
    )
}

/// [`device_publish_app`], reading its reports from `rollups` and recording to `audit`.
pub(crate) fn device_publish_app_with(
    keys: &FakeKeys,
    trees: FakeConfigTrees,
    rollups: FakeRollups,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    let devices = FakeDevices::default();
    let admin = provisioned_admin();
    let app = app_all(
        Cloud::new(FakeStore::new()),
        rollups,
        keys.clone(),
        admin.clone(),
        trees.clone(),
        FakeWebhooks::default(),
    );
    http::router(app)
        .merge(http::device_router(
            devices.clone(),
            admin.clone(),
            keys.clone(),
            clock(),
            audit.clone(),
        ))
        .merge(http::device_publish_router(
            devices,
            trees,
            admin,
            clock(),
            audit,
        ))
}

/// Proposes one discovered printer and returns its id.
pub(crate) async fn propose_printer(
    router: &axum::Router,
    token: &str,
    store_ulid: &str,
    name: &str,
    address: &str,
) -> String {
    let proposal: serde_json::Value =
        serde_json::json!({ "kind": "printer", "name": name, "address": address });
    let created = router
        .clone()
        .oneshot(post_json_bearer(
            &format!("/sync/stores/{store_ulid}/devices"),
            &proposal,
            token,
        ))
        .await
        .expect("route the propose");
    json_body(created).await["id"]
        .as_str()
        .expect("an id")
        .to_owned()
}

/// Creates a terminal in the console and returns its device id.
pub(crate) async fn create_terminal(
    router: &axum::Router,
    cookie: &str,
    tenant_ulid: &str,
    store_ulid: &str,
    name: &str,
) -> String {
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/devices/terminals",
            &serde_json::json!({
                "tenant_id": tenant_ulid,
                "store_id": store_ulid,
                "name": name,
            }),
            cookie,
        ))
        .await
        .expect("route the terminal create");
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = json_body(created).await;
    assert_eq!(
        body["status"], "approved",
        "a terminal is created resolved: the console write is the decision"
    );
    body["id"].as_str().expect("an id").to_owned()
}

/// The version an approved device is currently at, read the way the console reads it.
pub(crate) async fn approved_device_version(
    router: &axum::Router,
    token: &str,
    store_ulid: &str,
    id: &str,
) -> String {
    let listed = router
        .clone()
        .oneshot(get(
            &format!("/sync/stores/{store_ulid}/devices"),
            Some(token),
        ))
        .await
        .expect("route the approved list");
    let rows = json_body(listed).await;
    rows.as_array()
        .expect("an array")
        .iter()
        .find(|row| row["id"] == id)
        .and_then(|row| row["version"].as_str())
        .expect("the device carries the version a conditional write needs")
        .to_owned()
}

/// Publishes a store's devices and reads one of them back out of the store's effective config,
/// which is what the store receives.
pub(crate) async fn published_device(
    router: &axum::Router,
    cookie: &str,
    tenant_ulid: &str,
    store_ulid: &str,
    device_id: &str,
) -> serde_json::Value {
    let published = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/devices/publish",
            &serde_json::json!({ "tenant_id": tenant_ulid, "store_id": store_ulid }),
            cookie,
        ))
        .await
        .expect("route the publish");
    assert_eq!(published.status(), StatusCode::OK);
    let effective = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/stores/{store_ulid}/config?tenant_id={tenant_ulid}"),
            cookie,
        ))
        .await
        .expect("route the config read");
    let document = json_body(effective).await;
    document["devices"]["devices"]
        .as_array()
        .expect("the devices node is an array")
        .iter()
        .find(|device| device["device_id"] == device_id)
        .expect("the device is published")
        .clone()
}

/// The activation store, keyed by code hash exactly as the real table. The exchange flips a code to
/// redeemed and counts the credentials it mints, so a test can assert single-use.
#[derive(Clone, Default)]
pub(crate) struct FakeActivations {
    codes: Arc<Mutex<HashMap<[u8; 32], IssuedCode>>>,
    minted: Arc<Mutex<u32>>,
}

impl FakeActivations {
    /// Seeds one issued code for a slot, as the admin issue route would.
    pub(crate) fn with_issued(
        code_hash: [u8; 32],
        tenant: TenantId,
        store: StoreId,
        device: DeviceId,
    ) -> Self {
        let mut codes = HashMap::new();
        codes.insert(
            code_hash,
            IssuedCode {
                tenant_id: tenant,
                store_id: store,
                device_id: device,
                status: CodeStatus::Issued,
            },
        );
        Self {
            codes: Arc::new(Mutex::new(codes)),
            minted: Arc::new(Mutex::new(0)),
        }
    }

    /// How many credentials have been provisioned.
    pub(crate) fn minted(&self) -> u32 {
        *self.minted.lock().expect("lock")
    }
}

impl ActivationCodeStore for FakeActivations {
    async fn issue(
        &self,
        code_hash: [u8; 32],
        tenant_id: TenantId,
        store_id: StoreId,
        device_id: DeviceId,
    ) -> Result<(), ActivationStoreError> {
        self.codes.lock().expect("lock").insert(
            code_hash,
            IssuedCode {
                tenant_id,
                store_id,
                device_id,
                status: CodeStatus::Issued,
            },
        );
        Ok(())
    }

    async fn lookup(
        &self,
        code_hash: [u8; 32],
    ) -> Result<Option<IssuedCode>, ActivationStoreError> {
        Ok(self.codes.lock().expect("lock").get(&code_hash).cloned())
    }

    async fn consume_and_provision(
        &self,
        code_hash: [u8; 32],
        _credential: &DeviceCredential,
    ) -> Result<bool, ActivationStoreError> {
        let mut codes = self.codes.lock().expect("lock");
        match codes.get_mut(&code_hash) {
            Some(code) if code.status == CodeStatus::Issued => {
                code.status = CodeStatus::Redeemed;
                *self.minted.lock().expect("lock") += 1;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn revoke_slot(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        device_id: DeviceId,
    ) -> Result<u64, ActivationStoreError> {
        let mut count: u64 = 0;
        for code in self.codes.lock().expect("lock").values_mut() {
            if code.status == CodeStatus::Issued
                && code.tenant_id == tenant_id
                && code.store_id == store_id
                && code.device_id == device_id
            {
                code.status = CodeStatus::Revoked;
                count += 1;
            }
        }
        Ok(count)
    }
}

/// The main app merged with the device-revoke router, sharing one config-tree fake so the test can
/// read back the deny-list the publish appended to.
pub(crate) fn device_revoke_app(admin: FakeAdmin, config: FakeConfigTrees) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config.clone(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::device_revoke_router(
        config,
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

/// The `revoked_devices` deny-list on a store's Store layer, as the tree currently holds it.
///
/// Empty when the store has no tree at all, which is the state a refused publish leaves it in — so
/// this answers "what is on the list" rather than asserting a publish happened.
pub(crate) async fn published_deny_list(
    config: &FakeConfigTrees,
    tenant: TenantId,
    store: StoreId,
) -> Vec<String> {
    let Some(state) = config
        .load(tenant, store)
        .await
        .expect("read the tree")
        .map(|held| held.record)
    else {
        return Vec::new();
    };
    state
        .layer(ConfigLevel::Store)
        .get("revoked_devices")
        .and_then(|node| node.get("device_ids"))
        .and_then(serde_json::Value::as_array)
        .map(|ids| {
            ids.iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}
