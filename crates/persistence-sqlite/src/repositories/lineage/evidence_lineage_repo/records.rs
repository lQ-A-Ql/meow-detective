use domain::evidence_lineage::{
    AssertionIdentity, AssertionSemanticVersion, EvidenceRef, LineageDirection,
    LineageRelationKind, LineageSnapshot, SupportMember,
};
use serde::{Deserialize, Serialize};

use super::{LineagePageRequest, ProjectionRequest};

#[derive(Debug, Clone, Copy)]
pub enum HeadExpectation<'a> {
    Preserve,
    Absent,
    Version(&'a AssertionIdentity),
}

#[derive(Debug, Clone)]
pub struct AssertionPublication<'a> {
    pub version: &'a AssertionSemanticVersion,
    pub relation: LineageRelationKind,
    pub head: HeadExpectation<'a>,
    pub actor_id: &'a str,
    pub projections: &'a [ProjectionRequest],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssertionPublicationResult {
    pub created: bool,
    pub head_changed: bool,
    pub ledger_sequence: u64,
    pub projection_intent_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssertionVersionRecord {
    pub version: AssertionSemanticVersion,
    pub relation: LineageRelationKind,
    pub ledger_sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssertionHeadChange {
    pub identity: AssertionIdentity,
    pub previous: Option<AssertionIdentity>,
    pub ledger_sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceSupportLink {
    pub id: String,
    pub assertion: AssertionIdentity,
    pub subject: EvidenceRef,
    pub input: EvidenceRef,
    pub relation: LineageRelationKind,
    pub group_id: Option<String>,
    pub member: Option<SupportMember>,
    pub required: bool,
}

impl EvidenceSupportLink {
    pub fn canonical_id(&self) -> Result<String, domain::structure::CanonicalIdentityError> {
        domain::structure::canonical_identity(
            "evidence-support-link-v1",
            &(
                &self.assertion,
                &self.subject,
                &self.input,
                self.relation,
                &self.group_id,
                &self.member,
                self.required,
            ),
        )
    }
}

#[derive(Debug, Clone)]
pub struct AdjacencyQuery<'a> {
    pub subject: &'a EvidenceRef,
    pub direction: LineageDirection,
    pub relations: &'a [LineageRelationKind],
    pub snapshot: &'a LineageSnapshot,
    pub page: LineagePageRequest,
}
