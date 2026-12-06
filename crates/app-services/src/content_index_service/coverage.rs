use super::{manifest, projection};
use domain::{CaseId, DataSourceId};
use persistence_source::repositories::{content_index_repo::ContentIndexRepo, file_repo::FileRepo};
use std::path::Path;
use transport::{
    dto::{ContentIndexCoverageDto, ContentIndexSummaryDto, EvidenceTaskRequestDto},
    CommandError,
};

pub fn get(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source_id: &str,
) -> Result<ContentIndexCoverageDto, CommandError> {
    let source_id = DataSourceId(source_id.into());
    let source = source_kernel::source_db::open_ready_source_read_only_by_id(
        connection, root, case, &source_id,
    )
    .map_err(CommandError::from_service_error)?;
    let path = source_kernel::source_db::registered_source_index_dir(connection, root, &source_id)
        .map_err(CommandError::from_service_error)?;
    let expected = FileRepo::new(&source.connection)
        .count_by_data_source(&source_id)
        .map_err(CommandError::from_service_error)?;
    let revision = crate::evidence_tasks::revision(
        connection,
        root,
        case,
        &EvidenceTaskRequestDto::ContentIndex {
            data_source_id: source_id.0.clone(),
        },
    )?;
    let key = manifest::fingerprint(&source_id.0, &revision);
    let checkpoint = ContentIndexRepo::new(connection)
        .checkpoint(&key)
        .map_err(CommandError::from_service_error)?;
    let Some(marker) = manifest::read(&path)? else {
        return Ok(ContentIndexCoverageDto {
            summary: ContentIndexSummaryDto {
                expected,
                ..Default::default()
            },
            stale: checkpoint.is_some(),
            source_revision: None,
        });
    };
    source_kernel::source_db::safe_existing_case_path(root, &path)
        .map_err(CommandError::from_service_error)?;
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
    Ok(ContentIndexCoverageDto {
        summary,
        stale,
        source_revision: Some(marker.source_revision),
    })
}
