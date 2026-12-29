#[cfg(feature = "test-fixtures")]
use std::path::Path;

#[cfg(feature = "test-fixtures")]
use domain::{artifact_query::ArtifactRow, CaseId};
#[cfg(feature = "test-fixtures")]
use persistence_sqlite::CaseReadAccess;

#[cfg(feature = "test-fixtures")]
use super::ArtifactServiceError;

#[cfg(feature = "test-fixtures")]
const MAX_CASE_ARTIFACT_ROWS: usize = 1_000;

mod pagination;

#[cfg(feature = "test-fixtures")]
pub use pagination::get_artifact_rows_page_for_case;
pub use pagination::get_artifact_rows_page_with_cursor_for_case;

#[cfg(feature = "test-fixtures")]
pub fn get_artifact_rows_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    family: Option<&str>,
) -> Result<Vec<ArtifactRow>, ArtifactServiceError> {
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
