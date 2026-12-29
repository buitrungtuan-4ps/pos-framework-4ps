// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store's schema and what has been applied of it
//! ([ADR-0350](../../../../docs/adr/0350-each-database-is-built-from-one-baseline-and-a-ledger-says-what-was-applied.md)).
//!
//! An empty database is built from the baseline and every file after it, and each file leaves a row in
//! `schema_ledger` in its own transaction. A start reads that table, and writes nothing when the database is
//! up to date. The multi-version jump of a store that was offline for weeks is the files it missed, in order.

use std::path::Path;

use pos_ports::{PortError, PortName};
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};
use sha2::{Digest as _, Sha256};

/// One file of the schema: its number, its name, and its SQL as built into this binary.
#[derive(Clone, Copy, Debug)]
struct SchemaFile {
    number: u32,
    name: &'static str,
    sql: &'static str,
}

/// The schema, in order. A new file is one entry at the end; a test holds this list to `migrations/`.
const FILES: &[SchemaFile] = &[SchemaFile {
    number: 1,
    name: "0001_baseline",
    sql: include_str!("../migrations/0001_baseline.sql"),
}];

const LEDGER: &str = "CREATE TABLE schema_ledger (
    number INTEGER NOT NULL PRIMARY KEY,
    name TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    applied_time TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
)";

/// Why the database could not be brought to this release's schema.
#[derive(Debug)]
pub(crate) enum SchemaError {
    /// It holds tables and no ledger, so it was built before the baseline. Nothing in it was touched.
    BeforeTheBaseline,
    /// A statement failed; the file it belongs to left nothing behind.
    Sql(rusqlite::Error),
}

impl From<rusqlite::Error> for SchemaError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

/// What a store's log says of a database from before the baseline.
pub(crate) const BEFORE_THE_BASELINE: &str = "this database holds tables and no schema ledger, so it was \
     built before the baseline (ADR-0350) and is not converted: move it away and start again with an \
     empty one";

impl SchemaFile {
    fn sha256(&self) -> String {
        use core::fmt::Write as _;
        Sha256::digest(self.sql.as_bytes()).iter().fold(
            String::with_capacity(64),
            |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            },
        )
    }
}

/// Brings the database to this release's schema: builds an empty one, applies what one behind has not
/// had, and leaves one that is level or ahead as it is.
///
/// A ledger that records another text for a file this binary holds does not stop it: a fault in a record
/// never closes a shop. [`built_from_another_text`] says so for the caller to log.
pub(crate) fn run(conn: &mut Connection) -> Result<(), SchemaError> {
    bring_up_to(conn, FILES)
}

fn bring_up_to(conn: &mut Connection, files: &[SchemaFile]) -> Result<(), SchemaError> {
    let exists =
        |conn: &Connection, sql: &str| conn.query_row(sql, [], |row| row.get::<_, bool>(0));
    let ledger = exists(
        conn,
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'schema_ledger')",
    )?;
    if !ledger
        && exists(
            conn,
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%')",
        )?
    {
        return Err(SchemaError::BeforeTheBaseline);
    }
    for (at, file) in files.iter().enumerate() {
        if (ledger || at > 0) && recorded(conn, file)?.is_some() {
            continue;
        }
        let tx = conn.transaction()?;
        if !ledger && at == 0 {
            tx.execute_batch(LEDGER)?;
        }
        tx.execute_batch(file.sql)?;
        tx.execute(
            "INSERT INTO schema_ledger (number, name, sha256) VALUES (?1, ?2, ?3)",
            params![file.number, file.name, file.sha256()],
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// The checksum the ledger holds for `file`.
fn recorded(conn: &Connection, file: &SchemaFile) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT sha256 FROM schema_ledger WHERE number = ?1",
        params![file.number],
        |row| row.get(0),
    )
    .optional()
}

/// The first schema file the database at `path` was built from another text of, if any.
///
/// # Errors
///
/// [`PortError::unavailable`] if the database cannot be read.
pub fn built_from_another_text(path: &Path) -> Result<Option<&'static str>, PortError> {
    let read = || -> rusqlite::Result<Option<&'static str>> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        for file in FILES {
            if recorded(&conn, file)?.is_some_and(|sha256| sha256 != file.sha256()) {
                return Ok(Some(file.name));
            }
        }
        Ok(None)
    };
    read().map_err(|error| {
        PortError::unavailable(PortName::EventStore, "could not read the schema ledger")
            .with_source(error)
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rusqlite::Connection;

    use super::{FILES, SchemaError, SchemaFile, bring_up_to, built_from_another_text, run};

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |row| row.get(0)).unwrap_or(-1)
    }

    const APPLIED: &str = "SELECT count(*) FROM schema_ledger";

    fn with_second(sql: &'static str) -> Vec<SchemaFile> {
        let mut files = FILES.to_vec();
        files.push(SchemaFile {
            number: 2,
            name: "0002_second",
            sql,
        });
        files
    }

    #[test]
    fn an_empty_database_is_built_once() {
        let mut conn = Connection::open_in_memory().expect("opens");
        run(&mut conn).expect("builds");
        assert_eq!(count(&conn, "SELECT count(*) FROM events"), 0);
        let changes = conn.total_changes();
        run(&mut conn).expect("a second start");
        assert_eq!(conn.total_changes(), changes, "writes nothing");
        assert_eq!(count(&conn, APPLIED), 1);
    }

    /// A release rolled back meets a ledger ahead of it, and one brought forward the files it missed; a
    /// file that fails leaves neither its tables nor a row.
    #[test]
    fn a_database_behind_is_brought_the_rest_and_one_ahead_is_left_alone() {
        let mut conn = Connection::open_in_memory().expect("opens");
        run(&mut conn).expect("builds");
        let broken = with_second("CREATE TABLE half_way (id INTEGER); SELECT no_such_function();");
        assert!(bring_up_to(&mut conn, &broken).is_err());
        let half = "SELECT count(*) FROM sqlite_schema WHERE name = 'half_way'";
        assert_eq!((count(&conn, half), count(&conn, APPLIED)), (0, 1));

        bring_up_to(&mut conn, &with_second("CREATE TABLE whole (id INTEGER);")).expect("applies");
        assert_eq!(count(&conn, APPLIED), 2);
        run(&mut conn).expect("the release before it starts");
        assert_eq!(count(&conn, APPLIED), 2);
    }

    #[test]
    fn a_database_from_before_the_baseline_is_refused_unchanged() {
        let mut conn = Connection::open_in_memory().expect("opens");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER)")
            .expect("an old store");
        assert!(matches!(
            run(&mut conn),
            Err(SchemaError::BeforeTheBaseline)
        ));
        assert_eq!(count(&conn, "SELECT count(*) FROM sqlite_schema"), 1);
    }

    /// A shop is not closed by a fault in a record.
    #[test]
    fn another_text_of_the_baseline_is_reported_and_the_store_opens() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("store.db");
        let mut conn = Connection::open(&path).expect("opens");
        run(&mut conn).expect("builds");
        assert_eq!(built_from_another_text(&path).expect("reads"), None);
        conn.execute("UPDATE schema_ledger SET sha256 = 'another'", [])
            .expect("another text");
        run(&mut conn).expect("opens");
        assert_eq!(
            built_from_another_text(&path).expect("reads"),
            Some("0001_baseline")
        );
    }

    #[test]
    fn the_list_is_the_directory_in_order() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut on_disk: Vec<String> = std::fs::read_dir(directory)
            .expect("the migrations directory is beside this crate")
            .map(|entry| entry.expect("a readable entry").path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
            .map(|path| {
                path.file_stem()
                    .expect("a stem")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        on_disk.sort();
        let listed: Vec<String> = FILES.iter().map(|file| file.name.to_owned()).collect();
        assert_eq!(listed, on_disk);
        for (file, number) in FILES.iter().zip(1..) {
            assert_eq!(file.number, number, "{}", file.name);
        }
    }
}
