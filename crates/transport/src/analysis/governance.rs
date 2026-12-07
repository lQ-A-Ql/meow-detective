use super::{model, wire, CommandError};

pub(super) trait GovernanceEnum {
    fn wire(self) -> i32;
}

macro_rules! enumeration {
    ($model:ident => $wire:ident { $($variant:ident),* $(,)? }) => {
        impl GovernanceEnum for model::$model {
            fn wire(self) -> i32 {
                match self {
                    $(model::$model::$variant => wire::$wire::$variant as i32),*
                }
            }
        }
    };
}

enumeration!(VerificationGuaranteeLevelDto => GuaranteeLevel { Guaranteed, BestEffort, Experimental, NotGuaranteed });
enumeration!(SupportMaturityDto => SupportMaturity { Ga, Beta, Experimental, Unsupported });
enumeration!(KnownLimitationStatusDto => LimitationStatus { Partial, Unsupported, NotGuaranteed });
enumeration!(VerificationResultDto => VerificationResult { Passed, Partial, Pending, Failed });
enumeration!(BenchmarkRequirementStatusDto => BenchmarkRequirementStatus { Covered, Missing, Exceeded });
enumeration!(ReleaseGateStatusDto => ReleaseGateStatus { Passed, Warning, Blocked });
enumeration!(CorrelationCoverageStatusDto => CorrelationCoverageStatus { Covered, Review, Missing });

message!(VerificationChainStatusDto => VerificationChainStatus {
    chain: direct, display_name: direct, maturity: governance_enum, guarantee_level: governance_enum,
    fixture_tier: direct, expected_json_version: direct, verified_sample_count: direct, result: governance_enum, notes: direct,
});
message!(ParserSupportMatrixSummaryDto => ParserSupportMatrixSummary {
    ga_count: direct, beta_count: direct, experimental_count: direct, unsupported_count: direct, documented_limit_count: direct,
});
message!(ParserSupportMatrixEntryDto => ParserSupportMatrixEntry {
    chain: direct, platform: direct, maturity: governance_enum, verified_samples: direct,
    baseline: direct, guarantee_summary: direct, notes: direct,
});
message!(KnownLimitationDto => KnownLimitation {
    category: direct, item: direct, status: governance_enum, summary: direct, affected_chains: direct, source_doc: direct,
});
message!(BenchmarkSnapshotDto => BenchmarkSnapshot {
    dataset_level: direct, scenario: direct, p95_ms: direct, memory_peak_mb: direct, baseline_version: direct,
});
message!(BenchmarkRequiredCheckDto => BenchmarkRequiredCheck {
    dataset_level: direct, scenario: direct, threshold_p95_ms: direct, measured_p95_ms: direct, status: governance_enum,
});
message!(BenchmarkSummaryDto => BenchmarkSummary {
    host_profile: direct, baseline_version: direct, last_verified_at: time, scenarios: list, required_checks: list,
    covered_required_count: direct, missing_required_count: direct, exceeded_required_count: direct,
});
message!(SecurityAuditEntryDto => SecurityAuditEntry {
    action: direct, resource_type: direct, resource_id: direct, created_at: time, summary: direct, sensitive: direct,
});
message!(SecurityAuditSummaryDto => SecurityAuditSummary {
    export_overwrite_default: direct, export_path_guard_enabled: direct, stdio_command_whitelist_enforced: direct,
    sse_https_only: direct, embedded_credentials_blocked: direct, media_handle_scoped: direct, error_redaction_enabled: direct,
    audit_log_required: direct, audit_event_count: direct, sensitive_audit_event_count: direct, recent_audit_entries: list, notes: direct,
});
message!(ErrorTaxonomyEntryDto => ErrorTaxonomyEntry {
    category: direct, severity: direct, recoverable: direct, examples: direct, redaction_rule: direct, notes: direct,
});
message!(ReleaseGateEntryDto => ReleaseGateEntry {
    gate_id: direct, title: direct, status: governance_enum, evidence: direct, detail: direct,
});
message!(ReleaseScoreBreakdownEntryDto => ReleaseScoreBreakdownEntry {
    dimension: direct, max_score: direct, actual_score: direct, deductions: direct,
});
message!(ReleaseScorecardDto => ReleaseScorecard {
    total_score: direct, grade: direct, verification_score: direct, correlation_score: direct,
    performance_score: direct, security_score: direct, breakdown: list, blockers: direct, residual_risks: direct,
});
message!(CorrelationFamilyCoverageDto => CorrelationFamilyCoverage {
    family: direct, display_name: direct, status: governance_enum, lead_count: direct,
    high_confidence_lead_count: direct, review_lead_count: direct, cluster_count: direct, sample_signals: direct,
});
message!(GovernanceRuntimeSignalsDto => GovernanceRuntimeSignals {
    data_source_count: direct, hashed_data_source_count: direct, pending_hash_data_source_count: direct,
    warning_data_source_count: direct, running_job_count: direct, partial_job_count: direct, failed_job_count: direct,
    report_count: direct, correlation_snapshot_available: direct, correlation_lead_count: direct,
    correlation_high_confidence_lead_count: direct, correlation_review_lead_count: direct,
    correlation_cluster_count: direct, correlation_rule_family_count: direct, correlation_covered_family_count: direct,
    correlation_high_confidence_family_count: direct, correlation_family_coverage: list,
});
message!(GovernanceFactSourceDto => GovernanceFactSource {
    area: direct, fact_file: direct, fact_kind: direct, derived_outputs: direct, last_verified_at: time,
});
message!(GovernanceRuntimeSubcheckDto => GovernanceRuntimeSubcheck {
    check_id: direct, title: direct, status: governance_enum, evidence: direct, detail: direct,
});
message!(GovernanceRuntimeCheckDto => GovernanceRuntimeCheck {
    check_id: direct, title: direct, status: governance_enum, evidence: direct, detail: direct, checked_at: time, sub_checks: list,
});
message!(GovernanceRuntimeResultsDto => GovernanceRuntimeResults { checked_at: time, checks: list });
message!(GraphStatsDto => GraphStatistics {
    node_count_by_type: direct, edge_count_by_type: direct, total_nodes: direct, total_edges: direct, density: direct, largest_component_size: direct,
});
message!(PlatformCoverageDto => PlatformCoverage {
    windows_artifact_families: direct, linux_artifact_families: direct, cross_platform_artifact_families: direct,
    unknown_artifact_families: direct, total_families: direct, windows_families: direct, linux_families: direct,
    cross_platform_families: direct, unknown_families: direct,
});
message!(BatchStatusDto => BatchStatus {
    active_jobs: direct, completed_jobs: direct, failed_jobs: direct, queued_jobs: direct, total_jobs: direct,
});
message!(NotebookStatsDto => NotebookStatistics { entry_count: direct, citation_count: direct });
message!(CorrelationOverviewDto => CorrelationOverview {
    node_count: direct, edge_count: direct, cluster_count: direct, lead_count: direct, family_coverage: list,
});

impl TryFrom<model::V3GovernanceSnapshotDto> for wire::GovernanceSnapshot {
    type Error = CommandError;

    fn try_from(value: model::V3GovernanceSnapshotDto) -> Result<Self, Self::Error> {
        let base = value.v2;
        Ok(Self {
            generated_at: Some(super::evidence_time(base.generated_at)),
            fact_sources: base
                .fact_sources
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            runtime_results: Some(base.runtime_results.try_into()?),
            verification_chains: base
                .verification_chains
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            support_matrix: Some(base.support_matrix.try_into()?),
            support_matrix_entries: base
                .support_matrix_entries
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            known_limitations: base
                .known_limitations
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            benchmark: Some(base.benchmark.try_into()?),
            security: Some(base.security.try_into()?),
            error_taxonomy_entries: base
                .error_taxonomy_entries
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            release_gates: base
                .release_gates
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            release_scorecard: Some(base.release_scorecard.try_into()?),
            runtime_signals: Some(base.runtime_signals.try_into()?),
            graph_statistics: Some(value.graph_statistics.try_into()?),
            platform_coverage: Some(value.platform_coverage.try_into()?),
            batch_status: Some(value.batch_status.try_into()?),
            notebook_stats: Some(value.notebook_stats.try_into()?),
        })
    }
}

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
