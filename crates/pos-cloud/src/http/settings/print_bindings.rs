// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a write of `receipt.print_bindings` is checked against beyond the register: the station
//! or printer a binding names must be one the store publishes, and guest paper never goes to a
//! station's printer
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decisions 3 and 5).
//!
//! Stations and printers belong to one store, so a binding that names one is written at that
//! store's scope. A binding that names neither (the till, each line's station) may be written at
//! any scope, as the register says.

use axum::response::Response;
use pos_cloud_api::response::{api_error, api_error_with_details};
use pos_proto::ErrorStatus;
use pos_proto::devices::{DeviceKind, PublishedDevices};
use pos_proto::floor::StationPlan;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::receipt::{PrintBinding, PrintDocumentKind, check_print_bindings};
use pos_proto::settings::SettingScope;

use crate::config_tree::ConfigTreeStore;

/// The setting this module checks.
const KEY: &str = "receipt.print_bindings";

/// What is wrong with the station or printer a binding names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unprintable {
    /// It names a station or printer below a store's scope.
    NeedsStore,
    /// The store publishes no such station, or no such printer.
    Unknown,
    /// Guest paper names a printer that serves a station.
    StationPrinter,
}

impl Unprintable {
    const fn reason(self) -> (&'static str, &'static str) {
        match self {
            Self::NeedsStore => (
                "PRINT_TARGET_NEEDS_STORE_SCOPE",
                "a binding that names a station or a printer is written at that store's scope",
            ),
            Self::Unknown => (
                "PRINT_TARGET_UNKNOWN",
                "the store publishes no such station or printer",
            ),
            Self::StationPrinter => (
                "PRINT_TARGET_NOT_ALLOWED",
                "guest paper never prints at a station's printer",
            ),
        }
    }
}

/// The `400` a write of `value` to `setting_key` at `scope` answers when a binding names a
/// station or printer the store does not publish or may not print at, the `503` when the store's
/// configuration cannot be read, or `Ok`.
pub(super) async fn store_refusal<Cfg: ConfigTreeStore>(
    config_trees: &Cfg,
    tenant_id: TenantId,
    (setting_key, scope, scope_id): (&str, SettingScope, &str),
    value: &serde_json::Value,
) -> Result<(), Response> {
    if setting_key != KEY {
        return Ok(());
    }
    // The register has already taken the value; one it does not read names nothing here.
    let bindings = check_print_bindings(value).unwrap_or_default();
    if !bindings.iter().any(names_a_device) {
        return Ok(());
    }
    let (SettingScope::Store, Ok(store_id)) = (scope, scope_id.parse::<StoreId>()) else {
        return Err(refusal(Unprintable::NeedsStore));
    };
    let tree = match config_trees.load(tenant_id, store_id).await {
        Ok(tree) => tree,
        Err(error) => {
            tracing::error!(%error, "a store's configuration could not be read to check its print bindings");
            return Err(api_error(
                ErrorStatus::Unavailable,
                "the store's configuration could not be read; no value was written",
            ));
        }
    };
    let effective = tree.map(|tree| tree.record.effective());
    let node = |name: &str| {
        effective
            .as_ref()
            .and_then(|nodes| nodes.get(name))
            .cloned()
    };
    let plan: StationPlan = node("stations")
        .and_then(|node| serde_json::from_value(node).ok())
        .unwrap_or_default();
    let devices: PublishedDevices = node("devices")
        .and_then(|node| serde_json::from_value(node).ok())
        .unwrap_or_default();
    match bindings
        .iter()
        .find_map(|binding| unprintable(binding, &plan, &devices))
    {
        Some(unprintable) => Err(refusal(unprintable)),
        None => Ok(()),
    }
}

fn names_a_device(binding: &PrintBinding) -> bool {
    binding.station_id.is_some() || binding.device_id.is_some()
}

/// Why `binding` cannot print where it names at this store, if it cannot.
fn unprintable(
    binding: &PrintBinding,
    plan: &StationPlan,
    devices: &PublishedDevices,
) -> Option<Unprintable> {
    if let Some(station_id) = binding.station_id
        && !plan
            .stations()
            .iter()
            .any(|station| station.station_id == station_id)
    {
        return Some(Unprintable::Unknown);
    }
    let device_id = binding.device_id?;
    let Some(printer) = devices
        .devices()
        .iter()
        .find(|device| device.device_id == device_id && device.kind.known() == DeviceKind::Printer)
    else {
        return Some(Unprintable::Unknown);
    };
    let kitchens = matches!(
        binding.document_kind.known(),
        PrintDocumentKind::KitchenTicket | PrintDocumentKind::OrderCheck
    );
    (printer.station_id.is_some() && !kitchens).then_some(Unprintable::StationPrinter)
}

fn refusal(unprintable: Unprintable) -> Response {
    let (reason, message) = unprintable.reason();
    api_error_with_details(ErrorStatus::InvalidArgument, message, &[("value", reason)])
}

#[cfg(test)]
mod tests;
