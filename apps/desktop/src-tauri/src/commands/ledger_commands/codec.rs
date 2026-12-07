use persistence_sqlite::repositories::ledger_repo::{LedgerBatch, LedgerEntry, LedgerProof};
use prost::Message;
use transport::{proto::meow::ledger::v1 as wire, CommandError};

fn batch(value: LedgerBatch) -> wire::Batch {
    wire::Batch {
        id: value.id,
        scope_key: value.scope_key,
        case_id: value.case_id,
        start_sequence: value.start_sequence,
        end_sequence: value.end_sequence,
        entry_count: value.entry_count,
        merkle_root: value.merkle_root,
        head_hash: value.head_hash,
        created_at: value.created_at,
    }
}

pub(super) fn snapshot_response(
    result: Result<app_services::ledger_service::LedgerSnapshot, CommandError>,
) -> Vec<u8> {
    use wire::snapshot_response::Result;
    wire::SnapshotResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::Snapshot {
                case_id: value.case_id,
                snapshot_id: value.snapshot_id,
                head_sequence: value.head_sequence,
                head_hash: value.head_hash,
                next_cursor: value.next_cursor,
                entries: value.entries.into_iter().map(entry).collect(),
                batches: value.batches.into_iter().map(batch).collect(),
                verification: Some(wire::Verification {
                    valid: value.verification.valid && value.batch_verification.valid,
                    entry_count: value.verification.entry_count,
                    head_hash: value.verification.head_hash,
                    first_error: value
                        .verification
                        .first_error
                        .or(value.batch_verification.first_error.clone()),
                    batches: Some(wire::BatchVerification {
                        valid: value.batch_verification.valid,
                        batch_count: value.batch_verification.batch_count,
                        first_error: value.batch_verification.first_error,
                    }),
                }),
            }),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

fn entry(value: LedgerEntry) -> wire::Entry {
    wire::Entry {
        id: value.id,
        scope_key: value.scope_key,
        case_id: value.case_id,
        audit_id: value.audit_id,
        sequence: value.sequence,
        actor_id: value.actor_id,
        action: value.action,
        resource_type: value.resource_type,
        resource_id: value.resource_id,
        details: value.details,
        previous_hash: value.previous_hash,
        entry_hash: value.entry_hash,
        created_at: value.created_at,
    }
}

pub(super) fn seal_response(result: Result<Option<LedgerBatch>, CommandError>) -> Vec<u8> {
    use wire::seal_response::Result;
    wire::SealResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::SealedBatch {
                value: value.map(batch),
            }),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn proof_response(result: Result<LedgerProof, CommandError>) -> Vec<u8> {
    use wire::proof_response::Result;
    wire::ProofResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::Proof {
                merkle_root: value.batch.merkle_root.clone(),
                batch: Some(batch(value.batch)),
                sequence: value.sequence,
                entry_hash: value.entry_hash,
                leaf_index: value.proof.leaf_index,
                leaf_count: value.proof.leaf_count,
                steps: value
                    .proof
                    .steps
                    .into_iter()
                    .map(|step| wire::ProofStep {
                        sibling_hash: step.sibling_hash,
                        sibling_on_left: step.sibling_on_left,
                    })
                    .collect(),
            }),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/ledger_proto.rs"]
mod tests;
