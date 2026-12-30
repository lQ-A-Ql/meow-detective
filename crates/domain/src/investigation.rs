use serde::{Deserialize, Serialize};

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
    pub judgments: Vec<JudgmentEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TopologyJudgment {
    pub snapshot_id: String,
    pub source_id: String,
    pub role: String,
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
        let member = self
            .members
            .iter()
            .find(|m| m.source_id == value.source_id && m.role == value.role);
        if member.is_some_and(|m| {
            m.confidence == "conflicted"
                || (m.confidence == "proven" && value.decision == JudgmentDecision::Reject)
        }) {
            return "JUDGMENT_CONFLICT";
        }
        if self.id != value.snapshot_id {
            return "REVIEW_REQUIRED";
        }
        "RECORDED"
    }
}
