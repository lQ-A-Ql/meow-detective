use super::ContentIndexError;
use super::{manifest, projection};
use domain::evidence_task::{
    ContentIndexCoverage, ContentIndexRequest, ContentIndexSummary, EvidenceTaskRequest,
};
use domain::structure::SourceRevisionRef;
use domain::{CaseId, DataSourceId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::content_index_repo::ContentIndexRepo;
use std::path::Path;

pub fn get_current(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    data_source_id: &str,
) -> Result<ContentIndexCoverage, ContentIndexError> {
    let revision =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
            .current(&case.0, data_source_id)?
            .0;
    get(connection, root, case, &revision)
}

pub fn get(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    reference: &SourceRevisionRef,
) -> Result<ContentIndexCoverage, ContentIndexError> {
    if reference.case_id != case.0 {
        return Err(ContentIndexError::InvalidInput(
            "Content index input belongs to another case",
        ));
    }
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
        .require_current(reference)?;
    let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
        connection, root, reference,
    )?;
    let binding = source_kernel::source_runtime::read_scope::binding_for_scope(&scope);
    let source_id = DataSourceId(reference.source_id.clone());
    let source = source_kernel::source_db::open_ready_source_read_only_by_id(
        connection, root, case, &source_id,
    )?;
    let path =
        persistence_source::control::registered_source_index_dir(connection, root, &source_id)?;
    let expected = FileRepo::new(&source.connection).count_by_data_source(&source_id)?;
    let revision = crate::evidence_tasks::source_fingerprint(
        connection,
        root,
        case,
        &EvidenceTaskRequest::ContentIndex(ContentIndexRequest {
            source_revision: reference.clone(),
        }),
    )?;
    let key = manifest::fingerprint(&source_id.0, &revision);
    let checkpoint = ContentIndexRepo::new(connection).checkpoint(&key)?;
    let Some(marker) = manifest::read(&path)? else {
        scope.validate_full()?;
        return Ok(ContentIndexCoverage {
            binding,
            summary: ContentIndexSummary {
                expected,
                ..Default::default()
            },
            stale: checkpoint.is_some(),
            input_fingerprint: None,
        });
    };
    persistence_source::control::safe_existing_case_path(root, &path)?;
    let index = search::SearchIndex::open(&path).map_err(super::index_error)?;
    let valid = checkpoint.as_ref().is_some_and(|stored| {
        stored.published
            && stored.directory_published
            && stored.sealed
            && stored.build_id.as_deref() == Some(marker.build_id.as_str())
            && stored.index_generation.as_deref() == Some(marker.index_generation.as_str())
            && stored.index_opstamp == marker.index_opstamp
    });
    let stale = !valid
        || marker.source_revision != revision
        || marker.index_generation != index.generation()
        || marker.index_opstamp != index.snapshot_opstamp().map_err(super::index_error)?
        || marker.summary.expected != expected
        || projection::processed(&marker.summary) != expected
        || index.document_count().map_err(super::index_error)? != expected;
    let mut summary = marker.summary;
    if stale {
        summary.complete = false;
    }
    scope.validate_full()?;
    Ok(ContentIndexCoverage {
        binding,
        summary,
        stale,
        input_fingerprint: Some(marker.source_revision),
    })
}
