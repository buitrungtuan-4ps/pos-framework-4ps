// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The published `qr` config node
//! ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! item 2 and its consequences).
//!
//! Two kinds of field share the node. The console's QR form writes the guardrails around QR ordering
//! (`enabled`, `staff_confirmation_required`, `per_table_limit`, `rate_window_secs`,
//! `business_hours`; ADR-0057, ADR-0116), which the cloud's guest intake and the edge read, and the
//! settings in [`crate::settings`] write `table_order` beside them. The cloud and the edge both read
//! the node through this type, so the two cannot drift apart about it.
//!
//! The guardrails are read field by field, as their readers always read them: a guardrail holding
//! anything other than its JSON type reads as absent, and never takes the node, or another
//! guardrail, down with it. [`PublishedQr::guardrails`] reads them apart from `table_order`, so a
//! malformed setting does not stop them being read either. The type has no `deny_unknown_fields`, as
//! for every published node, so a node carrying a field from a newer release parses.
//!
//! Every default is what the edge did before the field existed, so a document with no `qr` node,
//! or a node without a field, runs a store as it ran before.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kitchen_release::KitchenRelease;
use crate::wire_enum;
use crate::wire_enum::Open;

wire_enum! {
    /// What a guest's QR order does at a table that already has an open order.
    TableOrder, prefix = "TABLE_ORDER";
    /// The guest's order is its own order on the table: the behaviour before the setting existed.
    Separate = "SEPARATE",
    /// The guest's lines join the table's open order, once a member of staff confirms them where
    /// the store asks for that, so the table has one order and one bill. A table whose order
    /// cannot take a line, because its bill is open or paid, gets the guest's own order as with
    /// [`Self::Separate`].
    Join = "JOIN",
}

wire_enum! {
    /// How the guest page shows a dish the store cannot sell now: 86'd in the published menu, sold
    /// out at the till, or outside its sale window
    /// ([ADR-0316](../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
    /// decision 2).
    SoldOutDisplay, prefix = "SOLD_OUT_DISPLAY";
    /// Listed, greyed and marked sold out: what the page did before the setting.
    Show = "SHOW",
    /// Left off the guest's menu until it can be sold again.
    Hide = "HIDE",
}

/// How often, in seconds, the guest page re-reads its menu, when the store does not say (ADR-0316
/// decision 4, whose default
/// [ADR-0319](../../../docs/adr/0319-an-open-guest-menu-re-reads-every-ten-seconds-by-default.md)
/// lowered from 30 to 10).
pub const DEFAULT_MENU_REFRESH_SECS: u32 = 10;
/// The values `menu_refresh_secs` takes: `0` re-reads only when the page is shown again or a send
/// is refused.
pub const MENU_REFRESH_SECS: core::ops::RangeInclusive<u32> = 0..=3600;
/// How many reads one table's guests may make in the rate window, when the store does not say
/// (ADR-0316 decision 5).
pub const DEFAULT_GUEST_READS_PER_WINDOW: u32 = 120;
/// The values `guest_reads_per_window` takes.
pub const GUEST_READS_PER_WINDOW: core::ops::RangeInclusive<u32> = 1..=10_000;

/// How often, in seconds, the cloud re-reads a guest order's status for an open stream, and the
/// guest page reads it where it has no stream, when the store does not say (ADR-0317 decision 4).
pub const DEFAULT_STATUS_POLL_SECS: u32 = 5;
/// The values `status_poll_secs` takes.
pub const STATUS_POLL_SECS: core::ops::RangeInclusive<u32> = 1..=60;
/// How long, in seconds, a status stream stays open with no change, when the store does not say.
pub const DEFAULT_STATUS_STREAM_IDLE_SECS: u32 = 300;
/// The values `status_stream_idle_secs` takes.
pub const STATUS_STREAM_IDLE_SECS: core::ops::RangeInclusive<u32> = 30..=3600;
/// How many status streams one replica holds for one store, when the store does not say
/// (ADR-0317 decision 5).
pub const DEFAULT_STATUS_STREAMS_PER_STORE: u32 = 50;
/// The values `status_streams_per_store` takes.
pub const STATUS_STREAMS_PER_STORE: core::ops::RangeInclusive<u32> = 1..=10_000;

/// How long, in seconds, a store may be out of contact before the cloud refuses its guests' orders, when
/// the store does not say: three heartbeats (ADR-0348 decision 1).
pub const DEFAULT_OFFLINE_AFTER_SECS: u32 = 180;
/// The values `offline_after_secs` takes beside `0`, which never refuses for silence. Under a heartbeat
/// and a half, a store in contact would be refused.
pub const OFFLINE_AFTER_SECS: core::ops::RangeInclusive<u32> = 90..=3600;

/// How long, in seconds, a guest's queued order waits to be handed to the store, when the store does not
/// say (ADR-0348 decision 2): longer than a link's blip, shorter than staff take to key the order.
pub const DEFAULT_QUEUED_ORDER_EXPIRY_SECS: u32 = 60;
/// The values `queued_order_expiry_secs` takes beside `0`, which never expires one.
pub const QUEUED_ORDER_EXPIRY_SECS: core::ops::RangeInclusive<u32> = 10..=3600;

/// The `qr` node: its setting, and the guardrails the console's QR form writes beside it.
///
/// Each guardrail is `None` where the node does not carry it, or carries something other than its
/// JSON type, and each is left off the wire while absent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedQr {
    /// What a guest's order does at a table that already has an open order. Read it through
    /// [`PublishedQr::table_order`], which gives an absent or unknown value its default.
    #[serde(default)]
    pub table_order: Open<TableOrder>,
    /// QR ordering's switch as the node carries it. The switch itself is the store's
    /// `qr_ordering_enabled` flag (ADR-0160 decision 5), and a cloud that knows it writes this equal
    /// to it, so a `false` flag beside a value that is not `false` is the flag from before the
    /// switch.
    #[serde(
        default,
        deserialize_with = "flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub enabled: Option<bool>,
    /// Whether a table-bearing guest order waits for a member of staff before the kitchen sees it.
    /// Absent is `true` to both readers (ADR-0057): a store that never said holds guest orders.
    #[serde(
        default,
        deserialize_with = "flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub staff_confirmation_required: Option<bool>,
    /// How many guest orders one table may submit within the rate window. Absent is the guest
    /// intake's default.
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub per_table_limit: Option<u32>,
    /// The rate window, in seconds. Absent is the guest intake's default.
    #[serde(
        default,
        deserialize_with = "seconds",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub rate_window_secs: Option<u64>,
    /// The hours the store takes QR orders. Absent, or without a whole open and close hour, is
    /// always open.
    #[serde(
        default,
        deserialize_with = "hours",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub business_hours: Option<QrBusinessHours>,
    /// How a guest's order reaches the kitchen (ADR-0247), a setting beside `table_order`. Read it
    /// through [`PublishedQr::kitchen_release`]: absent or unknown is
    /// [`KitchenRelease::ConfirmThenSend`].
    #[serde(
        default,
        deserialize_with = "crate::kitchen_release::token",
        skip_serializing_if = "crate::wire_enum::is_absent"
    )]
    pub kitchen_release: Open<KitchenRelease>,
    /// The minute after the store's local midnight from which `AUTO_ACCEPT_AND_FIRE` applies
    /// ([ADR-0255](../../../docs/adr/0255-a-qr-orders-automatic-send-keeps-the-hours-the-store-sets.md)).
    /// Read it through [`PublishedQr::auto_fire_window`].
    #[serde(
        default,
        deserialize_with = "minute",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub auto_fire_from_minute: Option<u16>,
    /// The minute it stops applying; equal to the first minute, always (ADR-0255).
    #[serde(
        default,
        deserialize_with = "minute",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub auto_fire_until_minute: Option<u16>,
    /// How an order arriving outside those minutes reaches the kitchen (ADR-0255). Read it through
    /// [`PublishedQr::kitchen_release_outside_hours`].
    #[serde(
        default,
        deserialize_with = "crate::kitchen_release::token",
        skip_serializing_if = "crate::wire_enum::is_absent"
    )]
    pub kitchen_release_outside_hours: Open<KitchenRelease>,
    /// How the guest page shows a dish the store cannot sell now (ADR-0316). Read it through
    /// [`PublishedQr::sold_out_display`].
    #[serde(
        default,
        deserialize_with = "display_token",
        skip_serializing_if = "crate::wire_enum::is_absent"
    )]
    pub sold_out_display: Open<SoldOutDisplay>,
    /// How often the guest page re-reads its menu, in seconds (ADR-0316). Read it through
    /// [`PublishedQr::menu_refresh_secs`].
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub menu_refresh_secs: Option<u32>,
    /// How many reads one table's guests may make in the rate window (ADR-0316). Read it through
    /// [`PublishedQr::guest_reads_per_window`].
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub guest_reads_per_window: Option<u32>,
    /// Whether a guest whose order staff refused reads the reason's name (ADR-0317 decision 3).
    /// Read it through [`PublishedQr::status_shows_reason`].
    #[serde(
        default,
        deserialize_with = "flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub status_shows_reason: Option<bool>,
    /// How often a guest order's status is re-read, in seconds (ADR-0317 decision 4). Read it
    /// through [`PublishedQr::status_poll_secs`].
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub status_poll_secs: Option<u32>,
    /// How long a status stream stays open with no change, in seconds (ADR-0317 decision 4). Read
    /// it through [`PublishedQr::status_stream_idle_secs`].
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub status_stream_idle_secs: Option<u32>,
    /// How many status streams one replica holds for this store (ADR-0317 decision 5). Read it
    /// through [`PublishedQr::status_streams_per_store`].
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub status_streams_per_store: Option<u32>,
    /// How long the store may be out of contact before the cloud refuses its guests' orders, in seconds
    /// (ADR-0348 decision 1). Read it through [`PublishedQr::offline_after_secs`].
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub offline_after_secs: Option<u32>,
    /// How long a guest's queued order waits to be handed to the store, in seconds (ADR-0348 decision
    /// 2). Read it through [`PublishedQr::queued_order_expiry_secs`].
    #[serde(
        default,
        deserialize_with = "count",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub queued_order_expiry_secs: Option<u32>,
}

/// The last minute of a day, counted from local midnight (ADR-0255).
pub const LAST_MINUTE_OF_DAY: u16 = 1439;

/// The hours a store takes QR orders, as the `qr` node carries them.
///
/// Read only through the node ([`PublishedQr`]), field by field: an open or close hour that is not a
/// whole number from 0 to 255 leaves the store with no hours, which is always open, and an offset
/// that is not a whole number reads as absent. The guest intake reads an hour past 23 as no hours
/// too, as the console refuses to write one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct QrBusinessHours {
    /// The hour orders open, in the store's offset from UTC.
    pub open_hour: u8,
    /// The hour orders close. An open hour later than the close hour wraps past midnight, and one
    /// equal to it is always open.
    pub close_hour: u8,
    /// The store's offset from UTC, in minutes. Absent reads as UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub tz_offset_minutes: Option<i64>,
}

impl PublishedQr {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "qr";

    /// What a guest's order does at a table that already has an open order.
    ///
    /// An absent value, `TABLE_ORDER_UNSPECIFIED`, and a value this release does not know all read
    /// as [`TableOrder::Separate`], the default. A value from a newer release is never offered to a
    /// store that cannot honour it (ADR-0160 decision 5), so the default is what such a store was
    /// running anyway.
    #[must_use]
    pub fn table_order(&self) -> TableOrder {
        match self.table_order.known() {
            TableOrder::Unspecified | TableOrder::Separate => TableOrder::Separate,
            TableOrder::Join => TableOrder::Join,
        }
    }

    /// How a guest's order reaches the kitchen (ADR-0247): [`KitchenRelease::ConfirmThenSend`], the
    /// two steps the store ran before the setting, unless the store chose otherwise.
    #[must_use]
    pub fn kitchen_release(&self) -> KitchenRelease {
        KitchenRelease::read(&self.kitchen_release)
    }

    /// The minutes `AUTO_ACCEPT_AND_FIRE` applies in, `(from, until)` after the store's local
    /// midnight (ADR-0255): `[from, until)`, wrapping past midnight when `from` is later, and always
    /// when they are equal. Absent reads as 0, so a store that set neither is always in its window.
    #[must_use]
    pub fn auto_fire_window(&self) -> (u16, u16) {
        (
            self.auto_fire_from_minute.unwrap_or(0),
            self.auto_fire_until_minute.unwrap_or(0),
        )
    }

    /// How a QR order arriving outside [`Self::auto_fire_window`] reaches the kitchen (ADR-0255):
    /// [`KitchenRelease::ConfirmFires`] where the store chose it, and otherwise, absent, unknown or
    /// automatic, [`KitchenRelease::ConfirmThenSend`], so a person sees it first.
    #[must_use]
    pub fn kitchen_release_outside_hours(&self) -> KitchenRelease {
        match KitchenRelease::read(&self.kitchen_release_outside_hours) {
            KitchenRelease::ConfirmFires => KitchenRelease::ConfirmFires,
            KitchenRelease::Unspecified
            | KitchenRelease::AutoAcceptAndFire
            | KitchenRelease::ConfirmThenSend => KitchenRelease::ConfirmThenSend,
        }
    }

    /// How the guest page shows a dish the store cannot sell now: [`SoldOutDisplay::Show`] unless
    /// the store chose [`SoldOutDisplay::Hide`].
    #[must_use]
    pub fn sold_out_display(&self) -> SoldOutDisplay {
        match self.sold_out_display.known() {
            SoldOutDisplay::Hide => SoldOutDisplay::Hide,
            SoldOutDisplay::Unspecified | SoldOutDisplay::Show => SoldOutDisplay::Show,
        }
    }

    /// How often the guest page re-reads its menu, in seconds: [`DEFAULT_MENU_REFRESH_SECS`] when
    /// absent or outside [`MENU_REFRESH_SECS`].
    #[must_use]
    pub fn menu_refresh_secs(&self) -> u32 {
        self.menu_refresh_secs
            .filter(|secs| MENU_REFRESH_SECS.contains(secs))
            .unwrap_or(DEFAULT_MENU_REFRESH_SECS)
    }

    /// How many reads one table's guests may make in the rate window:
    /// [`DEFAULT_GUEST_READS_PER_WINDOW`] when absent or outside [`GUEST_READS_PER_WINDOW`].
    #[must_use]
    pub fn guest_reads_per_window(&self) -> u32 {
        self.guest_reads_per_window
            .filter(|reads| GUEST_READS_PER_WINDOW.contains(reads))
            .unwrap_or(DEFAULT_GUEST_READS_PER_WINDOW)
    }

    /// Whether a refused guest reads the reason's name: `true` unless the store said `false`.
    #[must_use]
    pub fn status_shows_reason(&self) -> bool {
        self.status_shows_reason.unwrap_or(true)
    }

    /// How long the store may be out of contact before its guests' orders are refused: `None` when it
    /// is never refused for silence (`0`), and [`DEFAULT_OFFLINE_AFTER_SECS`] when absent or outside
    /// [`OFFLINE_AFTER_SECS`].
    #[must_use]
    pub fn offline_after_secs(&self) -> Option<u32> {
        (self.offline_after_secs != Some(0)).then(|| {
            in_range(
                self.offline_after_secs,
                &OFFLINE_AFTER_SECS,
                DEFAULT_OFFLINE_AFTER_SECS,
            )
        })
    }

    /// How long a guest's queued order waits to be handed to the store: `None` when it waits for ever
    /// (`0`), and [`DEFAULT_QUEUED_ORDER_EXPIRY_SECS`] when absent or outside
    /// [`QUEUED_ORDER_EXPIRY_SECS`].
    #[must_use]
    pub fn queued_order_expiry_secs(&self) -> Option<u32> {
        (self.queued_order_expiry_secs != Some(0)).then(|| {
            in_range(
                self.queued_order_expiry_secs,
                &QUEUED_ORDER_EXPIRY_SECS,
                DEFAULT_QUEUED_ORDER_EXPIRY_SECS,
            )
        })
    }

    /// How often a guest order's status is re-read: [`DEFAULT_STATUS_POLL_SECS`] when absent or
    /// outside [`STATUS_POLL_SECS`].
    #[must_use]
    pub fn status_poll_secs(&self) -> u32 {
        in_range(
            self.status_poll_secs,
            &STATUS_POLL_SECS,
            DEFAULT_STATUS_POLL_SECS,
        )
    }

    /// How long a status stream stays open with no change: [`DEFAULT_STATUS_STREAM_IDLE_SECS`]
    /// when absent or outside [`STATUS_STREAM_IDLE_SECS`].
    #[must_use]
    pub fn status_stream_idle_secs(&self) -> u32 {
        in_range(
            self.status_stream_idle_secs,
            &STATUS_STREAM_IDLE_SECS,
            DEFAULT_STATUS_STREAM_IDLE_SECS,
        )
    }

    /// How many status streams one replica holds for this store:
    /// [`DEFAULT_STATUS_STREAMS_PER_STORE`] when absent or outside [`STATUS_STREAMS_PER_STORE`].
    #[must_use]
    pub fn status_streams_per_store(&self) -> u32 {
        in_range(
            self.status_streams_per_store,
            &STATUS_STREAMS_PER_STORE,
            DEFAULT_STATUS_STREAMS_PER_STORE,
        )
    }

    /// The guardrails a `qr` node carries, read apart from its setting: a `table_order` that does
    /// not parse is left out rather than taking them down, and a node that is not an object carries
    /// none. The `table_order` of what comes back is the default; read the setting through the
    /// node's own parse.
    #[must_use]
    pub fn guardrails(node: &Value) -> Option<Self> {
        let mut fields = node.as_object()?.clone();
        fields.remove("table_order");
        serde_json::from_value(Value::Object(fields)).ok()
    }
}

/// A switch as the node carries it: `true` or `false`, and `None` for anything else.
fn flag<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Value::deserialize(deserializer)?.as_bool())
}

/// `value` when it is in `range`, else `default`.
fn in_range(value: Option<u32>, range: &core::ops::RangeInclusive<u32>, default: u32) -> u32 {
    value
        .filter(|value| range.contains(value))
        .unwrap_or(default)
}

/// A display token as the node carries it: a string, and the default for anything else.
fn display_token<'de, D>(deserializer: D) -> Result<Open<SoldOutDisplay>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Value::deserialize(deserializer)?
        .as_str()
        .map_or_else(Open::default, Open::parse))
}

/// A count as the node carries it: a whole number that fits a `u32`, and `None` for anything else.
fn count<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Value::deserialize(deserializer)?
        .as_u64()
        .and_then(|count| u32::try_from(count).ok()))
}

/// A minute of the day as the node carries it: a whole number from 0 to [`LAST_MINUTE_OF_DAY`], and
/// `None` for anything else, which reads as 0.
fn minute<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Value::deserialize(deserializer)?
        .as_u64()
        .and_then(|minute| u16::try_from(minute).ok())
        .filter(|minute| *minute <= LAST_MINUTE_OF_DAY))
}

/// A number of seconds as the node carries it: a non-negative whole number, and `None` for anything
/// else.
fn seconds<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Value::deserialize(deserializer)?.as_u64())
}

/// The business hours as the node carries them, read as [`QrBusinessHours`] says.
fn hours<'de, D>(deserializer: D) -> Result<Option<QrBusinessHours>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    let hour = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|hour| u8::try_from(hour).ok())
    };
    Ok(match (hour("open_hour"), hour("close_hour")) {
        (Some(open_hour), Some(close_hour)) => Some(QrBusinessHours {
            open_hour,
            close_hour,
            tz_offset_minutes: value.get("tz_offset_minutes").and_then(Value::as_i64),
        }),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_GUEST_READS_PER_WINDOW, DEFAULT_MENU_REFRESH_SECS, PublishedQr, QrBusinessHours,
        SoldOutDisplay, TableOrder,
    };
    use crate::wire_enum::{Open, WireEnum};
    use serde_json::json;

    #[test]
    fn an_absent_field_keeps_a_guest_order_separate_as_before() {
        let node: PublishedQr = serde_json::from_str("{}").expect("an empty node parses");
        assert_eq!(node.table_order(), TableOrder::Separate);
        assert_eq!(PublishedQr::default().table_order(), TableOrder::Separate);
    }

    #[test]
    fn a_published_join_is_read_beside_the_guardrails() {
        let node: PublishedQr = serde_json::from_str(
            r#"{
                "enabled": true,
                "staff_confirmation_required": true,
                "per_table_limit": 10,
                "rate_window_secs": 60,
                "table_order": "TABLE_ORDER_JOIN"
            }"#,
        )
        .expect("the guardrails do not refuse the node");
        assert_eq!(node.table_order(), TableOrder::Join);
    }

    #[test]
    fn a_value_from_a_newer_release_reads_as_the_default() {
        let node: PublishedQr = serde_json::from_str(r#"{ "table_order": "TABLE_ORDER_LATER" }"#)
            .expect("an unknown token still parses");
        assert!(node.table_order.is_unrecognised());
        assert_eq!(node.table_order(), TableOrder::Separate);
    }

    #[test]
    fn the_node_round_trips() {
        let node = PublishedQr {
            table_order: Open::from_known(TableOrder::Join),
            ..PublishedQr::default()
        };
        let text = serde_json::to_string(&node).expect("serialise");
        assert_eq!(text, r#"{"table_order":"TABLE_ORDER_JOIN"}"#);
        let back: PublishedQr = serde_json::from_str(&text).expect("deserialise");
        assert_eq!(back, node);
        assert_eq!(TableOrder::Separate.as_wire(), "TABLE_ORDER_SEPARATE");
    }

    /// The node as the console's QR form and the settings write it, guardrails and setting together.
    fn written() -> serde_json::Value {
        json!({
            "enabled": true,
            "staff_confirmation_required": false,
            "per_table_limit": 5,
            "rate_window_secs": 300,
            "business_hours": { "open_hour": 10, "close_hour": 22, "tz_offset_minutes": 420 },
            "table_order": "TABLE_ORDER_JOIN"
        })
    }

    #[test]
    fn a_written_node_round_trips_through_the_type() {
        let node: PublishedQr = serde_json::from_value(written()).expect("the node parses");
        assert_eq!(node.table_order(), TableOrder::Join);
        assert_eq!(node.enabled, Some(true));
        assert_eq!(node.staff_confirmation_required, Some(false));
        assert_eq!(node.per_table_limit, Some(5));
        assert_eq!(node.rate_window_secs, Some(300));
        assert_eq!(
            node.business_hours,
            Some(QrBusinessHours {
                open_hour: 10,
                close_hour: 22,
                tz_offset_minutes: Some(420),
            })
        );
        assert_eq!(serde_json::to_value(&node).expect("serialise"), written());
    }

    #[test]
    fn an_absent_guardrail_stays_absent_and_an_unknown_field_is_ignored() {
        let node: PublishedQr =
            serde_json::from_value(json!({ "staff_confirmation_required": true, "later": 1 }))
                .expect("the node parses");
        assert_eq!(
            node,
            PublishedQr {
                staff_confirmation_required: Some(true),
                ..PublishedQr::default()
            }
        );
        assert_eq!(
            serde_json::to_value(&node).expect("serialise"),
            json!({ "table_order": "TABLE_ORDER_UNSPECIFIED", "staff_confirmation_required": true })
        );
    }

    #[test]
    fn a_guardrail_of_the_wrong_kind_reads_as_absent_and_takes_nothing_else_down() {
        let node: PublishedQr = serde_json::from_value(json!({
            "enabled": "yes",
            "staff_confirmation_required": 0,
            "per_table_limit": 5_000_000_000_u64,
            "rate_window_secs": -1,
            "business_hours": { "open_hour": "10", "close_hour": 22 },
            "table_order": "TABLE_ORDER_JOIN"
        }))
        .expect("no guardrail refuses the node");
        assert_eq!(
            node,
            PublishedQr {
                table_order: Open::from_known(TableOrder::Join),
                ..PublishedQr::default()
            }
        );
        for (hours, read) in [
            (
                json!({ "open_hour": 10, "close_hour": 22 }),
                Some((10, 22, None)),
            ),
            (
                json!({ "open_hour": 24, "close_hour": 2, "tz_offset_minutes": "x" }),
                Some((24, 2, None)),
            ),
            (json!({ "open_hour": 256, "close_hour": 2 }), None),
            (json!({ "open_hour": 10.0, "close_hour": 2 }), None),
            (json!({ "close_hour": 2 }), None),
            (json!([10, 22]), None),
        ] {
            let node: PublishedQr = serde_json::from_value(json!({ "business_hours": hours }))
                .expect("the node parses");
            assert_eq!(
                node.business_hours.map(|hours| (
                    hours.open_hour,
                    hours.close_hour,
                    hours.tz_offset_minutes
                )),
                read,
                "{hours}"
            );
        }
    }

    #[test]
    fn the_guest_page_settings_read_their_defaults_unless_set_in_range() {
        let empty = PublishedQr::default();
        assert_eq!(empty.sold_out_display(), SoldOutDisplay::Show);
        assert_eq!(empty.menu_refresh_secs(), DEFAULT_MENU_REFRESH_SECS);
        assert_eq!(
            empty.guest_reads_per_window(),
            DEFAULT_GUEST_READS_PER_WINDOW
        );
        let set: PublishedQr = serde_json::from_value(json!({
            "sold_out_display": "SOLD_OUT_DISPLAY_HIDE",
            "menu_refresh_secs": 0,
            "guest_reads_per_window": 40
        }))
        .expect("the node parses");
        assert_eq!(set.sold_out_display(), SoldOutDisplay::Hide);
        assert_eq!(set.menu_refresh_secs(), 0);
        assert_eq!(set.guest_reads_per_window(), 40);
        let wrong: PublishedQr = serde_json::from_value(json!({
            "sold_out_display": 3,
            "menu_refresh_secs": 3601,
            "guest_reads_per_window": 0,
            "staff_confirmation_required": false
        }))
        .expect("a wrong value takes nothing else down");
        assert_eq!(wrong.sold_out_display(), SoldOutDisplay::Show);
        assert_eq!(wrong.menu_refresh_secs(), DEFAULT_MENU_REFRESH_SECS);
        assert_eq!(
            wrong.guest_reads_per_window(),
            DEFAULT_GUEST_READS_PER_WINDOW
        );
        assert_eq!(wrong.staff_confirmation_required, Some(false));
    }

    #[test]
    fn the_order_status_settings_read_their_defaults_unless_set_in_range() {
        let empty = PublishedQr::default();
        assert!(empty.status_shows_reason());
        assert_eq!(
            (
                empty.status_poll_secs(),
                empty.status_stream_idle_secs(),
                empty.status_streams_per_store()
            ),
            (5, 300, 50)
        );
        let set: PublishedQr = serde_json::from_value(json!({
            "status_shows_reason": false,
            "status_poll_secs": 2,
            "status_stream_idle_secs": 60,
            "status_streams_per_store": 7
        }))
        .expect("the node parses");
        assert!(!set.status_shows_reason());
        assert_eq!(
            (
                set.status_poll_secs(),
                set.status_stream_idle_secs(),
                set.status_streams_per_store()
            ),
            (2, 60, 7)
        );
        let wrong: PublishedQr = serde_json::from_value(json!({
            "status_shows_reason": "no",
            "status_poll_secs": 0,
            "status_stream_idle_secs": 29,
            "status_streams_per_store": 10_001
        }))
        .expect("a wrong value takes nothing down");
        assert!(wrong.status_shows_reason());
        assert_eq!(
            (
                wrong.status_poll_secs(),
                wrong.status_stream_idle_secs(),
                wrong.status_streams_per_store()
            ),
            (5, 300, 50)
        );
    }

    #[test]
    fn the_guardrails_are_read_whatever_the_setting_beside_them_holds() {
        let broken =
            json!({ "staff_confirmation_required": false, "enabled": true, "table_order": 7 });
        assert!(serde_json::from_value::<PublishedQr>(broken.clone()).is_err());
        let guardrails = PublishedQr::guardrails(&broken).expect("an object");
        assert_eq!(guardrails.staff_confirmation_required, Some(false));
        assert_eq!(guardrails.enabled, Some(true));
        assert_eq!(guardrails.table_order(), TableOrder::Separate);

        for not_an_object in [json!([true, false]), json!(true), json!(null)] {
            assert_eq!(
                PublishedQr::guardrails(&not_an_object),
                None,
                "{not_an_object}"
            );
        }
    }

    /// ADR-0348: absent, wrong and out of bounds read as the default, and `0` never refuses.
    #[test]
    fn a_silent_stores_limit_has_bounds_and_an_off() {
        let read = |value: serde_json::Value| {
            serde_json::from_value::<PublishedQr>(json!({ "offline_after_secs": value }))
                .expect("a node reads whatever it carries")
                .offline_after_secs()
        };
        assert_eq!(PublishedQr::default().offline_after_secs(), Some(180));
        assert_eq!(read(json!(0)), None);
        assert_eq!(read(json!(600)), Some(600));
        for wrong in [json!(89), json!(3601), json!("90"), json!(null)] {
            assert_eq!(read(wrong.clone()), Some(180), "{wrong}");
        }
    }

    #[test]
    fn a_queued_orders_expiry_has_bounds_and_an_off() {
        let read = |value: serde_json::Value| {
            serde_json::from_value::<PublishedQr>(json!({ "queued_order_expiry_secs": value }))
                .expect("a node reads whatever it carries")
                .queued_order_expiry_secs()
        };
        assert_eq!(PublishedQr::default().queued_order_expiry_secs(), Some(60));
        assert_eq!(read(json!(0)), None);
        assert_eq!(read(json!(300)), Some(300));
        assert_eq!(read(json!(9)), Some(60));
    }
}
