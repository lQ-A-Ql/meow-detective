mod display;
mod validation;

use serde::{Deserialize, Deserializer, Serialize};

pub use display::{
    EvidenceLineageAvailabilityDto, EvidenceLineageConfidenceDto,
    EvidenceLineageExecutionSummaryDto, EvidenceLineageFactSummaryDto, EvidenceLineageGapDto,
    EvidenceLineageKindDto, EvidenceLineageNodeSummaryDto, EvidenceLineageRangeDto,
    EvidenceLineageReferenceDto, EvidenceLineageScopeDto, EvidenceLineageScopeKindDto,
    EvidenceLineageSupportGroupDto, EvidenceLineageSupportMemberDto,
    EvidenceLineageSupportSemanticsDto, EvidenceLineageSupportSummaryDto,
    EvidenceLineageUnavailableReasonDto, EvidenceLineageVerificationKindDto,
};
pub use validation::{EvidenceLineageDtoError, MAX_LINEAGE_JSON_BYTES, MAX_LINEAGE_PAGE_BYTES};
type Result<T = ()> = std::result::Result<T, EvidenceLineageDtoError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLineageRelationDto {
    ContentDependency,
    RequiredInput,
    SelectedReplica,
    NativeRecovery,
    Observation,
    DeploymentControl,
    Corroboration,
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLineageStopReasonDto {
    PageSize,
    PageBytes,
    NodeBudget,
    EdgeBudget,
    DepthLimit,
    TraversalLimit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum EvidenceLineageEntryDto {
    Node {
        reference_json: String,
        depth: u16,
        /// Current case metadata; this field never rereads evidence bytes.
        availability_json: String,
        linked: bool,
        summary: EvidenceLineageNodeSummaryDto,
    },
    Fact {
        identity_json: String,
        content_sha256: String,
        /// Public semantic fields and support groups; arbitrary payload is not exposed.
        definition_json: String,
        relation: EvidenceLineageRelationDto,
        ledger_sequence: String,
        summary: EvidenceLineageFactSummaryDto,
    },
    Support {
        link_json: String,
        summary: EvidenceLineageSupportSummaryDto,
    },
    Execution {
        link_json: String,
        summary: EvidenceLineageExecutionSummaryDto,
    },
}

impl EvidenceLineageEntryDto {
    pub fn validate(&self) -> Result {
        match self {
            Self::Node {
                reference_json,
                depth,
                availability_json,
                summary,
                ..
            } => {
                validation::object(reference_json)?;
                validation::object(availability_json)?;
                summary.validate()?;
                if *depth > 64 {
                    return Err(EvidenceLineageDtoError::Budget);
                }
            }
            Self::Fact {
                identity_json,
                content_sha256,
                definition_json,
                ledger_sequence,
                summary,
                ..
            } => {
                validation::object(identity_json)?;
                validation::digest(content_sha256)?;
                validation::object(definition_json)?;
                summary.validate()?;
                if validation::decimal(ledger_sequence)? == 0 {
                    return Err(EvidenceLineageDtoError::Decimal);
                }
            }
            Self::Support { link_json, summary } => {
                validation::object(link_json)?;
                summary.validate()?;
            }
            Self::Execution { link_json, summary } => {
                validation::object(link_json)?;
                summary.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceLineagePageDto {
    pub subject_json: String,
    pub manifest_sha256: String,
    pub high_water: String,
    pub entries: Vec<EvidenceLineageEntryDto>,
    /// Total distinct references scheduled in this traversal, including pending references.
    pub nodes_visited: String,
    pub edges_visited: String,
    pub stop_reasons: Vec<EvidenceLineageStopReasonDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

impl EvidenceLineagePageDto {
    pub fn validate(&self) -> Result {
        validation::object(&self.subject_json)?;
        validation::digest(&self.manifest_sha256)?;
        validation::decimal(&self.high_water)?;
        validation::decimal(&self.nodes_visited)?;
        validation::decimal(&self.edges_visited)?;
        validation::cursor(self.next_cursor.as_deref())?;
        if self.entries.len() > 256 || self.stop_reasons.len() > 6 {
            return Err(EvidenceLineageDtoError::Budget);
        }
        let reasons = self
            .stop_reasons
            .iter()
            .collect::<std::collections::BTreeSet<_>>();
        if reasons.len() != self.stop_reasons.len() {
            return Err(EvidenceLineageDtoError::Budget);
        }
        for entry in &self.entries {
            entry.validate()?;
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for EvidenceLineagePageDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "EvidenceLineagePageDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            subject_json: String,
            manifest_sha256: String,
            high_water: String,
            entries: Vec<EvidenceLineageEntryDto>,
            nodes_visited: String,
            edges_visited: String,
            stop_reasons: Vec<EvidenceLineageStopReasonDto>,
            next_cursor: Option<String>,
        }
        let page = Record::deserialize(deserializer)?;
        page.validate().map_err(serde::de::Error::custom)?;
        Ok(page)
    }
}
