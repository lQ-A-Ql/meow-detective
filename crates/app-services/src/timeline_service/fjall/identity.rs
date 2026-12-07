use domain::DataSourceId;
use rusqlite::Connection;

use super::{FjallSourcePage, TimelineServiceError};
use crate::artifact_service::result_identity::generation_name;

pub(super) fn validate_pages(
    case: &Connection,
    case_root: &std::path::Path,
    pages: &[FjallSourcePage],
) -> Result<(), TimelineServiceError> {
    for page in pages {
        let current = persistence_source::control::current_source_generation_root(
            case_root,
            &DataSourceId(page.state.source_id.clone()),
        )?;
        let revision = page
            .source
            .timeline_cursor_revision(&page.source.snapshot())?;
        page.identity
            .require_current(case, &generation_name(&current)?, revision)?;
    }
    Ok(())
}
