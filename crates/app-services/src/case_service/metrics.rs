use super::Result;
use domain::{source_query::CaseMetrics, CaseId};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::{CaseReadAccess, DbError};
use std::path::Path;

pub fn get_case_metrics_for_case(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
) -> Result<CaseMetrics> {
    let sources = DataSourceRepo::new(conn).find_by_case(case_id)?;
    let mut metrics = CaseMetrics {
        data_source_count: sources.len() as u64,
        indexed_file_count: 0,
        timeline_event_count: 0,
        artifact_count: 0,
    };
    for (source_id, source_conn) in
        source_kernel::source_db::open_ready_source_connections_read_only(conn, case_root, case_id)?
    {
        let counts = source_kernel::source_db::ready_source_counts(&source_conn, &source_id)
            .map_err(|error| DbError::System(error.to_string()))?;
        metrics.indexed_file_count = metrics.indexed_file_count.saturating_add(counts.files);
        metrics.timeline_event_count = metrics.timeline_event_count.saturating_add(counts.timeline);
        metrics.artifact_count = metrics.artifact_count.saturating_add(counts.artifacts);
    }
    Ok(metrics)
}
