use domain::DataSourceId;
use persistence_sqlite::CaseReadAccess;

use super::{FjallSourcePage, TimelineServiceError};
use crate::result_query::generation_name;

pub(super) fn validate_pages(
    case: &(impl CaseReadAccess + ?Sized),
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
