// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A connection's health from what it is and what it last did (ADR-0270 decision 3), and the
//! bounded in-memory store.

use std::collections::BTreeMap;

use pos_fakes::executor::run_ready;
use pos_proto::ids::TenantId;
use pos_proto::integrations::SettingValue;
use pos_proto::ulid::Ulid;
use pos_providers::{FieldKind, SettingField};

use super::{
    HealthStatus, IntegrationRun, IntegrationRuns, MAX_RUNS_PER_CONNECTION, MemoryIntegrationRuns,
    RunKind, RunReason, health_of,
};
use crate::connections::{Connection, ScopeLevel};

const URL: SettingField = SettingField {
    key: "base_url",
    label_key: "provider.field.base_url",
    kind: FieldKind::Url,
    required: true,
};
const KEY: SettingField = SettingField {
    key: "api_key",
    label_key: "provider.field.api_key",
    kind: FieldKind::Secret { max_len: 200 },
    required: true,
};
static VENDOR: pos_providers::ProviderDescriptor = pos_providers::ProviderDescriptor {
    provider_id: "erp.ledger",
    family: pos_providers::Family::Erp,
    name_key: "provider.erp.ledger",
    countries: &[],
    fields: &[URL, KEY],
    capabilities: &[],
    sandbox: false,
};

fn registry() -> pos_providers::Registry {
    pos_providers::Registry::new([&VENDOR]).expect("valid")
}

/// A fully configured connection, every value fake.
fn connection(id: &str) -> Connection {
    Connection {
        connection_id: id.to_owned(),
        provider_id: "erp.ledger".to_owned(),
        scope_level: ScopeLevel::Tenant,
        scope_id: None,
        display_name: "Ledger (fake)".to_owned(),
        enabled: true,
        settings: BTreeMap::from([(
            "base_url".to_owned(),
            SettingValue::Text("https://ledger.example".to_owned()),
        )]),
        sealed_secrets: BTreeMap::from([("api_key".to_owned(), "00ff".to_owned())]),
        processing_country: None,
    }
}

#[test]
fn a_configured_connection_that_never_ran_is_not_run() {
    let health = health_of(&connection("01A"), &registry(), &[]);
    assert_eq!(health.status, HealthStatus::NotRun);
    assert_eq!(health.last_run_time_ms, None);
    assert!(health.runs.is_empty());
}

#[test]
fn the_newest_run_decides_and_the_last_ok_is_kept() {
    let runs = [
        IntegrationRun::ok("01A", 1_000, RunKind::Test),
        IntegrationRun::failed("01A", 3_000, RunKind::WebhookIn, RunReason::BadSignature),
        IntegrationRun::ok("01B", 9_000, RunKind::Test),
    ];
    let health = health_of(&connection("01A"), &registry(), &runs);
    assert_eq!(health.status, HealthStatus::Error);
    assert_eq!(health.reason, Some(RunReason::BadSignature));
    assert_eq!(health.last_run_time_ms, Some(3_000));
    assert_eq!(health.last_ok_time_ms, Some(1_000));
    assert_eq!(health.runs.len(), 2, "only its own runs");

    let healed = [
        runs[1].clone(),
        IntegrationRun::ok("01A", 4_000, RunKind::Test),
    ];
    assert_eq!(
        health_of(&connection("01A"), &registry(), &healed).status,
        HealthStatus::Ok
    );
}

#[test]
fn off_a_missing_secret_or_setting_or_an_unknown_provider_is_not_configured() {
    let runs = [IntegrationRun::ok("01A", 1_000, RunKind::Test)];
    let mut off = connection("01A");
    off.enabled = false;
    let mut no_secret = connection("01A");
    no_secret.sealed_secrets.clear();
    let mut no_url = connection("01A");
    no_url.settings.clear();
    let mut gone = connection("01A");
    gone.provider_id = "erp.gone".to_owned();
    for (connection, reason) in [
        (off, RunReason::Disabled),
        (no_secret, RunReason::MissingSecret),
        (no_url, RunReason::MissingSetting),
        (gone, RunReason::UnknownProvider),
    ] {
        let health = health_of(&connection, &registry(), &runs);
        assert_eq!(health.status, HealthStatus::NotConfigured);
        assert_eq!(health.reason, Some(reason));
    }
}

#[test]
fn a_reason_token_round_trips_and_an_unknown_one_is_a_failure() {
    for reason in [
        RunReason::Unreachable,
        RunReason::UnmappedItem,
        RunReason::Failed,
    ] {
        assert_eq!(RunReason::from_token(reason.token()), reason);
    }
    assert_eq!(
        RunReason::from_token("INTEGRATION_REASON_NEW"),
        RunReason::Failed
    );
    assert_eq!(
        RunKind::from_token("INTEGRATION_RUN_TEST"),
        Some(RunKind::Test)
    );
    assert_eq!(RunKind::from_token("INTEGRATION_RUN_NEW"), None);
}

#[test]
fn memory_keeps_the_newest_runs_of_each_connection_newest_first() {
    run_ready(async {
        let store = MemoryIntegrationRuns::default();
        let tenant = TenantId::new(Ulid::from_u128(7));
        let other = TenantId::new(Ulid::from_u128(8));
        for at in 0..30_i64 {
            store
                .record(tenant, IntegrationRun::ok("01A", at, RunKind::Test))
                .await;
        }
        store
            .record(other, IntegrationRun::ok("01A", 99, RunKind::Test))
            .await;
        let runs = store.list(tenant).await.expect("lists");
        assert_eq!(runs.len(), MAX_RUNS_PER_CONNECTION);
        assert_eq!(runs.first().map(|run| run.run_time_ms), Some(29));
        assert!(runs.iter().all(|run| run.run_time_ms >= 10));
    });
}
