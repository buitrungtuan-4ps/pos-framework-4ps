// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The change-check seam over its `store-postgres` tables
//! ([ADR-0382](../../../../docs/adr/0382-pending-changes-for-a-whole-scope-are-checked-and-applied-by-one-job-in-the-cloud.md)).

use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;
use pos_proto::ulid::Ulid;
use store_postgres::{ChangeCheckRow, FoundChangeRow, NewChangeCheckRow, PostgresChangeChecks};

use crate::change_checks::{
    ChangeCheck, ChangeCheckError, ChangeChecks, ChangedStore, CheckCounts, CheckScope,
    CheckStatus, Found, FoundChange, NewChangeCheck, NodeCounts, StoreToCheck,
};

#[expect(
    clippy::needless_pass_by_value,
    reason = "it is what every `map_err` here calls, and that hands the error over"
)]
fn failed(error: PortError) -> ChangeCheckError {
    ChangeCheckError::new(error.to_string())
}

fn ulid(value: &str) -> Result<Ulid, ChangeCheckError> {
    value
        .parse()
        .map_err(|_ignored| ChangeCheckError::new("a change check holds an id that is not a ULID"))
}

fn from_row(row: ChangeCheckRow) -> Result<ChangeCheck, ChangeCheckError> {
    let scope = match (row.brand_id, row.country_code, row.group_id, row.store_id) {
        (Some(brand), ..) => CheckScope::Brand(brand),
        (None, Some(code), ..) => {
            CheckScope::Country(CountryCode::parse(&code).map_err(|_ignored| {
                ChangeCheckError::new("a change check holds a country that is not a code")
            })?)
        }
        (None, None, Some(group), _) => CheckScope::Group(group),
        (None, None, None, Some(store)) => CheckScope::Store(StoreId::new(ulid(&store)?)),
        (None, None, None, None) => CheckScope::Chain,
    };
    let status = match row.status.as_str() {
        "CHECKING" => CheckStatus::Checking,
        "READY" => CheckStatus::Ready,
        other => {
            return Err(ChangeCheckError::new(format!(
                "a change check stands at {other}"
            )));
        }
    };
    Ok(ChangeCheck {
        id: row.id,
        tenant_id: TenantId::new(ulid(&row.tenant_id)?),
        status,
        scope,
        nodes: row.nodes,
        created_by: row.created_by,
        created_at_ms: row.created_at_ms,
        updated_at_ms: row.updated_at_ms,
    })
}

fn counted(count: i64) -> u64 {
    u64::try_from(count).unwrap_or(0)
}

fn limited(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

impl ChangeChecks for PostgresChangeChecks {
    async fn start(&self, check: &NewChangeCheck) -> Result<bool, ChangeCheckError> {
        let stores: Vec<String> = check.stores.iter().map(ToString::to_string).collect();
        let (mut brand_id, mut country_code, mut group_id, mut store_id) = (None, None, None, None);
        match &check.scope {
            CheckScope::Chain => {}
            CheckScope::Brand(brand) => brand_id = Some(brand.as_str()),
            CheckScope::Country(country) => country_code = Some(country.as_str()),
            CheckScope::Group(group) => group_id = Some(group.as_str()),
            CheckScope::Store(store) => store_id = Some(store.to_string()),
        }
        self.start(&NewChangeCheckRow {
            id: &check.id,
            tenant_id: &check.tenant_id.to_string(),
            brand_id,
            country_code,
            group_id,
            store_id: store_id.as_deref(),
            nodes: &check.nodes,
            stores: &stores,
            created_by: &check.created_by,
        })
        .await
        .map_err(failed)
    }

    async fn newest(&self, tenant_id: TenantId) -> Result<Option<ChangeCheck>, ChangeCheckError> {
        self.newest(&tenant_id.to_string())
            .await
            .map_err(failed)?
            .map(from_row)
            .transpose()
    }

    async fn at_work(&self) -> Result<Vec<ChangeCheck>, ChangeCheckError> {
        self.at_work()
            .await
            .map_err(failed)?
            .into_iter()
            .map(from_row)
            .collect()
    }

    async fn unchecked(
        &self,
        check: &ChangeCheck,
        limit: usize,
    ) -> Result<Vec<StoreToCheck>, ChangeCheckError> {
        self.unchecked(&check.tenant_id.to_string(), &check.id, limited(limit))
            .await
            .map_err(failed)?
            .into_iter()
            .map(|row| {
                Ok(StoreToCheck {
                    store_id: StoreId::new(ulid(&row.store_id)?),
                    active: row.active,
                })
            })
            .collect()
    }

    async fn record(
        &self,
        check: &ChangeCheck,
        store_id: StoreId,
        result: Result<&[FoundChange], &str>,
    ) -> Result<(), ChangeCheckError> {
        let (found, refusal) = match result {
            Ok(found) => (found, None),
            Err(refusal) => (&[][..], Some(refusal)),
        };
        let rows = found
            .iter()
            .map(|found| {
                let id = pos_cloud_api::console::mint_ulid(check.created_at_ms)
                    .ok_or_else(|| ChangeCheckError::new("OS entropy unavailable"))?;
                let (change, refusal) = match &found.found {
                    Found::Change { digest, fields } => (
                        Some((digest.clone(), i32::try_from(*fields).unwrap_or(i32::MAX))),
                        None,
                    ),
                    Found::Refused(words) => (None, Some(words.clone())),
                };
                Ok(FoundChangeRow {
                    id: id.to_string(),
                    node: found.node.clone(),
                    change,
                    refusal,
                })
            })
            .collect::<Result<Vec<_>, ChangeCheckError>>()?;
        self.record(
            (
                &check.tenant_id.to_string(),
                &check.id,
                &store_id.to_string(),
            ),
            refusal,
            &rows,
        )
        .await
        .map_err(failed)
    }

    async fn finish(&self, check: &ChangeCheck) -> Result<bool, ChangeCheckError> {
        self.finish(&check.tenant_id.to_string(), &check.id)
            .await
            .map_err(failed)
    }

    async fn counts(
        &self,
        tenant_id: TenantId,
        id: &str,
        withheld: &[&str],
    ) -> Result<CheckCounts, ChangeCheckError> {
        let (progress, nodes) = self
            .counts(&tenant_id.to_string(), id, withheld)
            .await
            .map_err(failed)?;
        Ok(CheckCounts {
            stores: counted(progress.stores),
            checked: counted(progress.checked),
            refused: counted(progress.refused),
            changed: counted(progress.changed),
            nodes: nodes
                .into_iter()
                .map(|row| NodeCounts {
                    node: row.node,
                    changed: counted(row.changed),
                    refused: counted(row.refused),
                })
                .collect(),
        })
    }

    async fn stores(
        &self,
        tenant_id: TenantId,
        id: &str,
        node: Option<&str>,
        after: Option<StoreId>,
        limit: usize,
    ) -> Result<Vec<ChangedStore>, ChangeCheckError> {
        let after = after.map(|store| store.to_string()).unwrap_or_default();
        self.stores((&tenant_id.to_string(), id), node, &after, limited(limit))
            .await
            .map_err(failed)?
            .into_iter()
            .map(|row| {
                Ok(ChangedStore {
                    store_id: StoreId::new(ulid(&row.store_id)?),
                    fields: row.fields.map(|fields| u64::try_from(fields).unwrap_or(0)),
                    refusal: row.refusal,
                })
            })
            .collect()
    }
}
