// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert for backups that do not keep up
//! ([ADR-0388](../../../../docs/adr/0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md)
//! decision 6).
//!
//! The server's own cron copies the database to a second place, and `deploy/recovery/check.sh` writes what
//! it finds to the task `cloud_backup` each minute. That check going quiet, or never having run, is as bad
//! as its bad news.

use pos_proto::time::Timestamp;
use serde_json::{Value, json};

use super::model::{AlertKind, AlertSeverity, FiringAlert};
use crate::health::TaskHealth;

/// The task `deploy/recovery/check.sh` writes.
pub const CLOUD_BACKUP: &str = "cloud_backup";

/// How long the check may be silent, in milliseconds: it runs each minute.
pub const SILENT_AFTER_MS: i64 = 5 * 60 * 1_000;

/// Whether a cloud whose database nobody copies says so, when its configuration does not say.
#[must_use]
pub const fn expected_by_default() -> bool {
    true
}

/// What a reason the check gives means, in words.
fn words(reason: &str) -> &str {
    match reason {
        "remote_refused" => "the second place is not set, or is not encrypted",
        "not_archiving" => "the database's log is not being kept",
        "no_base_backup" => "there is no base backup",
        "base_backup_old" => "the last base backup is too old",
        "wal_waiting" | "shipping_stopped" => "the database's log is not leaving the server",
        "another_server_took_over" => "another server was recovered from this one: stop this one",
        "copy_differs" => "the second place holds other contents under the same name",
        "objects_not_copied" => "pictures and archives are not leaving the server",
        "objects_not_restored" => {
            "pictures and archives have not been brought back: run recovery/objects.sh restore"
        }
        "objects_vanished" => {
            "many pictures and archives are gone from this server at once; their copy was left as it is"
        }
        "standby_lost" => {
            "the second server is gone and changes are refused: bring it back, or run server.sh alone"
        }
        "drill_old" => "no drill has recovered the copies lately",
        "disk_filling" => "the database's disk is filling up",
        "archiving_fails" => "PostgreSQL cannot keep its log",
        "database_down" => "the database does not run",
        "einvoices_held" => "e-invoices are held after a recovery until an operator releases them",
        other => other,
    }
}

/// The alert, when the copies of the cloud's database do not keep up. Pure.
#[must_use]
pub fn backup_behind(health: &[TaskHealth], now: Timestamp) -> Option<FiringAlert> {
    let fire = |summary: String, detail: Value| {
        FiringAlert::new(
            AlertKind::BackupBehind,
            None,
            String::new(),
            summary,
            detail,
        )
    };
    let Some(row) = health.iter().find(|row| row.task == CLOUD_BACKUP) else {
        // Nobody set it up, which is a decision still to be made rather than something that broke.
        let summary = "The cloud's database is not copied to a second place".to_owned();
        return Some(
            fire(summary, json!({ "reasons": ["not_installed"] }))
                .at_severity(AlertSeverity::Warning),
        );
    };
    let last_ms = row.last_tick_at.as_milliseconds_since_epoch();
    if now.as_milliseconds_since_epoch().saturating_sub(last_ms) > SILENT_AFTER_MS {
        return Some(fire(
            "The check of the cloud's backups has stopped".to_owned(),
            json!({ "reasons": ["check_silent"], "last_tick_at_ms": last_ms }),
        ));
    }
    if row.detail.get("ok").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let reasons: Vec<&str> = row
        .detail
        .get("reasons")
        .and_then(Value::as_array)
        .map(|all| all.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let said: Vec<&str> = reasons.iter().copied().map(words).collect();
    Some(fire(
        format!("The cloud's backups do not keep up: {}", said.join("; ")),
        json!({ "reasons": reasons, "disk_pct": row.detail.get("disk_pct") }),
    ))
}

#[cfg(test)]
mod tests {
    use super::{CLOUD_BACKUP, SILENT_AFTER_MS, backup_behind};
    use crate::alerts::model::AlertSeverity;
    use crate::health::TaskHealth;
    use pos_proto::time::Timestamp;
    use serde_json::{Value, json};

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(ms).unwrap()
    }

    fn check(detail: Value) -> [TaskHealth; 1] {
        [TaskHealth {
            task: CLOUD_BACKUP.to_owned(),
            last_tick_at: at(1_000),
            detail,
        }]
    }

    #[test]
    fn copies_that_keep_up_are_quiet_until_the_check_is() {
        let good = check(json!({ "ok": true, "reasons": [] }));
        assert_eq!(backup_behind(&good, at(61_000)), None);
        let silent = backup_behind(&good, at(1_001 + SILENT_AFTER_MS)).unwrap();
        assert_eq!(silent.severity, AlertSeverity::Critical);
        assert_eq!(silent.detail["reasons"], json!(["check_silent"]));
    }

    #[test]
    fn what_is_behind_is_said_in_words() {
        let bad = check(json!({ "ok": false, "disk_pct": 91,
            "reasons": ["wal_waiting", "disk_filling"] }));
        let alert = backup_behind(&bad, at(2_000)).unwrap();
        assert_eq!(
            alert.summary,
            "The cloud's backups do not keep up: the database's log is not leaving the server; \
             the database's disk is filling up"
        );
        assert_eq!(alert.tenant_id, None);
    }

    #[test]
    fn a_cloud_nobody_copies_says_so() {
        let alert = backup_behind(&[], at(2_000)).unwrap();
        assert_eq!(alert.severity, AlertSeverity::Warning);
    }
}
