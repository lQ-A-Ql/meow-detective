use std::path::Path;

use domain::{
    artifact_query::ArtifactRow,
    evidence_lineage::{EvidenceKind, EvidenceRef},
    CaseId, DataSourceId,
};
use persistence_sqlite::CaseReadAccess;

use persistence_source::control::encode_source_scoped_id;
use source_kernel::source_db;

use super::{query::artifact_to_row, ArtifactServiceError};
use crate::result_query::{native_from_connection, storage_generation, ResultReadIdentity};

pub fn get_artifact_row_by_id_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    reference: &EvidenceRef,
) -> Result<Option<ArtifactRow>, ArtifactServiceError> {
    reference
        .validate()
        .map_err(|error| ArtifactServiceError::invalid_input(error.to_string()))?;
    if reference.kind() != EvidenceKind::Artifact {
        return Err(ArtifactServiceError::invalid_input(
            "artifactRef must identify an artifact",
        ));
    }
    let expected = reference
        .generation()
        .ok_or_else(|| ArtifactServiceError::invalid_input("artifact generation is required"))?;
    if expected.case_id() != case_id.0 {
        return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
    }
    let source_id = DataSourceId(expected.source_revision().source_id.clone());
    let local_id = reference
        .local_id()
        .ok_or_else(|| ArtifactServiceError::invalid_input("artifact local id is required"))?;
    let source =
        source_db::open_ready_source_read_only_by_id(case_conn, case_root, case_id, &source_id)?;
    let repo =
        persistence_source::repositories::artifact_repo::ArtifactRepo::new(&source.connection);
    let revision = repo.cursor_revision()?;
    let identity = ResultReadIdentity::capture_expected(
        case_conn,
        expected,
        native_from_connection(&source.connection)?,
        revision,
        "artifacts",
    )?;
    let artifact = repo.find_by_id(local_id)?;
    identity.require_current(
        case_conn,
        &storage_generation(&source.connection)?,
        repo.cursor_revision()?,
    )?;
    artifact
        .map(|artifact| {
            let mut row = artifact_to_source_row(&artifact, &source_id);
            row.evidence_ref = Some(
                domain::evidence_lineage::EvidenceRef::artifact(
                    identity.generation.clone(),
                    artifact.id,
                )
                .map_err(|error| ArtifactServiceError::other(error.to_string()))?,
            );
            row.origin = Some(identity.origin.clone());
            row.source_ref = artifact
                .source_object_id
                .as_ref()
                .map(|source| identity.file_reference(&source.0))
                .transpose()?;
            Ok(row)
        })
        .transpose()
}

pub(super) fn artifact_to_source_row(
    artifact: &domain::Artifact,
    data_source_id: &DataSourceId,
) -> ArtifactRow {
    let mut row = artifact_to_row(artifact);
    row.id = encode_source_scoped_id(data_source_id, &artifact.id.0);
    row.source_object_id = artifact
        .source_object_id
        .as_ref()
        .map(|source_id| encode_source_scoped_id(data_source_id, &source_id.0));
    row
}
