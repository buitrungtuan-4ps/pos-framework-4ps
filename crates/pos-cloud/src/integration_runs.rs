// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What each integration connection last did, and so whether it works
//! ([ADR-0270](../../../docs/adr/0270-each-integration-shows-its-health-and-can-be-tested.md)).
//!
//! A **run** is one use of a connection the cloud saw: a test from the console, a vendor's webhook
//! reaching it, or the cloud's answer to a delivery vendor on a store's behalf. Each keeps its time, its kind, `OK` or `ERROR`
//! and, for an error, one reason token the console words. Never a vendor's body, a setting's value,
//! a secret or personal data: a run says *that* something failed and *which kind* of failure, and
//! the connection's own log line, keyed by its id, says the rest.
//!
//! The newest [`MAX_RUNS_PER_CONNECTION`] runs of each connection are kept. A connection's
//! **health** is read from them and from the connection itself ([`health_of`]), never stored.

use core::future::Future;
use core::pin::Pin;
use std::collections::BTreeMap;
use std::sync::Mutex;

use pos_proto::ids::TenantId;
use serde::{Deserialize, Serialize};

use crate::connections::Connection;

/// How many runs of one connection are kept; an insert drops the older ones.
pub const MAX_RUNS_PER_CONNECTION: usize = 20;

/// The most connections the in-memory store keeps runs for, per tenant.
pub const MAX_MEMORY_CONNECTIONS: usize = 1_000;

/// What a run was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub enum RunKind {
    /// "Thử kết nối" from the console.
    #[serde(rename = "INTEGRATION_RUN_TEST")]
    Test,
    /// A vendor's webhook reached the connection.
    #[serde(rename = "INTEGRATION_RUN_WEBHOOK_IN")]
    WebhookIn,
    /// The cloud sent a store's answer (accept, reject, ready or busy) to the delivery vendor.
    #[serde(rename = "INTEGRATION_RUN_ANSWER_OUT")]
    AnswerOut,
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub enum RunOutcome {
    /// It worked.
    #[serde(rename = "INTEGRATION_RUN_OK")]
    Ok,
    /// It did not, for [`IntegrationRun::reason`].
    #[serde(rename = "INTEGRATION_RUN_ERROR")]
    Error,
}

/// Why a run failed, or why a connection is not configured: a token the console words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub enum RunReason {
    /// A failure with no more particular token.
    #[serde(rename = "INTEGRATION_REASON_FAILED")]
    Failed,
    /// The connection is switched off.
    #[serde(rename = "INTEGRATION_REASON_DISABLED")]
    Disabled,
    /// Its provider is not in this build's catalogue.
    #[serde(rename = "INTEGRATION_REASON_UNKNOWN_PROVIDER")]
    UnknownProvider,
    /// A required setting has no value.
    #[serde(rename = "INTEGRATION_REASON_MISSING_SETTING")]
    MissingSetting,
    /// A required secret has no value.
    #[serde(rename = "INTEGRATION_REASON_MISSING_SECRET")]
    MissingSecret,
    /// A stored secret does not open under the cloud's key, or the cloud has no key.
    #[serde(rename = "INTEGRATION_REASON_SECRET_UNREADABLE")]
    SecretUnreadable,
    /// The vendor's address could not be reached: refused by the address check, DNS, TLS or the
    /// connection itself.
    #[serde(rename = "INTEGRATION_REASON_UNREACHABLE")]
    Unreachable,
    /// A vendor's webhook did not carry a valid signature.
    #[serde(rename = "INTEGRATION_REASON_BAD_SIGNATURE")]
    BadSignature,
    /// A vendor's order named an item the connection's item map does not.
    #[serde(rename = "INTEGRATION_REASON_UNMAPPED_ITEM")]
    UnmappedItem,
    /// A vendor's order could not be read, or the item map is malformed.
    #[serde(rename = "INTEGRATION_REASON_INVALID_ORDER")]
    InvalidOrder,
    /// The vendor was reached and refused what the cloud sent it (an answer other than 2xx).
    #[serde(rename = "INTEGRATION_REASON_VENDOR_REFUSED")]
    VendorRefused,
}

impl RunReason {
    /// The token, as the wire and the database spell it.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Failed => "INTEGRATION_REASON_FAILED",
            Self::Disabled => "INTEGRATION_REASON_DISABLED",
            Self::UnknownProvider => "INTEGRATION_REASON_UNKNOWN_PROVIDER",
            Self::MissingSetting => "INTEGRATION_REASON_MISSING_SETTING",
            Self::MissingSecret => "INTEGRATION_REASON_MISSING_SECRET",
            Self::SecretUnreadable => "INTEGRATION_REASON_SECRET_UNREADABLE",
            Self::Unreachable => "INTEGRATION_REASON_UNREACHABLE",
            Self::BadSignature => "INTEGRATION_REASON_BAD_SIGNATURE",
            Self::UnmappedItem => "INTEGRATION_REASON_UNMAPPED_ITEM",
            Self::InvalidOrder => "INTEGRATION_REASON_INVALID_ORDER",
            Self::VendorRefused => "INTEGRATION_REASON_VENDOR_REFUSED",
        }
    }

    /// The reason a stored token names; an unknown one reads as [`Self::Failed`].
    #[must_use]
    pub fn from_token(token: &str) -> Self {
        [
            Self::Disabled,
            Self::UnknownProvider,
            Self::MissingSetting,
            Self::MissingSecret,
            Self::SecretUnreadable,
            Self::Unreachable,
            Self::BadSignature,
            Self::UnmappedItem,
            Self::InvalidOrder,
            Self::VendorRefused,
        ]
        .into_iter()
        .find(|reason| reason.token() == token)
        .unwrap_or(Self::Failed)
    }
}

impl RunKind {
    /// The token, as the wire and the database spell it.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Test => "INTEGRATION_RUN_TEST",
            Self::WebhookIn => "INTEGRATION_RUN_WEBHOOK_IN",
            Self::AnswerOut => "INTEGRATION_RUN_ANSWER_OUT",
        }
    }

    /// The kind a stored token names, or `None` for one this build does not know.
    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        [Self::Test, Self::WebhookIn, Self::AnswerOut]
            .into_iter()
            .find(|kind| kind.token() == token)
    }
}

/// One use of a connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct IntegrationRun {
    /// The connection it used.
    pub connection_id: String,
    /// When, in Unix milliseconds.
    pub run_time_ms: i64,
    /// What it was.
    pub kind: RunKind,
    /// How it ended.
    pub outcome: RunOutcome,
    /// Why it failed; absent for an `OK` run.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub reason: Option<RunReason>,
}

impl IntegrationRun {
    /// A run that worked.
    #[must_use]
    pub fn ok(connection_id: &str, run_time_ms: i64, kind: RunKind) -> Self {
        Self {
            connection_id: connection_id.to_owned(),
            run_time_ms,
            kind,
            outcome: RunOutcome::Ok,
            reason: None,
        }
    }

    /// A run that failed for `reason`.
    #[must_use]
    pub fn failed(connection_id: &str, run_time_ms: i64, kind: RunKind, reason: RunReason) -> Self {
        Self {
            connection_id: connection_id.to_owned(),
            run_time_ms,
            kind,
            outcome: RunOutcome::Error,
            reason: Some(reason),
        }
    }
}

/// The store failed: the database is unreachable, or a row could not be read.
#[derive(Debug, thiserror::Error)]
#[error("the integration run store failed: {0}")]
pub struct RunStoreError(pub String);

/// A boxed future, so the store is object safe and a route holds an `Arc<dyn IntegrationRuns>`.
pub type RunFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Keeps and reads runs.
pub trait IntegrationRuns: Send + Sync {
    /// Records `run` for `tenant`, keeping that connection's newest [`MAX_RUNS_PER_CONNECTION`].
    /// A failure is logged, never returned: a run that is not kept must not fail the work it
    /// describes.
    fn record(&self, tenant: TenantId, run: IntegrationRun) -> RunFuture<'_, ()>;

    /// Every kept run of `tenant`'s connections, newest first.
    ///
    /// # Errors
    ///
    /// [`RunStoreError`] when the store cannot be read.
    fn list(&self, tenant: TenantId) -> RunFuture<'_, Result<Vec<IntegrationRun>, RunStoreError>>;
}

/// Runs kept in memory, for tests and for a cloud with no database: bounded per connection and per
/// tenant, and gone on a restart.
#[derive(Debug, Default)]
pub struct MemoryIntegrationRuns {
    runs: Mutex<BTreeMap<String, BTreeMap<String, Vec<IntegrationRun>>>>,
}

impl IntegrationRuns for MemoryIntegrationRuns {
    fn record(&self, tenant: TenantId, run: IntegrationRun) -> RunFuture<'_, ()> {
        Box::pin(async move {
            let mut held = self
                .runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let tenant_runs = held.entry(tenant.to_string()).or_default();
            if !tenant_runs.contains_key(&run.connection_id)
                && tenant_runs.len() >= MAX_MEMORY_CONNECTIONS
            {
                return;
            }
            let runs = tenant_runs.entry(run.connection_id.clone()).or_default();
            runs.insert(0, run);
            runs.truncate(MAX_RUNS_PER_CONNECTION);
        })
    }

    fn list(&self, tenant: TenantId) -> RunFuture<'_, Result<Vec<IntegrationRun>, RunStoreError>> {
        Box::pin(async move {
            let held = self
                .runs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut all: Vec<IntegrationRun> = held
                .get(&tenant.to_string())
                .map(|runs| runs.values().flatten().cloned().collect())
                .unwrap_or_default();
            all.sort_by(|a, b| b.run_time_ms.cmp(&a.run_time_ms));
            Ok(all)
        })
    }
}

/// What a connection's health is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub enum HealthStatus {
    /// Its newest run worked.
    #[serde(rename = "INTEGRATION_HEALTH_OK")]
    Ok,
    /// Its newest run failed.
    #[serde(rename = "INTEGRATION_HEALTH_ERROR")]
    Error,
    /// It is off, its provider is gone, or a required setting or secret has no value.
    #[serde(rename = "INTEGRATION_HEALTH_NOT_CONFIGURED")]
    NotConfigured,
    /// It is configured and has never run.
    #[serde(rename = "INTEGRATION_HEALTH_NOT_RUN")]
    NotRun,
}

/// One connection's health, as `GET /admin/integrations/health` answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ConnectionHealth {
    /// The connection.
    pub connection_id: String,
    /// Its health.
    pub status: HealthStatus,
    /// Why it is not configured, or why its newest run failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub reason: Option<RunReason>,
    /// When it last ran, in Unix milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub last_run_time_ms: Option<i64>,
    /// When it last ran and worked, in Unix milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub last_ok_time_ms: Option<i64>,
    /// Its kept runs, newest first: the short log.
    pub runs: Vec<IntegrationRun>,
}

/// Why `connection` cannot work as configured, or `None` when nothing is missing: off, a provider
/// this build lacks, or a required setting or secret with no value.
#[must_use]
pub fn not_configured(
    connection: &Connection,
    providers: &pos_providers::Registry,
) -> Option<RunReason> {
    if !connection.enabled {
        return Some(RunReason::Disabled);
    }
    let Some(provider) = providers.get(&connection.provider_id) else {
        return Some(RunReason::UnknownProvider);
    };
    for field in provider.fields.iter().filter(|field| field.required) {
        let secret = matches!(field.kind, pos_providers::FieldKind::Secret { .. });
        if secret && !connection.sealed_secrets.contains_key(field.key) {
            return Some(RunReason::MissingSecret);
        }
        if !secret && !connection.settings.contains_key(field.key) {
            return Some(RunReason::MissingSetting);
        }
    }
    None
}

/// `connection`'s health from what it is and its runs, which may be any tenant's runs: only its own
/// are read, newest first.
#[must_use]
pub fn health_of(
    connection: &Connection,
    providers: &pos_providers::Registry,
    runs: &[IntegrationRun],
) -> ConnectionHealth {
    let mut own: Vec<IntegrationRun> = runs
        .iter()
        .filter(|run| run.connection_id == connection.connection_id)
        .cloned()
        .collect();
    own.sort_by(|a, b| b.run_time_ms.cmp(&a.run_time_ms));
    own.truncate(MAX_RUNS_PER_CONNECTION);
    let newest = own.first();
    let (status, reason) = match (not_configured(connection, providers), newest) {
        (Some(reason), _) => (HealthStatus::NotConfigured, Some(reason)),
        (None, None) => (HealthStatus::NotRun, None),
        (None, Some(run)) if run.outcome == RunOutcome::Ok => (HealthStatus::Ok, None),
        (None, Some(run)) => (HealthStatus::Error, run.reason.or(Some(RunReason::Failed))),
    };
    ConnectionHealth {
        connection_id: connection.connection_id.clone(),
        status,
        reason,
        last_run_time_ms: newest.map(|run| run.run_time_ms),
        last_ok_time_ms: own
            .iter()
            .find(|run| run.outcome == RunOutcome::Ok)
            .map(|run| run.run_time_ms),
        runs: own,
    }
}

impl IntegrationRuns for store_postgres::PostgresIntegrationRuns {
    fn record(&self, tenant: TenantId, run: IntegrationRun) -> RunFuture<'_, ()> {
        Box::pin(async move {
            let row = store_postgres::IntegrationRunRow {
                connection_id: run.connection_id.clone(),
                run_time_ms: run.run_time_ms,
                kind: run.kind.token().to_owned(),
                outcome: match run.outcome {
                    RunOutcome::Ok => "INTEGRATION_RUN_OK",
                    RunOutcome::Error => "INTEGRATION_RUN_ERROR",
                }
                .to_owned(),
                reason: run.reason.map(|reason| reason.token().to_owned()),
            };
            let keep = i64::try_from(MAX_RUNS_PER_CONNECTION).unwrap_or(i64::MAX);
            if let Err(error) = self.insert(&tenant.to_string(), &row, keep).await {
                let connection_id = &run.connection_id;
                tracing::error!(%error, %connection_id, "an integration run could not be kept");
            }
        })
    }

    fn list(&self, tenant: TenantId) -> RunFuture<'_, Result<Vec<IntegrationRun>, RunStoreError>> {
        Box::pin(async move {
            let rows = self
                .fetch(&tenant.to_string())
                .await
                .map_err(|error| RunStoreError(error.to_string()))?;
            Ok(rows
                .into_iter()
                .filter_map(|row| {
                    Some(IntegrationRun {
                        kind: RunKind::from_token(&row.kind)?,
                        outcome: if row.outcome == "INTEGRATION_RUN_OK" {
                            RunOutcome::Ok
                        } else {
                            RunOutcome::Error
                        },
                        reason: row.reason.as_deref().map(RunReason::from_token),
                        connection_id: row.connection_id,
                        run_time_ms: row.run_time_ms,
                    })
                })
                .collect())
        })
    }
}

#[cfg(test)]
mod tests;
