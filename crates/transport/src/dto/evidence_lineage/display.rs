mod validation;

use serde::{Deserialize, Serialize};

use crate::dto::StructureCoverageSummaryDto;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLineageKindDto {
    SourceRevision,
    Observation,
    ObjectVersion,
    File,
    Artifact,
    Timeline,
    Finding,
    Report,
    Receipt,
    Assertion,
    Target,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageReferenceDto {
    pub reference_json: String,
    pub kind: EvidenceLineageKindDto,
    pub case_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_version_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assertion_version_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLineageScopeKindDto {
    Subject,
    Bytes,
    Namespace,
    Keys,
    Events,
    Runtime,
    Relation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageRangeDto {
    pub start: String,
    pub length: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageScopeDto {
    pub space: EvidenceLineageScopeKindDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_size: Option<String>,
    pub ranges: Vec<EvidenceLineageRangeDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector_sha256: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLineageConfidenceDto {
    Candidate,
    Corroborated,
    Proven,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageFactSummaryDto {
    pub subject: EvidenceLineageReferenceDto,
    pub predicate: String,
    pub confidence: EvidenceLineageConfidenceDto,
    pub scope: EvidenceLineageScopeDto,
    pub native_versions: Vec<String>,
    pub assessment_rule: String,
    pub parser_id: String,
    pub parser_version: String,
    pub policy_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum EvidenceLineageSupportSemanticsDto {
    AllRequired,
    SelectedReplica {
        selected: EvidenceLineageReferenceDto,
        selection_witness_sha256: String,
    },
    NativeRecovery {
        algorithm_id: String,
        algorithm_version: String,
        parameters_sha256: String,
        version_witness_sha256: String,
        version_conditions: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageSupportGroupDto {
    pub group_id: String,
    pub scope: EvidenceLineageScopeDto,
    pub semantics: EvidenceLineageSupportSemanticsDto,
    pub member_count: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageSupportMemberDto {
    pub role: String,
    pub scope: EvidenceLineageScopeDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageSupportSummaryDto {
    pub link_id: String,
    pub assertion_version_id: String,
    pub relation: super::EvidenceLineageRelationDto,
    pub subject: EvidenceLineageReferenceDto,
    pub input: EvidenceLineageReferenceDto,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<EvidenceLineageSupportGroupDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<EvidenceLineageSupportMemberDto>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLineageVerificationKindDto {
    ContentDigest,
    NativeChecksum,
    RangeCoverage,
    NamespaceCoverage,
    KeyCoverage,
    EventCoverage,
    RuntimeCoverage,
    MetadataAnalysis,
    NativeConsistency,
    SemanticRelation,
    LedgerConsistency,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageExecutionSummaryDto {
    pub link_id: String,
    pub subject: EvidenceLineageReferenceDto,
    pub run_id: String,
    pub work_key: String,
    pub attempt_id: String,
    pub receipt_id: String,
    pub verification_kind: EvidenceLineageVerificationKindDto,
    pub scope: EvidenceLineageScopeDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<StructureCoverageSummaryDto>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLineageUnavailableReasonDto {
    SourceDeleted,
    RevisionChanged,
    GenerationUnavailable,
    ReceiptMissing,
    ReceiptMismatch,
    VersionConflict,
    LegacyUnlinked,
    RequiredInputUnavailable,
    NotCaptured,
    ParserChanged,
    PolicyChanged,
    NativeVersionChanged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageGapDto {
    pub subject: EvidenceLineageReferenceDto,
    pub reason: EvidenceLineageUnavailableReasonDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum EvidenceLineageAvailabilityDto {
    Available,
    Unavailable { gaps: Vec<EvidenceLineageGapDto> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineageNodeSummaryDto {
    pub reference: EvidenceLineageReferenceDto,
    pub availability: EvidenceLineageAvailabilityDto,
}
