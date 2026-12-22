// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The migrations from 0089 on, in order, after [`PostgresStore::migrate`](crate::PostgresStore::migrate)'s
//! own: a module of their own so that one stays inside its size baseline. Each is forward-only and
//! idempotent, applied on every boot (ADR-0017).

use deadpool_postgres::Object;
use pos_ports::PortError;

use crate::store::unavailable;

const MIGRATION_0089: &str = include_str!("../migrations/0089_packages.sql");
const MIGRATION_0090: &str = include_str!("../migrations/0090_store_liveness_package.sql");
const MIGRATION_0091: &str = include_str!("../migrations/0091_store_liveness_config_wake.sql");
const MIGRATION_0092: &str = include_str!("../migrations/0092_custom_values.sql");
const MIGRATION_0093: &str = include_str!("../migrations/0093_custom_subjects.sql");
const MIGRATION_0094: &str = include_str!("../migrations/0094_store_liveness_device_reads.sql");
const MIGRATION_0095: &str = include_str!("../migrations/0095_terminal_device_class.sql");
const MIGRATION_0096: &str = include_str!("../migrations/0096_floor_area_parent.sql");
const MIGRATION_0097: &str = include_str!("../migrations/0097_webhook_event_types.sql");
const MIGRATION_0098: &str = include_str!("../migrations/0098_gateway_endpoints.sql");
const MIGRATION_0099: &str = include_str!("../migrations/0099_gateway_calls.sql");
const MIGRATION_0100: &str = include_str!("../migrations/0100_tenant_keys.sql");
const MIGRATION_0101: &str = include_str!("../migrations/0101_subject_store_and_expiry.sql");
const MIGRATION_0102: &str = include_str!("../migrations/0102_order_queue_by_store_order.sql");
const MIGRATION_0103: &str = include_str!("../migrations/0103_catalog_item_codes.sql");
const MIGRATION_0104: &str = include_str!("../migrations/0104_roles_can_leave_a_kiosk.sql");
const MIGRATION_0105: &str = include_str!("../migrations/0105_einvoice_symbols.sql");
const MIGRATION_0106: &str = include_str!("../migrations/0106_einvoice_submissions.sql");
const MIGRATION_0107: &str = include_str!("../migrations/0107_einvoice_numbers_unique.sql");
const MIGRATION_0108: &str = include_str!("../migrations/0108_einvoice_submissions_by_bill.sql");
const MIGRATION_0109: &str = include_str!("../migrations/0109_einvoice_correction_requests.sql");
const MIGRATION_0110: &str = include_str!("../migrations/0110_integration_runs.sql");
const MIGRATION_0111: &str = include_str!("../migrations/0111_store_liveness_disk.sql");
const MIGRATION_0112: &str = include_str!("../migrations/0112_store_lan_ca.sql");
const MIGRATION_0113: &str = include_str!("../migrations/0113_store_liveness_store_lan.sql");
const MIGRATION_0114: &str = include_str!("../migrations/0114_catalog_display_category_parent.sql");
const MIGRATION_0115: &str = include_str!("../migrations/0115_api_key_partner.sql");

/// Applies 0089 onwards on `connection`, one `batch_execute` each, as `store.rs`'s wiring tests read.
pub(crate) async fn migrate_from_0089(connection: &Object) -> Result<(), PortError> {
    connection
        .batch_execute(MIGRATION_0089)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0090)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0091)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0092)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0093)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0094)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0095)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0096)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0097)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0098)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0099)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0100)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0101)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0102)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0103)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0104)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0105)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0106)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0107)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0108)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0109)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0110)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0111)
        .await
        .map_err(unavailable)?;
    migrate_from_0112(connection).await
}

/// Applies 0112 onwards: the store-LAN CA (ADR-0281). A function of its own so each stays inside
/// the size rule.
async fn migrate_from_0112(connection: &Object) -> Result<(), PortError> {
    connection
        .batch_execute(MIGRATION_0112)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0113)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0114)
        .await
        .map_err(unavailable)?;
    connection
        .batch_execute(MIGRATION_0115)
        .await
        .map_err(unavailable)
}
