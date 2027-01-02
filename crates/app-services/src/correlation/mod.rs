mod coverage;
mod error;
mod graph;
mod helpers;
pub(crate) mod rules;
#[cfg(test)]
#[path = "../../tests/unit/correlation/mod.rs"]
mod tests;

use domain::analysis_query::{CorrelationConfidence, CorrelationEdgeKind};

pub use error::CorrelationError;

#[cfg(feature = "test-fixtures")]
pub use self::graph::invalidate_correlation_cache;
pub use self::graph::{
    get_correlation_snapshot, get_correlation_snapshot_read_only,
    get_correlation_snapshot_read_only_for_case,
};
pub(crate) use graph::{rebuild_correlation_snapshot_for_case, CorrelationOverviewAccumulator};

pub(crate) use helpers::{
    artifact_family, confidence_rank, dedup_vec, edge_kind_token, first_string_attr, has_family,
    insert_node, parse_rfc3339_utc, path_suffix_key, string_array_attr, CORRELATION_RULE_FAMILIES,
    LINUX_RULE_FAMILIES,
};

pub(crate) const MAX_CORRELATION_ARTIFACTS: usize = 250;
pub(crate) const MAX_CORRELATION_TIMELINE_ROWS: u32 = 250;
pub(crate) const RULE_TIMELINE_CONTEXT_LIMIT: usize = 3;
pub(crate) const RULE_TIMELINE_PROXIMITY_WINDOW_SECS: i64 = 24 * 60 * 60;

#[derive(Debug, Default)]
pub(crate) struct CorrelationSourceGroup {
    pub source_object_id: String,
    pub file: Option<domain::FileEntry>,
    pub artifacts: Vec<domain::artifact_query::ArtifactRow>,
    pub timelines: Vec<domain::timeline::query::TimelineRow>,
}

#[derive(Debug, Clone)]
pub(crate) struct CorrelationRuleMatch {
    pub artifact: domain::artifact_query::ArtifactRow,
    pub file: domain::FileEntry,
    pub kind: CorrelationEdgeKind,
    pub confidence: CorrelationConfidence,
    pub summary: String,
    pub caveat: String,
}

#[derive(Debug, Clone)]
pub(crate) struct CorrelationRuleGroup {
    pub file: domain::FileEntry,
    pub matches: Vec<CorrelationRuleMatch>,
    pub timelines: Vec<domain::timeline::query::TimelineRow>,
    pub timeline_signals: Vec<String>,
}
