use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

use super::TimelineServiceError;

pub(super) fn source_ids(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    batch_id: Option<&str>,
) -> Result<Vec<DataSourceId>, TimelineServiceError> {
    let members = batch_id
        .map(|batch| crate::analysis::ready_batch_sources(conn, case, batch))
        .transpose()?;
    let mut ids = source_kernel::source_db::verified_ready_sources(conn, root, case, |id| {
        members.as_ref().is_none_or(|ids| ids.contains(&id.0))
    })?
    .into_iter()
    .map(|(source, _)| source.id)
    .collect::<Vec<_>>();
    ids.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(ids)
}
