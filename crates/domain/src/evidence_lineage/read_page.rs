use crate::structure::NativeVersion;

use super::{
    AssertionDefinition, AssertionIdentity, Confidence, EvidenceAvailability, EvidenceLineageError,
    EvidenceRef, EvidenceScope, ExecutionEvidenceLink, LineageRelationKind, SupportGroup,
    SupportMember, SupportSemantics,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LineageStopReason {
    PageSize,
    PageBytes,
    NodeBudget,
    EdgeBudget,
    DepthLimit,
    TraversalLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineageFact {
    pub subject: EvidenceRef,
    pub predicate: String,
    pub scope: EvidenceScope,
    pub native_versions: Vec<NativeVersion>,
    pub fixed_inputs: Vec<EvidenceRef>,
    pub support_groups: Vec<SupportGroup>,
    pub confidence: Confidence,
    pub assessment_rule: String,
    pub parser_id: String,
    pub parser_version: String,
    pub policy_version: String,
}

impl From<&AssertionDefinition> for LineageFact {
    fn from(value: &AssertionDefinition) -> Self {
        Self {
            subject: value.subject.clone(),
            predicate: value.predicate.clone(),
            scope: value.scope.clone(),
            native_versions: value.native_versions.clone(),
            fixed_inputs: value.fixed_inputs.clone(),
            support_groups: value.support_groups.clone(),
            confidence: value.confidence,
            assessment_rule: value.assessment_rule.clone(),
            parser_id: value.parser_id.clone(),
            parser_version: value.parser_version.clone(),
            policy_version: value.policy_version.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineageSupportGroup {
    pub group_id: String,
    pub scope: EvidenceScope,
    pub semantics: SupportSemantics,
    pub member_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineageSupport {
    pub link_id: String,
    pub assertion: AssertionIdentity,
    pub relation: LineageRelationKind,
    pub subject: EvidenceRef,
    pub input: EvidenceRef,
    pub required: bool,
    pub group: Option<LineageSupportGroup>,
    pub member: Option<SupportMember>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineageEntry {
    Node {
        reference: EvidenceRef,
        depth: u16,
        availability: EvidenceAvailability,
        linked: bool,
    },
    Fact {
        identity: AssertionIdentity,
        content_sha256: String,
        definition: LineageFact,
        relation: LineageRelationKind,
        ledger_sequence: u64,
    },
    Support {
        link: LineageSupport,
    },
    Execution {
        link: ExecutionEvidenceLink,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineagePage {
    pub subject: EvidenceRef,
    pub manifest_sha256: String,
    pub high_water: u64,
    pub entries: Vec<LineageEntry>,
    pub nodes_visited: u64,
    pub edges_visited: u64,
    pub stop_reasons: Vec<LineageStopReason>,
    pub next_cursor: Option<String>,
}

pub struct LineagePageSizing {
    pub entry_bytes: fn(&LineageEntry) -> Result<usize, EvidenceLineageError>,
    pub response_bytes: fn(&LineagePage, usize) -> Result<usize, EvidenceLineageError>,
}
