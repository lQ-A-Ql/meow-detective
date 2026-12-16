use std::io;

use domain::{
    structure::{canonical_identity_digest, SourceRevisionRef},
    DataSourceId,
};
use persistence_sqlite::repositories::CatalogPublicationRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::repositories::StructureViewAttemptRepo;
use serde::Serialize;

#[derive(PartialEq, Eq)]
pub(super) struct ScopeSnapshot {
    dependencies: Vec<(SourceRevisionRef, String, String, String)>,
    versions: String,
    publication: String,
}

pub(super) fn capture(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    dependencies: &[SourceRevisionRef],
) -> io::Result<ScopeSnapshot> {
    capture_with_policy(conn, source, dependencies, false, false)
}

pub(super) fn capture_physical(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    dependencies: &[SourceRevisionRef],
) -> io::Result<ScopeSnapshot> {
    capture_with_policy(conn, source, dependencies, true, false)
}

pub(super) fn capture_published_generation(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    dependencies: &[SourceRevisionRef],
) -> io::Result<ScopeSnapshot> {
    capture_with_policy(conn, source, dependencies, false, true)
}

fn capture_with_policy(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    dependencies: &[SourceRevisionRef],
    physical_content: bool,
    published_generation: bool,
) -> io::Result<ScopeSnapshot> {
    let revisions = SourceRevisionRepo::new(conn);
    let sources = DataSourceRepo::new(conn);
    let source_id = DataSourceId(source.source_id.clone());
    let mut source_kind = None;
    if physical_content && dependencies != std::slice::from_ref(source) {
        return Err(invalid_physical_scope());
    }
    let bindings = dependencies
        .iter()
        .map(|reference| {
            let id = DataSourceId(reference.source_id.clone());
            let storage = sources.find_storage(&id).map_err(io::Error::other)?
                .ok_or_else(|| io::Error::other(super::super::SourceInvalidated))?;
            let revision = revisions
                .find_revision(reference)
                .map_err(io::Error::other)?
                .ok_or_else(|| io::Error::other(super::super::SourceInvalidated))?;
            if !published_generation || physical_content && reference == source {
                let (current, _) = revisions
                    .current(&reference.case_id, &reference.source_id)
                    .map_err(io::Error::other)?;
                if current != *reference {
                    return Err(io::Error::other(super::super::SourceInvalidated));
                }
            }
            if physical_content && reference != source {
                return Err(io::Error::other(super::super::SourceInvalidated));
            }
            let kind = sources.source_kind(&id).map_err(io::Error::other)?;
            let path = sources.source_path(&id).map_err(io::Error::other)?;
            if reference == source {
                source_kind = Some(kind.clone());
            }
            let physical = matches!(kind,
                domain::DataSourceKind::Raw | domain::DataSourceKind::E01)
                && revision.metadata_identity.as_deref().is_some_and(|value| value.starts_with("metadata-v2:"));
            if physical_content && !physical {
                return Err(invalid_physical_scope());
            }
            let physical_dependency = physical && (physical_content || reference != source);
            if !physical && !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
                return Err(io::Error::other("source dependency has neither published data nor captured physical metadata"));
            }
            let mut binding = serde_json::json!({
                "sourceDb": storage.source_db_rel_path,
                "model": storage.storage_model,
                "schema": if physical_dependency { None } else { storage.schema_version },
                "state": if physical_dependency { "captured_physical_metadata" } else { storage.import_state.as_str() },
                "platform": if physical_dependency { None } else { Some(storage.platform) },
            });
            if physical_dependency {
                binding["content"] = serde_json::json!(revision);
            }
            Ok((
                reference.clone(),
                path,
                kind.to_string(),
                binding.to_string(),
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let source_kind =
        source_kind.ok_or_else(|| io::Error::other(super::super::SourceInvalidated))?;
    let versions = capture_versions(conn, source, &source_kind, physical_content)?;
    let publication = if published_generation {
        "published_generation".into()
    } else if physical_content {
        "captured_physical_metadata".into()
    } else {
        capture_publication(conn, source, &source_id)?
    };
    Ok(ScopeSnapshot {
        dependencies: bindings,
        versions,
        publication,
    })
}

fn capture_versions(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    kind: &domain::DataSourceKind,
    physical_content: bool,
) -> io::Result<String> {
    let versions = if physical_content {
        Vec::new()
    } else {
        StorageObjectRepo::new(conn)
            .versions_for_source(&source.case_id, &source.source_id)
            .map_err(io::Error::other)?
    };
    if matches!(
        kind,
        domain::DataSourceKind::MdRaid
            | domain::DataSourceKind::LvmLogicalVolume
            | domain::DataSourceKind::BtrfsPool
            | domain::DataSourceKind::CephRbd
            | domain::DataSourceKind::CephFs
    ) && versions.is_empty()
    {
        return Err(io::Error::other(
            "derived source has no public object version",
        ));
    }
    let mut version_states = Vec::with_capacity(versions.len());
    for version in versions {
        let object = StorageObjectRepo::new(conn)
            .find(&version.storage_object_id)
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other("source object is missing"))?;
        if version.consistency == domain::structure::RevisionConsistency::Conflicted {
            return Err(io::Error::other("source object version is conflicted"));
        }
        version_states
            .push(serde_json::json!({"version": version, "identityState": object.identity_state}));
    }
    serde_json::to_string(&version_states).map_err(io::Error::other)
}

fn invalid_physical_scope() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "physical content scope requires one captured RAW/E01 metadata identity",
    )
}

fn capture_publication(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    source_id: &DataSourceId,
) -> io::Result<String> {
    let publication = CatalogPublicationRepo::new(conn)
        .find(source_id)
        .map_err(io::Error::other)?;
    let attempt = StructureViewAttemptRepo::new(conn)
        .find(&source.case_id, &source.source_id)
        .map_err(io::Error::other)?;
    Ok(serde_json::json!({
        "attempt": attempt.map(|value| serde_json::json!({
            "inputFingerprint": value.input_fingerprint,
            "generation": value.generation,
            "receipt": value.receipt,
        })),
        "publication": publication.map(|value| serde_json::json!({
            "fingerprint": value.input_fingerprint,
            "receipt": value.catalog_digest, "state": value.state,
            "path": value.source_db_rel_path,
        })),
    })
    .to_string())
}

pub(super) fn fingerprint(snapshot: &ScopeSnapshot) -> io::Result<String> {
    #[derive(Serialize)]
    struct Identity<'identity> {
        dependencies: &'identity [(SourceRevisionRef, String, String, String)],
        versions: &'identity str,
        publication: &'identity str,
    }
    canonical_identity_digest(
        "source-read-scope-v1",
        &Identity {
            dependencies: &snapshot.dependencies,
            versions: &snapshot.versions,
            publication: &snapshot.publication,
        },
    )
    .map_err(io::Error::other)
}

#[derive(Debug, thiserror::Error)]
enum SnapshotError {
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Scope(#[from] io::Error),
}

pub(super) fn read_snapshot<T>(
    connection: &mut persistence_sqlite::CaseReadSession,
    operation: impl FnOnce(&persistence_sqlite::CaseReadSnapshot<'_>) -> io::Result<T>,
) -> io::Result<T> {
    connection
        .with_read_snapshot(|transaction| operation(transaction).map_err(SnapshotError::from))
        .map_err(|error| match error {
            SnapshotError::Database(error) => io::Error::other(error),
            SnapshotError::Scope(error) => error,
        })
}

pub(super) fn manifest_identity(
    native: &persistence_source::runtime::ReadOnlySourceStorageHandle,
    source: &str,
) -> io::Result<String> {
    let snapshot = native.snapshot();
    native
        .require_projection_complete(&snapshot, source)
        .map_err(io::Error::other)?;
    let manifest = native
        .generation_manifest(source)
        .map_err(io::Error::other)?;
    Ok(serde_json::json!({
        "immutable": manifest.immutable_data_digest,
    })
    .to_string())
}
