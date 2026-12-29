// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What is kept of a person who has left
//! ([ADR-0362](../../../docs/adr/0362-what-is-kept-of-a-person-who-has-left.md) decisions 3 and 4).
//!
//! Once a day [`run`] masks, for each tenant that set `people.archived_kept_days`, everybody archived for
//! longer. A tenant that set nothing has nobody masked: the period is theirs and their Data Protection
//! contact's to choose. The contact's own act on one person is [`Leavers::erase`], behind the
//! subject-request route. Neither logs who: only how many.

use core::future::Future;
use core::time::Duration;

use pos_ports::PortError;
use pos_ports::dynamic::BoxFuture;
use pos_ports::error::PortName;
use pos_proto::archived_people::PublishedPeople;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use pos_proto::settings::SettingScope;
use pos_proto::ulid::Ulid;
use store_postgres::PostgresPeople;
pub use store_postgres::StaffErasure;

use crate::settings::{SettingValue, validate};

/// How often the sweep runs: daily, ample for a period counted in days.
pub const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// The setting the sweep reads.
const SETTING_KEY: &str = "people.archived_kept_days";

/// The people a tenant has archived, as masking sees them. Never a name or a code.
pub trait Leavers: Send + Sync {
    /// Masks one archived person now, for good.
    fn erase(
        &self,
        tenant: TenantId,
        person: Ulid,
    ) -> BoxFuture<'_, Result<StaffErasure, PortError>>;

    /// How many people a period of `days` would mask now.
    fn would_mask(&self, tenant: TenantId, days: u32) -> BoxFuture<'_, Result<u64, PortError>>;

    /// Each tenant that has set a period, and its days.
    fn periods(&self) -> BoxFuture<'_, Result<Vec<(TenantId, u32)>, PortError>>;

    /// Masks everybody the tenant archived more than `days` days ago, and answers how many.
    fn mask_due(&self, tenant: TenantId, days: u32) -> BoxFuture<'_, Result<u64, PortError>>;
}

/// The days as the database takes them. The setting's bounds are far inside it.
fn whole_days(days: u32) -> i32 {
    i32::try_from(days).unwrap_or(i32::MAX)
}

/// The days a stored value sets, or `None` for off and for a value the register does not take: masking
/// cannot be undone, so what cannot be read masks nobody.
fn period(doc: &str) -> Option<u32> {
    let written: SettingValue = serde_json::from_str(doc).ok()?;
    validate(SETTING_KEY, SettingScope::Tenant, &written.value).ok()?;
    PublishedPeople {
        archived_kept_days: written.value.as_i64(),
    }
    .archived_kept_days()
}

impl Leavers for PostgresPeople {
    fn erase(
        &self,
        tenant: TenantId,
        person: Ulid,
    ) -> BoxFuture<'_, Result<StaffErasure, PortError>> {
        Box::pin(async move {
            self.erase_leaver(&tenant.to_string(), &person.to_string())
                .await
        })
    }

    fn would_mask(&self, tenant: TenantId, days: u32) -> BoxFuture<'_, Result<u64, PortError>> {
        Box::pin(async move {
            let count = self
                .count_leavers(&tenant.to_string(), whole_days(days))
                .await?;
            Ok(u64::try_from(count).unwrap_or_default())
        })
    }

    fn periods(&self) -> BoxFuture<'_, Result<Vec<(TenantId, u32)>, PortError>> {
        Box::pin(async move {
            let mut periods = Vec::new();
            for (tenant, doc) in self.tenant_values(SETTING_KEY).await? {
                let Some(days) = period(&doc) else { continue };
                let tenant = tenant.parse::<Ulid>().map_err(|_| {
                    PortError::unavailable(PortName::EventStore, "a stored tenant id is not a ULID")
                })?;
                periods.push((TenantId::new(tenant), days));
            }
            Ok(periods)
        })
    }

    fn mask_due(&self, tenant: TenantId, days: u32) -> BoxFuture<'_, Result<u64, PortError>> {
        Box::pin(async move {
            self.mask_leavers(&tenant.to_string(), whole_days(days))
                .await
        })
    }
}

/// Masks everybody past their tenant's period, and answers how many.
///
/// # Errors
///
/// [`PortError`] if the store cannot be read or written. Whoever was masked stays masked, and the next
/// sweep takes the rest.
pub async fn sweep(leavers: &dyn Leavers) -> Result<u64, PortError> {
    let mut masked = 0_u64;
    for (tenant, days) in leavers.periods().await? {
        masked = masked.saturating_add(leavers.mask_due(tenant, days).await?);
    }
    Ok(masked)
}

/// Sweeps every [`INTERVAL`] until `shutdown`, recording each tick's health.
pub async fn run<L, C, H>(leavers: L, clock: C, health: H, shutdown: impl Future<Output = ()>)
where
    L: Leavers,
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    tokio::pin!(shutdown);
    loop {
        let detail = match sweep(&leavers).await {
            Ok(masked) => {
                if masked > 0 {
                    tracing::info!(
                        masked,
                        "masked people archived for longer than their tenant's period"
                    );
                }
                serde_json::json!({ "masked": masked })
            }
            Err(error) => {
                tracing::error!(%error, "masking archived people failed; will retry next interval");
                serde_json::Value::Null
            }
        };
        let detail = crate::health::tick_detail(!detail.is_null(), INTERVAL.as_secs(), detail);
        if let Err(error) = health
            .record_tick(crate::health::PEOPLE_RETENTION, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording the people sweep's health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            () = tokio::time::sleep(INTERVAL) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::period;
    use serde_json::json;

    fn written(value: &serde_json::Value) -> String {
        json!({
            "setting_key": "people.archived_kept_days",
            "scope": "SETTING_SCOPE_TENANT",
            "scope_id": "01J00000000000000000000000",
            "value": value,
            "update_time": "2026-01-01T00:00:00Z",
            "updated_by": "someone",
        })
        .to_string()
    }

    #[test]
    fn a_value_that_is_off_or_cannot_be_read_masks_nobody() {
        assert_eq!(period(&written(&json!(30))), Some(30));
        for value in [
            json!(0),
            json!(-1),
            json!(1_000_000),
            json!("30"),
            json!(null),
        ] {
            assert_eq!(period(&written(&value)), None, "{value}");
        }
        assert_eq!(period("{}"), None);
    }
}
