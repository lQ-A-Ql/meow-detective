use super::{model, wire, CommandError};

impl TryFrom<model::CorrelationFamilyCoverageDto> for wire::CorrelationFamilyCoverage {
    type Error = CommandError;

    fn try_from(value: model::CorrelationFamilyCoverageDto) -> Result<Self, Self::Error> {
        use model::CorrelationCoverageStatusDto as Status;
        use wire::CorrelationCoverageStatus as WireStatus;
        Ok(Self {
            family: value.family,
            display_name: value.display_name,
            status: match value.status {
                Status::Covered => WireStatus::Covered,
                Status::Review => WireStatus::Review,
                Status::Missing => WireStatus::Missing,
            } as i32,
            lead_count: value.lead_count,
            high_confidence_lead_count: value.high_confidence_lead_count,
            review_lead_count: value.review_lead_count,
            cluster_count: value.cluster_count,
            sample_signals: value.sample_signals,
        })
    }
}

message!(PlatformCoverageDto => PlatformCoverage {
    windows_artifact_families: direct, linux_artifact_families: direct, cross_platform_artifact_families: direct,
    unknown_artifact_families: direct, total_families: direct, windows_families: direct, linux_families: direct,
    cross_platform_families: direct, unknown_families: direct,
});
message!(BatchStatusDto => BatchStatus {
    active_jobs: direct, completed_jobs: direct, failed_jobs: direct, queued_jobs: direct, total_jobs: direct,
});
message!(CorrelationOverviewDto => CorrelationOverview {
    node_count: direct, edge_count: direct, cluster_count: direct, lead_count: direct, family_coverage: list,
});

impl TryFrom<model::CaseOverviewSnapshotDto> for wire::CaseOverview {
    type Error = CommandError;

    fn try_from(value: model::CaseOverviewSnapshotDto) -> Result<Self, Self::Error> {
        Ok(Self {
            generated_at: Some(super::evidence_time(value.generated_at)),
            data_sources: value
                .data_sources
                .into_iter()
                .map(crate::sources::source_summary)
                .collect(),
            timeline_event_count: value.timeline_event_count,
            artifact_family_counts: value
                .artifact_family_counts
                .into_iter()
                .map(|value| wire::FamilyCount {
                    family: value.family,
                    count: value.count,
                })
                .collect(),
            correlation_statistics: Some(value.correlation_statistics.try_into()?),
            platform_coverage: Some(value.platform_coverage.try_into()?),
            batch_status: Some(value.batch_status.try_into()?),
        })
    }
}
