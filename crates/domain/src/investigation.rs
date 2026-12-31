use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StorageReference {
    Rbd {
        fsid: String,
        pool: Option<i64>,
        image: String,
    },
    CephFs {
        fsid: String,
        name: String,
    },
    LogicalVolume {
        vg: String,
        lv: String,
    },
    PublishedSource {
        id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelationObservation {
    pub source_id: String,
    pub target_id: String,
    pub role: String,
    pub source_label: String,
    pub target_label: String,
    pub confidence: String,
    pub file_id: Option<String>,
    pub version: Option<String>,
    pub observed_at: Option<i64>,
    pub storage: Option<StorageReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelationEvidence {
    pub source_id: String,
    pub revision: u64,
    pub assertion_id: String,
    pub file_id: Option<String>,
    pub version: Option<String>,
    pub observed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClusterRelation {
    pub source_id: String,
    pub target_id: String,
    pub role: String,
    pub source_label: String,
    pub target_label: String,
    pub confidence: String,
    pub storage_version: Option<String>,
    pub evidence: BTreeSet<RelationEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClusterMember {
    pub source_id: String,
    pub revision: u64,
    pub role: String,
    pub confidence: String,
    pub evidence_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterSnapshot {
    pub sequence: u64,
    pub id: String,
    pub scope_id: String,
    pub kind: String,
    pub name: String,
    pub current: bool,
    pub history_count: u64,
    pub members: Vec<ClusterMember>,
    pub relations: Vec<ClusterRelation>,
    pub judgments: Vec<JudgmentEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TopologyJudgment {
    pub snapshot_id: String,
    pub source_id: String,
    pub target_id: String,
    pub role: String,
    pub valid_from: Option<i64>,
    pub valid_until: Option<i64>,
    pub decision: JudgmentDecision,
    pub actor: String,
    pub reason: String,
    pub previous_event: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgmentDecision {
    Confirm,
    Reject,
    Revoke,
    Dismiss,
}

impl JudgmentDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Reject => "reject",
            Self::Revoke => "revoke",
            Self::Dismiss => "dismiss",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "confirm" => Some(Self::Confirm),
            "reject" => Some(Self::Reject),
            "revoke" => Some(Self::Revoke),
            "dismiss" => Some(Self::Dismiss),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgmentEvent {
    pub sequence: u64,
    pub recorded_at: String,
    pub judgment: TopologyJudgment,
}

impl ClusterSnapshot {
    pub fn review_state(&self, event: &JudgmentEvent) -> &'static str {
        let value = &event.judgment;
        if value.decision == JudgmentDecision::Revoke {
            return "REVOKED";
        }
        if value.decision == JudgmentDecision::Dismiss {
            return "DISMISSED";
        }
        let Some(relation) = self.relations.iter().find(|edge| {
            edge.source_id == value.source_id
                && edge.target_id == value.target_id
                && edge.role == value.role
        }) else {
            return "UNMATCHED_ENDPOINT";
        };
        if !relation.evidence.is_empty()
            && relation.evidence.iter().all(|proof| {
                proof.observed_at.is_some_and(|at| {
                    value.valid_from.is_some_and(|start| at < start)
                        || value.valid_until.is_some_and(|end| at >= end)
                })
            })
        {
            return "OUTSIDE_PERIOD";
        }
        if relation.confidence == "conflicted"
            || (relation.confidence == "proven" && value.decision == JudgmentDecision::Reject)
        {
            return "JUDGMENT_CONFLICT";
        }
        if self.id != value.snapshot_id {
            return "REVIEW_REQUIRED";
        }
        "RECORDED"
    }
}
