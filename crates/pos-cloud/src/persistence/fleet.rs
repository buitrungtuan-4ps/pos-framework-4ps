// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store directory and the fleet read model (ADR-0068).

use pos_cloud_api::paged::ListFilter;
use pos_cloud_config::persistence::parse_registry_store;
use pos_ports::PortError;
use pos_ports::dynamic::BoxFuture;
use pos_proto::enums::EdgePlacement;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::WireEnum;
use store_postgres::{FleetStoreRow, PostgresFleet, PostgresStoreDirectory};

use crate::cloud::{StoreOwner, StoreOwners};
use crate::fleet::{FleetRow, FleetSort, FleetStore, FleetStoreError, PrintAgentStanding};
use crate::lease::{Region, StorePlacement};
use crate::orders::StoreDirectory;
use crate::paging::{Page, PageRequest};
use crate::registry::EntityStatus;

impl StoreOwners for PostgresStoreDirectory {
    /// Resolves the store's owner from the registry, for the stamp `Cloud::ingest` puts on every
    /// event ([ADR-0101](../../../../docs/adr/0101-the-cloud-stamps-the-tenant.md)).
    ///
    /// A stored id that will not parse is treated as **unknown**, not as a nil owner: filing a
    /// store's events under a fabricated tenant is the failure this stamp exists to prevent, and the
    /// batch keeps its own claim while the warning names the row.
    fn owner_of(&self, store_id: StoreId) -> BoxFuture<'_, Result<Option<StoreOwner>, PortError>> {
        Box::pin(async move {
            let Some((tenant, brand)) =
                PostgresStoreDirectory::owner_of(self, &store_id.to_string()).await?
            else {
                return Ok(None);
            };
            let Ok(tenant_id) = tenant.parse::<Ulid>().map(TenantId::new) else {
                tracing::warn!(
                    store = %store_id,
                    "the registry's tenant id for this store is not a ULID"
                );
                return Ok(None);
            };
            // A store under no brand, and a brand id the registry cannot spell, both land on the nil
            // id — "no brand", which is the truth in the first case and the safe reading in the
            // second. Neither is a reason to refuse the tenant, which is the column that isolates.
            let brand_id = brand
                .and_then(|brand| brand.parse::<Ulid>().ok())
                .map_or_else(
                    pos_proto::ids::BrandId::default,
                    pos_proto::ids::BrandId::new,
                );
            Ok(Some(StoreOwner {
                tenant_id,
                brand_id,
            }))
        })
    }
}

impl StoreDirectory for PostgresStoreDirectory {
    async fn tenant_of(&self, store_id: StoreId) -> Result<Option<TenantId>, PortError> {
        let id = store_id.to_string();
        match self.tenant_of(&id).await? {
            Some(text) => text
                .parse::<Ulid>()
                .map(TenantId::new)
                .map(Some)
                .map_err(|_ignored| {
                    PortError::internal(
                        pos_ports::PortName::OrderIn,
                        "a stored tenant id is not a ULID",
                    )
                }),
            None => Ok(None),
        }
    }
}

/// Converts one joined `store-postgres` fleet row into the cloud's [`FleetRow`]. A liveness timestamp
/// out of range (impossible for values this cloud wrote) fails safe to "never seen" rather than
/// failing the whole listing; a negative backlog (impossible from a `count`) reads as zero.
/// What the fleet read can say about a store's placement, from the `LEFT JOIN`ed column.
///
/// Deliberately **not** [`super::stored_edge_placement`]'s posture. That decoder serves the *lease* path
/// and refuses an unrecognised token, because a bump that cannot name where it put a store should
/// fail rather than record a lie. This is the *fleet* path, and one corrupt row must not take down
/// the console an operator is holding open during an incident — so the row survives.
///
/// It survives as [`StorePlacement::Unreadable`], never as "no record". That distinction is the
/// whole point of the three-state type: `Unreadable` scores as "cannot trade with the line down",
/// the same as hosted, so a token this binary cannot read raises the severity rather than lowering
/// it. Collapsing it into `NeverIssued` would make a dark hosted store page as a warning.
fn fleet_placement(token: Option<&str>) -> StorePlacement {
    let Some(token) = token else {
        return StorePlacement::NeverIssued;
    };
    if let Some(placement) = EdgePlacement::from_wire(token) {
        return StorePlacement::Known(placement);
    }
    tracing::warn!(
        token = %token,
        "a store_lease row carries an edge_placement this build does not recognise; scoring it as \
         unreadable, which alerts at the hosted severity"
    );
    StorePlacement::Unreadable
}

pub(super) fn fleet_row(row: FleetStoreRow) -> Result<FleetRow, FleetStoreError> {
    Ok(FleetRow {
        package: crate::fleet::ReportedPackage::from_row(&row),
        config_wake: crate::fleet::ReportedConfigWake::from_row(&row),
        devices: crate::fleet::ReportedDevices::from_row(&row),
        disk: crate::fleet::ReportedDisk::from_row(&row),
        country: row
            .country_report_json
            .as_deref()
            .and_then(|json| serde_json::from_str(json).ok()),
        store_id: parse_registry_store(&row.store_id)
            .map_err(|error| FleetStoreError::new(error.to_string()))?,
        name: row.name,
        status: EntityStatus::from_db(&row.status),
        last_seen_at: stored_instant(row.last_seen_at_ms),
        last_config_pull_at: stored_instant(row.last_config_pull_at_ms),
        config_version_held: row.config_version_held,
        config_version_published: row.config_version_published,
        relay_backlog: u64::try_from(row.relay_backlog).unwrap_or(0),
        relay_oldest_pending_at: stored_instant(row.oldest_pending_at_ms),
        installed_version: row.installed_version,
        self_test_ok: row.self_test_ok,
        reported_at: stored_instant(row.reported_at_ms),
        outbox_depth: stored_count(row.outbox_depth),
        outbox_reported_at: stored_instant(row.outbox_reported_at_ms),
        lease_generation_held: stored_count(row.lease_generation_held),
        lease_reported_at: stored_instant(row.lease_reported_at_ms),
        lease_generation_authoritative: stored_count(row.lease_generation_authoritative),
        // Deliberately NOT `stored_edge_placement`'s posture. That decoder serves the *lease* path
        // and refuses an unrecognised token, because a bump that cannot name where it put a store
        // should fail rather than record a lie. This is the *fleet* path: one corrupt row must not
        // 503 the console an operator is holding open during an incident, so the row survives — but
        // it survives as `Unreadable`, never as "no record". Collapsing the two is the bug
        // `StorePlacement` exists to prevent: `Unreadable` scores as "cannot trade with the line
        // down", the same as hosted, so a token this binary cannot read pages at the higher
        // severity rather than the lower one.
        edge_placement: fleet_placement(row.edge_placement.as_deref()),
        region: stored_region(row.region_country.as_deref(), row.region_label.as_deref()),
        // Fails safe too: an unreadable handover reports none, the state showing *less* confidence.
        superseded_generation: stored_count(row.superseded_generation),
        // An unreadable instant drops the retirement rather than inventing one: a handover shown as
        // *not* retired leaves an operator looking at the machine, which is the safer mistake.
        retired_at: stored_instant(row.retired_at),
        retired_by: row.retired_by,
        print_agents: stored_print_agents(row.print_agents.as_deref()),
        print_agents_reported_at: stored_instant(row.print_agents_reported_at_ms),
    })
}

/// A stored instant, or `None` for one no `Timestamp` can hold.
fn stored_instant(ms: Option<i64>) -> Option<Timestamp> {
    ms.and_then(|ms| Timestamp::from_milliseconds_since_epoch(ms).ok())
}

/// A stored depth or generation, or `None` for a negative one.
///
/// A negative number cannot come from a store's log or have been written by this cloud; if one
/// somehow reached the column, "did not say" is a truer answer for the console than a
/// wrapped-around count — which, for a generation, would read as a store on an ancient lease.
fn stored_count(value: Option<i64>) -> Option<u64> {
    value.and_then(|value| u64::try_from(value).ok())
}

/// A stored region: both columns or neither.
///
/// The bump writes and clears them together and no statement touches one alone, so a row holding
/// half a region is a repair somebody made by hand. It reports as no region rather than as half of
/// one, and `Region::stored` then declines a country that is not two letters — the same posture as
/// the placement, for the same reason: one bad row must not take down the console an operator is
/// holding open.
pub(super) fn stored_region(country: Option<&str>, label: Option<&str>) -> Option<Region> {
    match (country, label) {
        (Some(country), Some(label)) => Region::stored(country, label),
        _ => None,
    }
}

/// A stored print-agent list, or `None` for one this binary cannot parse.
///
/// Dropped rather than failing the fleet read, the posture the placement takes: one corrupt row
/// must not 503 a console an operator is holding open during an incident. It degrades to "did not
/// say", which shows *less* confidence rather than more.
fn stored_print_agents(json: Option<&str>) -> Option<Vec<PrintAgentStanding>> {
    json.and_then(
        |json| match serde_json::from_str::<Vec<PrintAgentStanding>>(json) {
            Ok(agents) => Some(agents),
            Err(error) => {
                tracing::warn!(
                    %error,
                    "a stored print-agent standing could not be decoded; the fleet row reports none"
                );
                None
            }
        },
    )
}

impl FleetStore for PostgresFleet {
    async fn list_fleet(&self, tenant: TenantId) -> Result<Vec<FleetRow>, FleetStoreError> {
        let rows = self
            .list(&tenant.to_string())
            .await
            .map_err(|error| FleetStoreError::new(error.to_string()))?;
        rows.into_iter().map(fleet_row).collect()
    }

    async fn reported_releases(
        &self,
        tenant: TenantId,
    ) -> Result<Vec<(StoreId, String)>, FleetStoreError> {
        self.reported_releases(&tenant.to_string())
            .await
            .map_err(|error| FleetStoreError::new(error.to_string()))?
            .into_iter()
            .map(|(store, release)| {
                let store = store
                    .parse::<Ulid>()
                    .map_err(|_| FleetStoreError::new("a fleet row has a non-ULID store"))?;
                Ok((StoreId::new(store), release))
            })
            .collect()
    }

    async fn list_fleet_page(
        &self,
        tenant: TenantId,
        page: PageRequest,
        filter: &ListFilter<FleetSort>,
    ) -> Result<Page<FleetRow>, FleetStoreError> {
        let (rows, total) = self
            .list_page(
                &tenant.to_string(),
                filter.search.as_deref(),
                (filter.sort.0, filter.descending),
                (i64::from(page.limit()), i64::from(page.offset())),
            )
            .await
            .map_err(|error| FleetStoreError::new(error.to_string()))?;
        let rows = rows.into_iter().map(fleet_row).collect::<Result<_, _>>()?;
        Ok(Page::new(rows, u32::try_from(total).unwrap_or(u32::MAX)))
    }

    async fn store_detail(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<FleetRow>, FleetStoreError> {
        let row = self
            .fetch_one(&tenant.to_string(), &store.to_string())
            .await
            .map_err(|error| FleetStoreError::new(error.to_string()))?;
        row.map(fleet_row).transpose()
    }
}
