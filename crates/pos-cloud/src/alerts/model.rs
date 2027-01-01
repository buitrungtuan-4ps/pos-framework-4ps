// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert domain model ([ADR-0073](../../../../docs/adr/0073-alerting.md)): the kinds of operational
//! condition the engine watches, their severity, and the [`FiringAlert`] the pure evaluator produces.
//!
//! These types carry no I/O. The evaluator ([`super::eval`]) turns a read-model snapshot into a set of
//! `FiringAlert`s; the alert store (slice 2) persists them with an open→resolved lifecycle.

use pos_proto::ids::TenantId;

/// How serious an alert is. Ordered least-to-most so the console can sort most-severe first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    /// Informational — worth surfacing, not acting on immediately.
    Info,
    /// Something is wrong and needs attention, but the fleet is still serving.
    Warning,
    /// Serving or data integrity is at risk — act now.
    Critical,
}

impl AlertSeverity {
    /// The stable wire/storage token (matches the serde representation).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    /// Parses the token produced by [`AlertSeverity::as_str`]; unknown tokens fall back to `Warning`
    /// so a stored row with an unexpected value is never dropped.
    #[must_use]
    pub fn parse(token: &str) -> Self {
        match token {
            "info" => Self::Info,
            "critical" => Self::Critical,
            _ => Self::Warning,
        }
    }
}

/// The kind of operational condition an alert reports. Each kind has a stable id (the wire/storage
/// token and the dedup-key namespace), a default severity, and whether it is server-wide (no tenant)
/// or scoped to one tenant's store/endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    /// A store has not checked in within the offline threshold.
    StoreOffline,
    /// A store's relay queue is backed up — too many, or too old, unreported orders.
    RelayBacklog,
    /// A webhook endpoint auto-disabled after repeated delivery failures.
    WebhookDisabled,
    /// The rollup projector loop is stale or reporting failures.
    ProjectorUnhealthy,
    /// The store→cloud JetStream is near its configured capacity.
    JetstreamCapacity,
    /// A store's print agent is holding a ticket nobody has printed
    /// ([ADR-0112](../../../../docs/adr/0112-print-agents.md)).
    PrintAgentStalled,
    /// Recomputing a store's chained log found it disagreeing with itself — a fork or a broken link
    /// ([ADR-0132](../../../../docs/adr/0132-the-cloud-recomputes-the-chain-it-holds.md) decision 5).
    ///
    /// Never clears by itself: a broken chain does not heal, so the alert stays
    /// open until a person acknowledges it ([`AlertKind::clears_itself`]).
    ChainBroken,
    /// A store's e-invoice is not with the provider and its deadline is near or past
    /// ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)
    /// decision 4). Clears once every such invoice is submitted.
    EInvoiceOverdue,
    /// A store's database volume is running out of room
    /// ([ADR-0284](../../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)).
    /// A warning, critical below half of either threshold; clears once space is back.
    StoreDiskLow,
    /// A store runs a release without the rules of its own country, so it sells under none
    /// ([ADR-0390](../../../../docs/adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)
    /// decision 3). Clears once it runs one that has them.
    CountryNotCarried,
    /// Events of a store arrived after ones with higher ids
    /// ([ADR-0349](../../../../docs/adr/0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md)
    /// decision 6). Clears 24 hours after the last one.
    EventsArrivedLate,
    /// Orders for a store were removed from the queue still waiting: nobody served them
    /// ([ADR-0367](../../../../docs/adr/0367-a-queued-orders-content-is-dropped-once-the-store-has-answered.md)
    /// decision 2). Clears 24 hours after the last.
    OrdersUnserved,
    /// Orders from delivery vendors or partners expired while their store was away, or a vendor was never
    /// told of a refusal
    /// ([ADR-0377](../../../../docs/adr/0377-a-vendor-or-partner-order-the-store-was-not-handed-expires.md)
    /// decision 8). Clears 24 hours after the last.
    OrdersExpired,
    /// The cloud is short of events a store committed, and the store can no longer send them again
    /// ([ADR-0381](../../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)
    /// decision 6). Clears once a comparison finds no such day, or a person acknowledged each with a reason.
    EventsMissing,
    /// A closed day's figures are not what the log gives
    /// ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
    /// decision 8). Clears once each such day is found equal, or a person acknowledged it with a reason.
    ReportsDiffer,
    /// A store sent again events the cloud had lost. Its reports count each once
    /// ([ADR-0384](../../../../docs/adr/0384-a-report-counts-an-event-once-by-its-id.md)). Stays until a
    /// person closes it: that the cloud lost them is for a person to look into.
    EventsResent,
    /// The copies of the cloud's own database do not keep up, or there are none
    /// ([ADR-0388](../../../../docs/adr/0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md)
    /// decision 6). Clears once they do.
    BackupBehind,
}

impl AlertKind {
    /// Every alert kind, in declaration order.
    pub const ALL: &'static [Self] = &[
        Self::StoreOffline,
        Self::RelayBacklog,
        Self::WebhookDisabled,
        Self::ProjectorUnhealthy,
        Self::JetstreamCapacity,
        Self::PrintAgentStalled,
        Self::ChainBroken,
        Self::EInvoiceOverdue,
        Self::StoreDiskLow,
        Self::CountryNotCarried,
        Self::EventsArrivedLate,
        Self::OrdersUnserved,
        Self::OrdersExpired,
        Self::EventsMissing,
        Self::ReportsDiffer,
        Self::EventsResent,
        Self::BackupBehind,
    ];

    /// The stable wire/storage token (matches the serde representation).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StoreOffline => "store_offline",
            Self::RelayBacklog => "relay_backlog",
            Self::WebhookDisabled => "webhook_disabled",
            Self::ProjectorUnhealthy => "projector_unhealthy",
            Self::JetstreamCapacity => "jetstream_capacity",
            Self::PrintAgentStalled => "print_agent_stalled",
            Self::ChainBroken => "chain_broken",
            Self::EInvoiceOverdue => "einvoice_overdue",
            Self::StoreDiskLow => "store_disk_low",
            Self::CountryNotCarried => "country_not_carried",
            Self::EventsArrivedLate => "events_arrived_late",
            Self::OrdersUnserved => "orders_unserved",
            Self::OrdersExpired => "orders_expired",
            Self::EventsMissing => "events_missing",
            Self::ReportsDiffer => "reports_differ",
            Self::EventsResent => "events_resent",
            Self::BackupBehind => "backup_behind",
        }
    }

    /// Parses the token produced by [`AlertKind::as_str`], or `None` for an unknown token.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.as_str() == token)
    }

    /// The severity a firing alert of this kind carries unless the evaluator overrides it.
    #[must_use]
    pub const fn default_severity(self) -> AlertSeverity {
        match self {
            Self::StoreOffline
            | Self::RelayBacklog
            | Self::WebhookDisabled
            | Self::StoreDiskLow
            | Self::EventsArrivedLate
            | Self::OrdersUnserved
            | Self::OrdersExpired
            | Self::EventsResent => AlertSeverity::Warning,
            // Critical, and unlike `StoreOffline` it does not vary with where the edge runs.
            // ADR-0110 established that a stale heartbeat means different things in different
            // placements — an in-store box gone quiet is very likely still taking money. A stalled
            // print agent does not admit that reading: in every placement it means paper that was
            // promised is not coming and the kitchen has not been told.
            // A chain break is a store's books disagreeing with themselves: data integrity, by
            // definition. So are the cloud's books short of a day's events.
            Self::ProjectorUnhealthy
            | Self::JetstreamCapacity
            | Self::PrintAgentStalled
            | Self::ChainBroken
            | Self::EInvoiceOverdue
            | Self::EventsMissing
            | Self::CountryNotCarried
            | Self::ReportsDiffer
            | Self::BackupBehind => AlertSeverity::Critical,
        }
    }

    /// Whether this kind is a server-wide condition (no owning tenant) rather than scoped to a
    /// tenant's store or endpoint.
    #[must_use]
    pub const fn is_server_wide(self) -> bool {
        matches!(
            self,
            Self::ProjectorUnhealthy | Self::JetstreamCapacity | Self::BackupBehind
        )
    }

    /// Whether the evaluator resolves an open alert of this kind once its condition stops firing.
    ///
    /// True for every kind but [`AlertKind::ChainBroken`] and [`AlertKind::EventsResent`]. A store coming back online *is* the
    /// offline alert's answer; nothing a store does afterwards un-breaks its chain, so that alert
    /// closes only when a person acknowledges (or resolves) it from the console.
    #[must_use]
    pub const fn clears_itself(self) -> bool {
        !matches!(self, Self::ChainBroken | Self::EventsResent)
    }
}

/// One firing condition, as the pure evaluator reports it. The store turns this into (or refreshes)
/// an open alert row, keyed by `(tenant_id, kind, dedup_key)`.
///
/// `dedup_key` scopes the alert within its kind: a store id for a store-scoped condition, an endpoint
/// id for a webhook one, empty for a server-wide singleton. `detail` is a small JSON object of the
/// numbers behind the alert (counts, ages, a version) — never a payload or PII.
#[derive(Debug, Clone, PartialEq)]
pub struct FiringAlert {
    /// The condition kind.
    pub kind: AlertKind,
    /// The owning tenant, or `None` for a server-wide alert.
    pub tenant_id: Option<TenantId>,
    /// The dedup key within the kind (store id, endpoint id, or empty for a singleton).
    pub dedup_key: String,
    /// The alert's severity.
    pub severity: AlertSeverity,
    /// A one-line human summary (already composed; not localized — the console localizes by `kind`).
    pub summary: String,
    /// The numbers behind the alert, as a small JSON object.
    pub detail: serde_json::Value,
}

impl FiringAlert {
    /// A firing alert of `kind` with its default severity.
    #[must_use]
    pub fn new(
        kind: AlertKind,
        tenant_id: Option<TenantId>,
        dedup_key: impl Into<String>,
        summary: impl Into<String>,
        detail: serde_json::Value,
    ) -> Self {
        Self {
            kind,
            tenant_id,
            dedup_key: dedup_key.into(),
            severity: kind.default_severity(),
            summary: summary.into(),
            detail,
        }
    }

    /// The same alert at a different severity — the override
    /// [`AlertKind::default_severity`] documents.
    ///
    /// Used by the store-offline rule, where the condition is one kind but its urgency depends on
    /// where the store's edge runs
    /// ([ADR-0110](../../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)): the same silence
    /// means "probably still selling, and we cannot see it" from a shop-floor box, and "not selling"
    /// from a hosted one.
    #[must_use]
    pub fn at_severity(mut self, severity: AlertSeverity) -> Self {
        self.severity = severity;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{AlertKind, AlertSeverity};

    #[test]
    fn kind_tokens_round_trip_and_are_distinct() {
        let mut seen = std::collections::BTreeSet::new();
        for kind in AlertKind::ALL {
            let token = kind.as_str();
            assert!(seen.insert(token), "duplicate kind token {token}");
            assert_eq!(AlertKind::parse(token), Some(*kind));
            // The token is lower snake_case.
            assert!(
                token.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "{token} is not lower snake_case"
            );
        }
        assert_eq!(AlertKind::parse("nope"), None);
    }

    #[test]
    fn severity_tokens_round_trip_and_order_by_urgency() {
        for severity in [
            AlertSeverity::Info,
            AlertSeverity::Warning,
            AlertSeverity::Critical,
        ] {
            assert_eq!(AlertSeverity::parse(severity.as_str()), severity);
        }
        assert!(AlertSeverity::Critical > AlertSeverity::Warning);
        assert!(AlertSeverity::Warning > AlertSeverity::Info);
        // Unknown tokens fall back to Warning, never dropped.
        assert_eq!(AlertSeverity::parse("bogus"), AlertSeverity::Warning);
    }

    #[test]
    fn server_wide_kinds_are_exactly_the_infrastructure_ones() {
        assert!(AlertKind::ProjectorUnhealthy.is_server_wide());
        assert!(AlertKind::JetstreamCapacity.is_server_wide());
        assert!(!AlertKind::StoreOffline.is_server_wide());
        assert!(!AlertKind::RelayBacklog.is_server_wide());
        assert!(!AlertKind::WebhookDisabled.is_server_wide());
        assert!(!AlertKind::ChainBroken.is_server_wide());
    }

    #[test]
    fn a_chain_break_and_events_sent_again_wait_for_a_person() {
        for kind in AlertKind::ALL {
            assert_eq!(
                kind.clears_itself(),
                !matches!(kind, AlertKind::ChainBroken | AlertKind::EventsResent),
                "{kind:?}"
            );
        }
        assert_eq!(
            AlertKind::ChainBroken.default_severity(),
            AlertSeverity::Critical
        );
    }
}
