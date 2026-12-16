//! Named semantic source scenarios for app-service unit tests.
use crate::{SourceReadAccess, SourceWriteAccess};
use persistence_sqlite::DbResult;

pub fn set_graph_edge_provenance(
    session: &(impl SourceWriteAccess + ?Sized),
    edge_id: &str,
    provenance: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE graph_edges SET provenance=?2 WHERE id=?1",
        rusqlite::params![edge_id, provenance],
    )?;
    Ok(())
}

pub fn correlation_cache(
    session: &(impl SourceReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<Option<crate::repositories::correlation_repo::CachedSnapshotRow>> {
    crate::repositories::correlation_repo::get_correlation_snapshot_cache(session, case_id)
}

pub fn cached_artifact_ids(
    session: &(impl SourceReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<String> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT artifact_ids_json FROM correlation_snapshots WHERE case_id=?1",
        [case_id],
        |row| row.get(0),
    )?)
}

pub fn delete_artifact(
    session: &(impl SourceWriteAccess + ?Sized),
    artifact_id: &str,
) -> DbResult<()> {
    let source_id = crate::control::identity::source_id(session)?.ok_or_else(|| {
        persistence_sqlite::DbError::System("fixture source identity missing".into())
    })?;
    let store = crate::runtime::require_source_store_for_write(session)?;
    crate::store::ArtifactRecordStore::from_source_store((*store).clone())
        .delete(&source_id, artifact_id, crate::store::PersistMode::SyncAll)
        .map(|_| ())
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}

pub fn seal_artifacts(session: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    let source_id = crate::control::identity::source_id(session)?.ok_or_else(|| {
        persistence_sqlite::DbError::System("fixture source identity missing".into())
    })?;
    let store = crate::runtime::open_store_for_write(session)?.ok_or_else(|| {
        persistence_sqlite::DbError::System("fixture source detail storage missing".into())
    })?;
    crate::store::replace_source_generation(
        &store,
        &source_id,
        "artifact-fixture",
        &"a".repeat(64),
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    mark_projection_complete(session, &source_id)
}

pub fn mark_projection_complete(
    session: &(impl SourceWriteAccess + ?Sized),
    source_id: &str,
) -> DbResult<()> {
    use crate::store::test_fixtures::{encode_key, KeyPart, KeyspaceName, VersionedEnvelope};
    let store = crate::runtime::require_source_store_for_write(session)?;
    let key = encode_key("projection", &[KeyPart::Text(source_id.into())])
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    store
        .write_envelope(
            KeyspaceName::Meta,
            key,
            &marker,
            crate::store::PersistMode::SyncAll,
        )
        .map(|_| ())
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}

#[derive(Clone, Copy)]
pub enum ArtifactTypeCountState {
    Missing,
    Malformed,
}

pub fn corrupt_artifact_type_counts(
    session: &(impl SourceWriteAccess + ?Sized),
    source_id: &str,
    state: ArtifactTypeCountState,
) -> DbResult<()> {
    use crate::store::test_fixtures::{encode_key, KeyPart, KeyspaceName, WriteAction};
    let key = encode_key(
        "artifact.type-count-schema",
        &[KeyPart::Text(source_id.into())],
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let action = match state {
        ArtifactTypeCountState::Missing => WriteAction::Delete {
            keyspace: KeyspaceName::Meta,
            key,
        },
        ArtifactTypeCountState::Malformed => WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key,
            value: b"invalid".to_vec(),
        },
    };
    crate::runtime::require_source_store_for_write(session)?
        .database()
        .write_batch(&[action], crate::store::PersistMode::SyncAll)
        .map(|_| ())
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}

pub fn legacy_detail_table_count(session: &(impl SourceReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('file_entries','artifacts','timeline_events')", [], |row| row.get(0),
    )?)
}

pub fn graph_node_count(session: &(impl SourceReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT count(*) FROM graph_nodes",
        [],
        |row| row.get(0),
    )?)
}

/// Seal a metadata catalog with its exact projection-marker batch digest.
pub fn seal_metadata_catalog(
    session: &(impl SourceWriteAccess + ?Sized),
    source_id: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> DbResult<()> {
    use crate::store::test_fixtures::{encode_key, KeyPart, KeyspaceName, VersionedEnvelope};
    let source = crate::runtime::require_source_store_for_write(session)?;
    let key = encode_key("projection", &[KeyPart::Text(source_id.into())])
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    let receipt = source
        .write_envelope(
            KeyspaceName::Meta,
            key,
            &marker,
            crate::store::PersistMode::SyncAll,
        )
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let digest = receipt
        .batch_digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    crate::store::seal_source_generation_with_control(
        &source,
        source_id,
        "metadata-catalog",
        &digest,
        cancel,
        |_, _| {},
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    Ok(())
}
