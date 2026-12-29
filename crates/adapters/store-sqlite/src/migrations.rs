// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The migration runner (ADR-0017): forward-only, numbered SQL files, applied in order.
//!
//! A loop, not a framework. Each file whose number is greater than the database's recorded version
//! runs in its own transaction and is recorded in `schema_migrations`. A file that fails leaves the
//! version one behind, so the next boot resumes at the first unapplied file — the multi-version jump
//! a store that was offline for weeks makes is just more iterations.
//!
//! The files themselves are immutable once merged; `cargo xtask migrations` refuses an edit to a
//! shipped file or a destructive statement. Adding a schema change is a new numbered file, never an
//! edit here.

use rusqlite::Connection;

/// Every migration, in order, embedded at build time. A new schema change appends a `(version, sql)`
/// pair pointing at a new file — the existing entries are never edited.
const MIGRATIONS: &[(u32, &str)] = &[
    (1, include_str!("../migrations/0001_event_store.sql")),
    (2, include_str!("../migrations/0002_receipt_counter.sql")),
    (3, include_str!("../migrations/0003_queue_counter.sql")),
    (4, include_str!("../migrations/0004_intake_ledger.sql")),
    (5, include_str!("../migrations/0005_device_registry.sql")),
    (6, include_str!("../migrations/0006_ota_state.sql")),
    (7, include_str!("../migrations/0007_subjects.sql")),
    (8, include_str!("../migrations/0008_lease.sql")),
    (9, include_str!("../migrations/0009_print_jobs.sql")),
    (10, include_str!("../migrations/0010_print_agents.sql")),
    (11, include_str!("../migrations/0011_admitted_by.sql")),
    (
        12,
        include_str!("../migrations/0012_applied_revocations.sql"),
    ),
    (13, include_str!("../migrations/0013_event_chain.sql")),
    (
        14,
        include_str!("../migrations/0014_unchained_events_index.sql"),
    ),
    (15, include_str!("../migrations/0015_chain_checkpoint.sql")),
    (16, include_str!("../migrations/0016_subject_expiry.sql")),
    (17, include_str!("../migrations/0017_outbox_event_type.sql")),
    (18, include_str!("../migrations/0018_invoice_counters.sql")),
];

/// Applies every migration the database has not yet seen.
///
/// # Errors
///
/// Any `rusqlite` error from creating the ledger table, reading the current version, or applying a
/// migration.
pub(crate) fn run(conn: &mut Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version      INTEGER PRIMARY KEY,
            applied_time TEXT NOT NULL
        );",
    )?;

    let current: u32 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;

    for &(version, sql) in MIGRATIONS {
        if version > current {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_time) VALUES (?1, datetime('now'))",
                rusqlite::params![version],
            )?;
            tx.commit()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::run;

    fn shown(value: rusqlite::types::Value) -> String {
        if let rusqlite::types::Value::Text(text) = value {
            text
        } else {
            format!("{value:?}")
        }
    }

    /// Every table, column, index and reference of a database, one line per fact, the runner's own table
    /// left out.
    fn facts(conn: &Connection) -> rusqlite::Result<Vec<String>> {
        let read = |sql: &str| -> rusqlite::Result<Vec<String>> {
            let mut statement = conn.prepare(sql)?;
            let columns = statement.column_count();
            let rows = statement.query_map([], |row| {
                (0..columns)
                    .map(|at| row.get::<_, rusqlite::types::Value>(at).map(shown))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })?;
            rows.map(|row| row.map(|cells| cells.join(" "))).collect()
        };
        let tables = "SELECT name FROM sqlite_schema WHERE type = 'table' \
                      AND name NOT LIKE 'sqlite_%' AND name <> 'schema_migrations'";
        let mut lines = Vec::new();
        for (what, query) in [
            (
                "table",
                format!("SELECT name, wr, strict FROM pragma_table_list WHERE name IN ({tables})"),
            ),
            (
                "column",
                format!("SELECT t.name, c.* FROM ({tables}) t, pragma_table_xinfo(t.name) c"),
            ),
            (
                "index",
                format!(
                    "SELECT t.name, i.name, i.\"unique\", i.origin, i.partial \
                     FROM ({tables}) t, pragma_index_list(t.name) i"
                ),
            ),
            (
                "index column",
                format!(
                    "SELECT i.name, c.* FROM ({tables}) t, pragma_index_list(t.name) i, \
                     pragma_index_xinfo(i.name) c"
                ),
            ),
            (
                "reference",
                format!("SELECT t.name, f.* FROM ({tables}) t, pragma_foreign_key_list(t.name) f"),
            ),
        ] {
            lines.extend(read(&query)?.into_iter().map(|row| format!("{what} {row}")));
        }
        // What the pragmas do not say: a partial index's condition, a trigger, a view.
        let written = read(
            "SELECT type, name, sql FROM sqlite_schema \
             WHERE type IN ('index', 'trigger', 'view') AND sql IS NOT NULL",
        )?;
        lines.extend(written.iter().map(|sql| {
            sql.lines()
                .map(|line| line.split("--").next().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" ")
                .replace("IF NOT EXISTS ", "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        }));
        lines.sort();
        Ok(lines)
    }

    /// The baseline of ADR-0350 builds what the migration files build, and they leave no row behind.
    #[test]
    fn the_baseline_builds_what_the_replay_builds() {
        let mut replayed = Connection::open_in_memory().expect("opens");
        run(&mut replayed).expect("every migration applies");
        let built = Connection::open_in_memory().expect("opens");
        built
            .execute_batch(include_str!("../baseline/0001_baseline.sql"))
            .expect("the baseline applies");
        let expected = facts(&replayed).expect("reads");
        assert!(expected.len() > 200, "{}", expected.len());
        assert_eq!(facts(&built).expect("reads"), expected);
        let rows: i64 = replayed
            .query_row(
                "SELECT (SELECT count(*) FROM events) + (SELECT count(*) FROM receipt_counter) \
                 + (SELECT count(*) FROM chain_checkpoint) + (SELECT count(*) FROM invoice_counters)",
                [],
                |row| row.get(0),
            )
            .expect("counts");
        assert_eq!(rows, 0);
    }
}
