use std::collections::BTreeMap;
use std::path::Path;

use chrono::Utc;
use domain::analysis_query::{BatchStatusDto, CaseOverviewSnapshotDto};
use domain::artifact_query::FamilyCount;
use domain::CaseId;
use persistence_sqlite::CaseReadAccess;

use super::platform_coverage::platform_coverage;
use super::CaseOverviewError;

pub fn get_case_overview_snapshot_for_case_read_only(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<CaseOverviewSnapshotDto, CaseOverviewError> {
    crate::case_projection_service::publication::read_consistent_overview(
        conn,
        case_root,
        case_id,
        || collect_overview(conn, case_root, case_id),
    )
}

fn collect_overview(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<CaseOverviewSnapshotDto, CaseOverviewError> {
    let case_id = CaseId(case_id.to_string());
    let data_sources =
        evidence_access::file_service::get_data_sources_for_case(conn, case_root, &case_id)
            .map_err(|error| {
                CaseOverviewError::Other(format!("load overview data sources: {error}"))
            })?;
    let timeline_event_count =
        crate::timeline_service::count_timeline_events_for_case(conn, case_root, &case_id)
            .map_err(|error| {
                CaseOverviewError::Other(format!("count overview timeline events: {error}"))
            })?;
    let source_counts =
        crate::artifact_service::get_source_attributed_artifact_family_counts_for_case(
            conn, case_root, &case_id,
        )?;
    let artifact_family_counts = aggregate_artifact_family_counts(&source_counts);
    let platform_coverage = platform_coverage(source_counts);
    let correlation_statistics = crate::correlation::case_correlation_overview(
        conn, case_root, &case_id,
    )
    .map_err(|error| {
        CaseOverviewError::Other(format!("load overview correlation statistics: {error}"))
    })?;

    Ok(CaseOverviewSnapshotDto {
        generated_at: Utc::now().to_rfc3339(),
        data_sources,
        timeline_event_count,
        artifact_family_counts,
        correlation_statistics,
        platform_coverage,
        batch_status: build_batch_status(conn, &case_id.0)?,
    })
}

fn build_batch_status(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<BatchStatusDto, CaseOverviewError> {
    let counts = persistence_sqlite::repositories::BatchRepo::new(conn)
        .count_jobs_by_status(case_id)
        .map_err(|error| CaseOverviewError::Other(format!("count batch jobs: {error}")))?;
    Ok(BatchStatusDto {
        active_jobs: counts.active_jobs,
        completed_jobs: counts.completed_jobs,
        failed_jobs: counts.failed_jobs,
        queued_jobs: counts.queued_jobs,
        total_jobs: counts.total_jobs,
    })
}

fn aggregate_artifact_family_counts(
    source_counts: &[crate::artifact_service::SourceArtifactFamilyCount],
) -> Vec<FamilyCount> {
    let mut counts = BTreeMap::<String, u64>::new();
    for source_count in source_counts {
        let count = counts.entry(source_count.family.clone()).or_default();
        *count = count.saturating_add(source_count.count);
    }
    counts
        .into_iter()
        .map(|(family, count)| FamilyCount { family, count })
        .collect()
}
