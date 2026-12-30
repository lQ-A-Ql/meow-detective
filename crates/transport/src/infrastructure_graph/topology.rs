use domain::investigation::{ClusterSnapshot, JudgmentDecision, TopologyJudgment};
use prost::Message;

use super::{wire, CommandError};

pub fn judgment_request(
    value: wire::RecordTopologyJudgmentRequest,
) -> Result<(String, TopologyJudgment), CommandError> {
    let input = value
        .judgment
        .ok_or_else(|| CommandError::invalid_input("Missing relationship judgment"))?;
    let actor = input.actor.trim();
    let reason = input.reason.trim();
    if !(1..=256).contains(&actor.chars().count())
        || !(1..=4096).contains(&reason.chars().count())
        || input.source_id.is_empty()
        || input.target_id.is_empty()
        || input
            .valid_from
            .zip(input.valid_until)
            .is_some_and(|(start, end)| start >= end)
        || input.snapshot_id.is_empty()
        || input.role.is_empty()
    {
        return Err(CommandError::invalid_input("Invalid relationship judgment"));
    }
    Ok((
        value.case_id,
        TopologyJudgment {
            snapshot_id: input.snapshot_id,
            source_id: input.source_id,
            target_id: input.target_id,
            valid_from: input.valid_from,
            valid_until: input.valid_until,
            role: input.role,
            decision: match input.decision.as_str() {
                "confirm" => JudgmentDecision::Confirm,
                "reject" => JudgmentDecision::Reject,
                "revoke" => JudgmentDecision::Revoke,
                "dismiss" => JudgmentDecision::Dismiss,
                _ => return Err(CommandError::invalid_input("Invalid judgment decision")),
            },
            actor: actor.into(),
            reason: reason.into(),
            previous_event: input.previous_event,
        },
    ))
}

fn snapshot(value: ClusterSnapshot) -> wire::ClusterSnapshot {
    let judgments = value
        .judgments
        .iter()
        .map(|event| {
            let item = &event.judgment;
            wire::JudgmentEvent {
                sequence: event.sequence,
                recorded_at: event.recorded_at.clone(),
                review_state: value.review_state(event).into(),
                judgment: Some(wire::TopologyJudgment {
                    snapshot_id: item.snapshot_id.clone(),
                    source_id: item.source_id.clone(),
                    target_id: item.target_id.clone(),
                    valid_from: item.valid_from,
                    valid_until: item.valid_until,
                    role: item.role.clone(),
                    decision: match item.decision {
                        JudgmentDecision::Confirm => "confirm",
                        JudgmentDecision::Reject => "reject",
                        JudgmentDecision::Revoke => "revoke",
                        JudgmentDecision::Dismiss => "dismiss",
                    }
                    .into(),
                    actor: item.actor.clone(),
                    reason: item.reason.clone(),
                    previous_event: item.previous_event,
                }),
            }
        })
        .collect();
    wire::ClusterSnapshot {
        sequence: value.sequence,
        id: value.id,
        scope_id: value.scope_id,
        kind: value.kind,
        name: value.name,
        current: value.current,
        history_count: value.history_count,
        relations: value
            .relations
            .into_iter()
            .map(|relation| wire::ClusterRelation {
                source_id: relation.source_id,
                target_id: relation.target_id,
                source_label: relation.source_label,
                target_label: relation.target_label,
                role: relation.role,
                confidence: relation.confidence,
                storage_version: relation.storage_version,
                evidence: relation
                    .evidence
                    .into_iter()
                    .map(|item| wire::RelationEvidence {
                        source_id: item.source_id,
                        revision: item.revision,
                        assertion_id: item.assertion_id,
                        file_id: item.file_id,
                        version: item.version,
                        observed_at: item.observed_at,
                    })
                    .collect(),
            })
            .collect(),
        members: value
            .members
            .into_iter()
            .map(|member| wire::ClusterMember {
                source_id: member.source_id,
                revision: member.revision,
                role: member.role,
                confidence: member.confidence,
                evidence_id: member.evidence_id,
            })
            .collect(),
        judgments,
    }
}

pub fn snapshots_response(result: Result<Vec<ClusterSnapshot>, CommandError>) -> Vec<u8> {
    use wire::list_cluster_scopes_response::Result;
    wire::ListClusterScopesResponse {
        result: Some(match result {
            Ok(mut rows) => {
                let next_sequence = (rows.len() > 64).then(|| rows[63].sequence);
                rows.truncate(64);
                Result::Value(wire::ClusterSnapshotPage {
                    snapshots: rows.into_iter().map(snapshot).collect(),
                    next_sequence,
                })
            }
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn judgment_response(result: Result<u64, CommandError>) -> Vec<u8> {
    use wire::record_topology_judgment_response::Result;
    wire::RecordTopologyJudgmentResponse {
        result: Some(match result {
            Ok(sequence) => Result::Value(sequence),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
