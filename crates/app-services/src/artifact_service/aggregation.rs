use std::path::Path;

use domain::CaseId;
use rusqlite::Connection;
use transport::dto::ArtifactRowDto;

use super::ArtifactServiceError;

const MAX_CASE_ARTIFACT_ROWS: usize = 1_000;

mod pagination;

pub use pagination::{
    get_artifact_rows_page_for_case, get_artifact_rows_page_with_cursor_for_case,
};

pub fn get_artifact_rows_for_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    family: Option<&str>,
) -> Result<Vec<ArtifactRowDto>, ArtifactServiceError> {
    Ok(get_artifact_rows_page_for_case(
        case_conn,
        case_root,
        case_id,
        family,
        0,
        MAX_CASE_ARTIFACT_ROWS as u32,
    )?
    .items)
}
