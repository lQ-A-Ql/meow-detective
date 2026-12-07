use domain::evidence_lineage::{
    Confidence, EvidenceScopeKind, LineageRelationKind, LineageStopReason, UnavailableReason,
    VerificationKind,
};

pub(super) fn relation(value: LineageRelationKind) -> &'static str {
    match value {
        LineageRelationKind::ContentDependency => "content_dependency",
        LineageRelationKind::RequiredInput => "required_input",
        LineageRelationKind::SelectedReplica => "selected_replica",
        LineageRelationKind::NativeRecovery => "native_recovery",
        LineageRelationKind::Observation => "observation",
        LineageRelationKind::DeploymentControl => "deployment_control",
        LineageRelationKind::Corroboration => "corroboration",
        LineageRelationKind::Conflict => "conflict",
    }
}

pub(super) fn reason(value: LineageStopReason) -> &'static str {
    match value {
        LineageStopReason::PageSize => "page_size",
        LineageStopReason::PageBytes => "page_bytes",
        LineageStopReason::NodeBudget => "node_budget",
        LineageStopReason::EdgeBudget => "edge_budget",
        LineageStopReason::DepthLimit => "depth_limit",
        LineageStopReason::TraversalLimit => "traversal_limit",
    }
}

pub(super) fn scope(value: EvidenceScopeKind) -> &'static str {
    match value {
        EvidenceScopeKind::Subject => "subject",
        EvidenceScopeKind::Bytes => "bytes",
        EvidenceScopeKind::Namespace => "namespace",
        EvidenceScopeKind::Keys => "keys",
        EvidenceScopeKind::Events => "events",
        EvidenceScopeKind::Runtime => "runtime",
        EvidenceScopeKind::Relation => "relation",
    }
}

pub(super) fn confidence(value: Confidence) -> &'static str {
    match value {
        Confidence::Candidate => "candidate",
        Confidence::Corroborated => "corroborated",
        Confidence::Proven => "proven",
        Confidence::Conflicted => "conflicted",
    }
}

pub(super) fn verification(value: VerificationKind) -> &'static str {
    match value {
        VerificationKind::ContentDigest => "content_digest",
        VerificationKind::NativeChecksum => "native_checksum",
        VerificationKind::RangeCoverage => "range_coverage",
        VerificationKind::NamespaceCoverage => "namespace_coverage",
        VerificationKind::KeyCoverage => "key_coverage",
        VerificationKind::EventCoverage => "event_coverage",
        VerificationKind::RuntimeCoverage => "runtime_coverage",
        VerificationKind::MetadataAnalysis => "metadata_analysis",
        VerificationKind::NativeConsistency => "native_consistency",
        VerificationKind::SemanticRelation => "semantic_relation",
        VerificationKind::LedgerConsistency => "ledger_consistency",
    }
}

pub(super) fn unavailable(value: UnavailableReason) -> &'static str {
    match value {
        UnavailableReason::SourceDeleted => "source_deleted",
        UnavailableReason::RevisionChanged => "revision_changed",
        UnavailableReason::GenerationUnavailable => "generation_unavailable",
        UnavailableReason::ReceiptMissing => "receipt_missing",
        UnavailableReason::ReceiptMismatch => "receipt_mismatch",
        UnavailableReason::VersionConflict => "version_conflict",
        UnavailableReason::LegacyUnlinked => "legacy_unlinked",
        UnavailableReason::RequiredInputUnavailable => "required_input_unavailable",
        UnavailableReason::NotCaptured => "not_captured",
        UnavailableReason::ParserChanged => "parser_changed",
        UnavailableReason::PolicyChanged => "policy_changed",
        UnavailableReason::NativeVersionChanged => "native_version_changed",
    }
}
