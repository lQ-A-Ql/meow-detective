use std::collections::BTreeMap;
use std::path::Path;

use chrono::Utc;
use domain::analysis_query::{BatchStatusDto, CaseOverviewSnapshotDto};
use domain::artifact_query::FamilyCount;
use domain::{CaseId, DataSourceId, DataSourcePlatform};
use persistence_source::runtime::StorageRuntimeError;
use persistence_sqlite::CaseReadAccess;

use super::platform_coverage::platform_coverage;
use super::CaseOverviewError;
use crate::case_projection_service::{
    cache::{read_case_overview_cache, CachedCaseOverview, CachedSourceFamilyCount},
    publication::{published_stamp, Visibility},
};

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
    let case = CaseId(case_id.to_string());
    let data_sources = evidence_access::file_service::get_data_sources_for_case(
        conn, case_root, &case,
    )
    .map_err(|error| CaseOverviewError::Other(format!("load overview data sources: {error}")))?;
    let (vis, stamp) = published_stamp(conn, case_root, case_id)?;
    let cached = stamp
        .as_ref()
        .and_then(|stamp| read_case_overview_cache(case_root, case_id, stamp));
    let payload = match cached {
        Some(payload) => payload,
        None => collect_cacheable_overview_with_visibility(conn, case_root, &case, vis)?,
    };
    let source_counts = payload
        .source_artifact_family_counts
        .into_iter()
        .map(|entry| {
            let platform = DataSourcePlatform::parse_explicit(&entry.platform)
                .map_err(|error| CaseOverviewError::Other(error.to_string()))?;
            Ok(crate::artifact_service::SourceArtifactFamilyCount {
                data_source_id: DataSourceId(entry.data_source_id),
                platform,
                family: entry.family,
                count: entry.count,
            })
        })
        .collect::<Result<Vec<_>, CaseOverviewError>>()?;
    let artifact_family_counts = aggregate_artifact_family_counts(&source_counts);
    let platform_coverage = platform_coverage(source_counts);

    Ok(CaseOverviewSnapshotDto {
        generated_at: Utc::now().to_rfc3339(),
        data_sources,
        timeline_event_count: payload.timeline_event_count,
        artifact_family_counts,
        correlation_statistics: payload.correlation_statistics,
        platform_coverage,
        batch_status: build_batch_status(conn, &case.0)?,
    })
}

pub(crate) fn collect_cacheable_overview(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<CachedCaseOverview, CaseOverviewError> {
    let case = CaseId(case_id.to_string());
    let vis = crate::case_projection_service::publication::visibility(conn, case_root, case_id)?;
    collect_cacheable_overview_with_visibility(conn, case_root, &case, vis)
}

fn collect_cacheable_overview_with_visibility(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    visibility: Visibility,
) -> Result<CachedCaseOverview, CaseOverviewError> {
    let mut timeline_event_count = 0u64;
    let mut source_counts = Vec::new();
    let mut correlation = crate::correlation::CorrelationOverviewAccumulator::default();
    let sources =
        source_kernel::source_db::verified_ready_sources(conn, case_root, case_id, |_| true)
            .map_err(|error| {
                CaseOverviewError::Other(format!("load overview ready sources: {error}"))
            })?;
    for (source, storage) in sources {
        let platform = DataSourcePlatform::parse_explicit(&storage.platform)
            .map_err(|error| CaseOverviewError::Other(error.to_string()))?;
        let ready = source_kernel::source_db::open_ready_source_read_only_by_id(
            conn, case_root, case_id, &source.id,
        )
        .map_err(|error| CaseOverviewError::Other(error.to_string()))?;
        let fjall = persistence_source::runtime::open_bound_source_read_only(&ready.connection)
            .map_err(|error| CaseOverviewError::Other(error.to_string()))?;
        let snapshot = fjall.snapshot();
        fjall
            .require_projection_complete(&snapshot, &source.id.0)
            .map_err(|error| CaseOverviewError::Other(error.to_string()))?;
        match fjall.require_timeline_projection_complete(&snapshot, &source.id.0) {
            Ok(()) => {
                timeline_event_count = timeline_event_count.saturating_add(
                    fjall
                        .timeline_count_by_time(&snapshot, &source.id.0, None, None)
                        .map_err(|error| {
                            CaseOverviewError::Other(format!(
                                "count overview timeline events: {error}"
                            ))
                        })?,
                );
            }
            Err(StorageRuntimeError::TimelineProjectionNotReady { status, reason, .. }) => {
                tracing::warn!(
                    source_id = %source.id.0,
                    status = %status,
                    reason = reason.as_deref().unwrap_or(""),
                    "skipping timeline source whose projection is not ready"
                );
            }
            Err(error) => {
                return Err(CaseOverviewError::Other(format!(
                    "check overview timeline projection: {error}"
                )));
            }
        }
        let counts = fjall
            .artifact_type_counts(&snapshot, &source.id.0)
            .map_err(|error| match error {
                StorageRuntimeError::SourceNotReady(_) => CaseOverviewError::Other(format!(
                    "artifact type-count index is not ready for source {}; re-import the data source",
                    source.id.0
                )),
                other => CaseOverviewError::Other(other.to_string()),
            })?;
        let platform_name = platform.to_string();
        source_counts.extend(
            counts
                .into_iter()
                .map(|(family, count)| CachedSourceFamilyCount {
                    data_source_id: source.id.0.clone(),
                    platform: platform_name.clone(),
                    family,
                    count,
                }),
        );
        correlation
            .add_source(&ready.connection, visibility)
            .map_err(|error| {
                CaseOverviewError::Other(format!("load overview correlation statistics: {error}"))
            })?;
    }
    source_counts.sort_by(|left, right| {
        left.data_source_id
            .cmp(&right.data_source_id)
            .then_with(|| left.family.cmp(&right.family))
    });
    Ok(CachedCaseOverview {
        timeline_event_count,
        source_artifact_family_counts: source_counts,
        correlation_statistics: correlation.finish(),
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
