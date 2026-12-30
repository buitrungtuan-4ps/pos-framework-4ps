// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Store archives ([ADR-0124](../../../../docs/adr/0124-a-store-that-can-be-restored.md)) and update artifacts.
//!
//! An artifact is a version of the *software*: a signed edge binary
//! ([ADR-0088](../../../../docs/adr/0088-ota-artifact-hosting.md)). A release of *configuration*
//! ([ADR-0125](../../../../docs/adr/0125-a-release-is-one-decision-many-writes.md)) is in `scheduled`.

use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use store_postgres::{
    ExpiredArchiveRow, PostgresArchives, PostgresArtifacts, ReleaseArtifactRow, StoreArchiveRow,
};

use crate::archive::{ArchiveStore, ArchiveStoreError, ExpiredArchive, StoreArchive};
use crate::ota::{
    ArtifactStore, ArtifactStoreError, RecordOutcome, ReleaseArtifact, TargetTriple, admit_artifact,
};

/// The OTA release registry over PostgreSQL ([ADR-0088](../../../../docs/adr/0088-ota-artifact-hosting.md),
/// roadmap-v3 slice R2).
///
/// The immutability rule is [`admit_artifact`]'s, consulted here with the digest the table already
/// holds — so the registry and the rule cannot drift, and the refusal a re-upload gets is the one the
/// unit tests pin rather than a second copy of it written in SQL.
impl ArtifactStore for PostgresArtifacts {
    async fn record_artifact(
        &self,
        artifact: &ReleaseArtifact,
    ) -> Result<RecordOutcome, ArtifactStoreError> {
        let target = artifact.target.to_string();
        let stored = self
            .stored_digest(&artifact.release, &target)
            .await
            .map_err(|error| ArtifactStoreError::unavailable(error.to_string()))?;
        let outcome = admit_artifact(stored.as_deref(), artifact)?;
        if outcome == RecordOutcome::AlreadyRecorded {
            return Ok(outcome);
        }
        self.insert_artifact(&ReleaseArtifactRow {
            release: artifact.release.clone(),
            target,
            size_bytes: artifact.size_bytes,
            sha256: artifact.sha256.clone(),
            recorded_at: artifact.recorded_at.as_milliseconds_since_epoch(),
        })
        .await
        .map_err(|error| ArtifactStoreError::unavailable(error.to_string()))?;
        Ok(outcome)
    }

    async fn find_artifact(
        &self,
        release: &str,
        target: &TargetTriple,
    ) -> Result<Option<ReleaseArtifact>, ArtifactStoreError> {
        // Fully qualified deliberately: the inherent method and this trait method share a name, and
        // resolution silently prefers the inherent one. Spelling it out means renaming the inherent
        // method is a compile error rather than an infinite recursion.
        let row = PostgresArtifacts::find_artifact(self, release, target.as_str())
            .await
            .map_err(|error| ArtifactStoreError::unavailable(error.to_string()))?;
        row.map(release_artifact_from_row).transpose()
    }

    async fn list_artifacts(
        &self,
        release: &str,
    ) -> Result<Vec<ReleaseArtifact>, ArtifactStoreError> {
        // Fully qualified for the same reason, and more sharply: the inherent `list_artifacts` has
        // the *identical* signature to this one, so a bare `self.list_artifacts(release)` would
        // recurse forever the moment the inherent method went away.
        let rows = PostgresArtifacts::list_artifacts(self, release)
            .await
            .map_err(|error| ArtifactStoreError::unavailable(error.to_string()))?;
        rows.into_iter().map(release_artifact_from_row).collect()
    }
}

/// Rehydrates a stored row into a [`ReleaseArtifact`].
///
/// A target or timestamp that no longer parses means the row was written by something that did not
/// go through this seam, so it is reported as a registry failure rather than skipped — a release the
/// cloud cannot describe must not silently look like a release that was never uploaded.
fn release_artifact_from_row(
    row: ReleaseArtifactRow,
) -> Result<ReleaseArtifact, ArtifactStoreError> {
    let target = TargetTriple::parse(&row.target).map_err(|error| {
        ArtifactStoreError::unavailable(format!("a stored release target is invalid: {error}"))
    })?;
    let recorded_at = Timestamp::from_milliseconds_since_epoch(row.recorded_at).map_err(|_| {
        ArtifactStoreError::unavailable("a stored release recorded_at is out of range")
    })?;
    Ok(ReleaseArtifact {
        release: row.release,
        target,
        size_bytes: row.size_bytes,
        sha256: row.sha256,
        recorded_at,
    })
}

/// The store-archive registry over PostgreSQL.
///
/// Thinner than most seams here, because most of what a seam usually does — turn a stored string
/// into a domain type — must **not** happen for the key. It crosses as the wrapped text it is
/// stored as, and only `crate::archive`, which holds the box's `ArchiveSecret`, turns it into a
/// key. Keeping the unwrap out of this file is what makes "the database never sees a usable key" a
/// property of the layering (ADR-0124 Amendment 1).
impl ArchiveStore for PostgresArchives {
    async fn wrapped_key(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<String>, ArchiveStoreError> {
        // Fully qualified: the inherent method and this trait method share a name and signature,
        // and resolution silently prefers the inherent one — so a bare call would recurse forever
        // the day the inherent method is renamed.
        PostgresArchives::wrapped_key(self, &tenant.to_string(), &store.to_string())
            .await
            .map_err(|error| archive_unavailable(&error))
    }

    async fn adopt_key(
        &self,
        tenant: TenantId,
        store: StoreId,
        wrapped: &str,
        minted_at: i64,
    ) -> Result<String, ArchiveStoreError> {
        PostgresArchives::adopt_key(
            self,
            &tenant.to_string(),
            &store.to_string(),
            wrapped,
            minted_at,
        )
        .await
        .map_err(|error| archive_unavailable(&error))
    }

    async fn record_archive(
        &self,
        tenant: TenantId,
        archive: &StoreArchive,
    ) -> Result<(), ArchiveStoreError> {
        PostgresArchives::record_archive(
            self,
            &tenant.to_string(),
            &StoreArchiveRow {
                store_id: archive.store_id.to_string(),
                taken_at: archive.taken_at,
                object_key: archive.object_key.clone(),
                size_bytes: archive.size_bytes,
                sha256: archive.sha256.clone(),
                received_at: archive.received_at,
            },
        )
        .await
        .map_err(|error| archive_unavailable(&error))
    }

    async fn list_archives(
        &self,
        tenant: TenantId,
        store: StoreId,
        limit: i64,
    ) -> Result<Vec<StoreArchive>, ArchiveStoreError> {
        let rows =
            PostgresArchives::list_archives(self, &tenant.to_string(), &store.to_string(), limit)
                .await
                .map_err(|error| archive_unavailable(&error))?;
        rows.into_iter().map(store_archive_from_row).collect()
    }

    async fn expired_before(
        &self,
        cutoff: i64,
        limit: i64,
    ) -> Result<Vec<ExpiredArchive>, ArchiveStoreError> {
        let rows = PostgresArchives::fetch_expired(self, cutoff, limit)
            .await
            .map_err(|error| archive_unavailable(&error))?;
        rows.into_iter().map(expired_archive_from_row).collect()
    }

    async fn forget_archive(
        &self,
        tenant: TenantId,
        store: StoreId,
        taken_at: i64,
    ) -> Result<(), ArchiveStoreError> {
        PostgresArchives::forget_archive(self, &tenant.to_string(), &store.to_string(), taken_at)
            .await
            .map(|_rows| ())
            .map_err(|error| archive_unavailable(&error))
    }
}

/// Rehydrates an expired row, on the same terms as [`store_archive_from_row`].
///
/// An unparseable tenant or store is reported rather than skipped, and here that matters more than
/// it does on the console read: silently skipping would leave a row the sweep can never delete,
/// which is an object nobody can find and nobody stops paying for.
fn expired_archive_from_row(row: ExpiredArchiveRow) -> Result<ExpiredArchive, ArchiveStoreError> {
    let tenant = row
        .tenant_id
        .parse::<Ulid>()
        .map(TenantId::new)
        .map_err(|_| {
            ArchiveStoreError::Unavailable(format!(
                "an expired archive names a tenant id that is not a ULID: {}",
                row.tenant_id
            ))
        })?;
    let store_id = row
        .store_id
        .parse::<Ulid>()
        .map(StoreId::new)
        .map_err(|_| {
            ArchiveStoreError::Unavailable(format!(
                "an expired archive names a store id that is not a ULID: {}",
                row.store_id
            ))
        })?;
    Ok(ExpiredArchive {
        tenant,
        store_id,
        taken_at: row.taken_at,
        object_key: row.object_key,
    })
}

/// Rehydrates a stored row.
///
/// A `store_id` that no longer parses means the row was written by something that did not come
/// through this seam, and it is reported rather than skipped: an archive the cloud cannot describe
/// must not look like an archive that was never taken.
fn store_archive_from_row(row: StoreArchiveRow) -> Result<StoreArchive, ArchiveStoreError> {
    let store_id = row
        .store_id
        .parse::<Ulid>()
        .map(StoreId::new)
        .map_err(|_| {
            ArchiveStoreError::Unavailable(format!(
                "a stored archive names a store id that is not a ULID: {}",
                row.store_id
            ))
        })?;
    Ok(StoreArchive {
        store_id,
        taken_at: row.taken_at,
        object_key: row.object_key,
        size_bytes: row.size_bytes,
        sha256: row.sha256,
        received_at: row.received_at,
    })
}

fn archive_unavailable(error: &PortError) -> ArchiveStoreError {
    ArchiveStoreError::Unavailable(error.to_string())
}
