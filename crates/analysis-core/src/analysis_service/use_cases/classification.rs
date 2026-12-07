use std::path::Path;

use domain::analysis_query::AnalysisFileClassificationDto;
use domain::file_classification::FileClassificationBoard;
use domain::{CaseId, DataSourceId};
use rusqlite::Connection;

use super::source::open_ready_analysis_source_read_only;
use crate::analysis_service::file_classification::{
    build_file_classification_board, MAGIC_HEADER_BYTES,
};
use crate::analysis_service::{classify_files_by_metadata, AnalysisServiceError};
use evidence_access::file_service::SourceReadContext;

use super::runtime::AnalysisSourceReadRuntime;

pub fn classify_source_files(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    sample_size: u32,
) -> Result<Vec<AnalysisFileClassificationDto>, AnalysisServiceError> {
    let source =
        open_ready_analysis_source_read_only(case_conn, case_root, case_id, data_source_id)?;
    classify_files_by_metadata(&source.connection, sample_size)
}

/// Two-level classification board: magic-byte detection on the largest
/// `magic_read_limit` files, extension/path inference for the rest.
///
pub fn get_file_classification_board(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    magic_read_limit: u32,
    runtime: &AnalysisSourceReadRuntime,
) -> Result<FileClassificationBoard, AnalysisServiceError> {
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .current(&case_id.0, &data_source_id.0)?
            .0;
    let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
        case_conn, case_root, &reference,
    )?;
    let generation = scope.generation_ref()?;
    let source =
        open_ready_analysis_source_read_only(case_conn, case_root, case_id, data_source_id)?;
    let mut source_reader = runtime.bind(
        SourceReadContext::new(
            &source.connection,
            case_conn,
            case_root,
            case_id,
            data_source_id,
        )
        .with_read_scope(scope.clone())
        .map_err(|error| AnalysisServiceError::Read(error.to_string()))?,
    );
    let mut board = build_file_classification_board(
        &source.connection,
        magic_read_limit,
        &generation,
        |file_id| source_reader.read_file_header_by_id(file_id, MAGIC_HEADER_BYTES),
    )?;
    for group in &mut board.groups {
        for subcategory in &mut group.subcategories {
            for file in &mut subcategory.files {
                file.file_id = source_kernel::source_db::GlobalFileId::new(
                    data_source_id.clone(),
                    domain::FileEntryId(file.file_id.clone()),
                )
                .encode()
                .0;
            }
        }
    }
    scope.validate_cached()?;
    Ok(board)
}
