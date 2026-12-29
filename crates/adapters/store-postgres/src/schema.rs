// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's schema and what has been applied of it
//! ([ADR-0350](../../../../docs/adr/0350-each-database-is-built-from-one-baseline-and-a-ledger-says-what-was-applied.md)).
//!
//! An empty database is built from the baseline and every file after it, and each file leaves a row in
//! `schema_ledger` in its own transaction. A start therefore reads one table and, on a database that is up
//! to date, writes nothing.

use deadpool_postgres::ClientWrapper;
use pos_ports::{PortError, PortName};
use sha2::{Digest as _, Sha256};

use crate::store::unavailable;

/// One file of the schema: its number, its name, and its SQL as built into this binary.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SchemaFile {
    pub(crate) number: i32,
    pub(crate) name: &'static str,
    pub(crate) sql: &'static str,
}

macro_rules! file {
    ($number:literal, $name:literal) => {
        SchemaFile {
            number: $number,
            name: $name,
            sql: include_str!(concat!("../migrations/", $name, ".sql")),
        }
    };
}

/// The schema, in order. A new file is one line at the end; a test holds this list to `migrations/`.
pub(crate) const FILES: &[SchemaFile] = &[file!(1, "0001_baseline")];

/// The ledger, made in the baseline's own transaction. The cloud's own role reads and writes it; a
/// tenant-scoped session is granted nothing.
const LEDGER: &str = "CREATE TABLE schema_ledger ( \
     number int PRIMARY KEY, \
     name text NOT NULL, \
     sha256 text NOT NULL, \
     applied_time timestamptz NOT NULL DEFAULT now())";

/// What a database built before the baseline is told. Nothing in it was touched.
const BEFORE_THE_BASELINE: &str = "this database holds tables and no schema ledger, so it was built \
     before the baseline (ADR-0350) and is not converted: empty it and start again";

impl SchemaFile {
    /// The checksum the ledger keeps.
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

/// Brings the database to `files`: builds an empty one, applies what one behind has not had, and leaves
/// one that is level or ahead as it is. A database ahead was brought there by a newer release; files only
/// add, so this release runs on it.
///
/// # Errors
///
/// [`PortError::failed_precondition`] for a database from before the baseline, and for one whose ledger
/// records another text for a file this binary holds: neither is changed.
/// [`PortError::unavailable`] if a statement fails; the file it belongs to leaves nothing behind.
pub(crate) async fn bring_up_to(
    client: &mut ClientWrapper,
    files: &[SchemaFile],
) -> Result<(), PortError> {
    let applied = applied(client).await?;
    for file in files {
        match applied.iter().find(|(number, _)| *number == file.number) {
            Some((_, sha256)) if *sha256 == file.sha256() => {}
            Some(_) => {
                return Err(refused(&format!(
                    "the database was built from another text of {}: before launch, empty it and start \
                     again (ADR-0350)",
                    file.name
                )));
            }
            None => apply(client, file, applied.is_empty() && file.number == 1).await?,
        }
    }
    Ok(())
}

/// The ledger's rows, or none for an empty database.
async fn applied(client: &ClientWrapper) -> Result<Vec<(i32, String)>, PortError> {
    let state = client
        .query_one(
            "SELECT to_regclass('public.schema_ledger') IS NOT NULL, \
             EXISTS (SELECT 1 FROM pg_class WHERE relnamespace = 'public'::regnamespace \
                     AND relkind IN ('r', 'p'))",
            &[],
        )
        .await
        .map_err(unavailable)?;
    let (ledger, tables): (bool, bool) = (state.get(0), state.get(1));
    if !ledger {
        return if tables {
            Err(refused(BEFORE_THE_BASELINE))
        } else {
            Ok(Vec::new())
        };
    }
    let rows = client
        .query(
            "SELECT number, sha256 FROM schema_ledger ORDER BY number",
            &[],
        )
        .await
        .map_err(unavailable)?;
    Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
}

/// Applies one file and its ledger row in one transaction, the ledger itself with the first.
async fn apply(
    client: &mut ClientWrapper,
    file: &SchemaFile,
    first: bool,
) -> Result<(), PortError> {
    let transaction = client.transaction().await.map_err(unavailable)?;
    if first {
        transaction
            .batch_execute(LEDGER)
            .await
            .map_err(unavailable)?;
    }
    transaction
        .batch_execute(file.sql)
        .await
        .map_err(unavailable)?;
    transaction
        .execute(
            "INSERT INTO schema_ledger (number, name, sha256) VALUES ($1, $2, $3)",
            &[&file.number, &file.name, &file.sha256()],
        )
        .await
        .map_err(unavailable)?;
    transaction.commit().await.map_err(unavailable)
}

fn refused(message: &str) -> PortError {
    PortError::failed_precondition(PortName::EventStore, message)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::FILES;

    /// A file in `migrations/` that no start applies is a document, not a migration; and the order is the
    /// numbering, from 1 with no gap.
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
            assert!(
                file.name.starts_with(&format!("{number:04}_")),
                "{}",
                file.name
            );
        }
    }
}

/// The cases that need more files than the schema has: they run on a database of their own.
#[cfg(all(test, feature = "integration"))]
mod live_tests {
    use super::{FILES, SchemaFile, bring_up_to};
    use crate::PostgresStore;

    async fn tables(
        client: &deadpool_postgres::Object,
        named: &str,
    ) -> Result<i64, tokio_postgres::Error> {
        let row = client
            .query_one(
                "SELECT count(*) FROM pg_class WHERE relname = $1",
                &[&named],
            )
            .await?;
        row.try_get(0)
    }

    /// A database one release behind is given what it has not had, once; a file that fails leaves neither
    /// its tables nor a row, and the start after it is put right tries again.
    #[tokio::test]
    async fn a_database_behind_is_brought_the_rest_and_a_failed_file_leaves_nothing() {
        let shared =
            std::env::var("DATABASE_URL").expect("DATABASE_URL, for the `integration` feature");
        let admin = PostgresStore::connect(&shared).expect("a pool");
        let admin = admin.pool.get().await.expect("connect");
        let name = format!("ledger_{}", std::process::id());
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .await
            .expect("clear");
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .expect("create");

        let store = PostgresStore::connect(&format!("{shared} dbname={name}")).expect("a pool");
        let mut client = store.pool.get().await.expect("connect");
        bring_up_to(&mut client, FILES).await.expect("the baseline");
        let second = |sql| {
            let mut files = FILES.to_vec();
            files.push(SchemaFile {
                number: 2,
                name: "0002_second",
                sql,
            });
            files
        };
        let broken = second("CREATE TABLE half_way (id int); SELECT no_such_function()");
        assert!(bring_up_to(&mut client, &broken).await.is_err());
        assert_eq!(tables(&client, "half_way").await.expect("read"), 0);

        let good = second("CREATE TABLE whole (id int)");
        bring_up_to(&mut client, &good).await.expect("the second");
        bring_up_to(&mut client, &good)
            .await
            .expect("nothing to do");
        assert_eq!(tables(&client, "whole").await.expect("read"), 1);

        drop(client);
        drop(store);
        admin
            .batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)"))
            .await
            .expect("drop");
    }
}
