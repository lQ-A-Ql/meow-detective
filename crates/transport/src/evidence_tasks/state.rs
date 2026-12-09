use domain::evidence_task::{EvidenceTask, EvidenceTaskKind, EvidenceTaskState};
use prost::Message;

use crate::{proto::meow::tasks::v1 as wire, CommandError};

pub fn task_to_proto(value: EvidenceTask) -> Result<wire::EvidenceTask, CommandError> {
    if value.case_id != value.input.binding().capture().source.case_id {
        return Err(CommandError::internal(
            "task input belongs to a different case",
        ));
    }
    if value
        .result
        .as_ref()
        .is_some_and(|result| result.kind() != value.kind)
    {
        return Err(CommandError::internal(
            "task result differs from its task kind",
        ));
    }
    Ok(wire::EvidenceTask {
        case_id: value.case_id,
        task_id: value.task_id,
        kind: kind(value.kind) as i32,
        state: state(value.state) as i32,
        input: Some(super::identity::to_proto(value.input)?),
        bytes_processed: value.bytes_processed,
        total_bytes: value.total_bytes,
        result: value.result.map(super::result::to_proto).transpose()?,
        error_code: value.error_code,
    })
}

pub fn response(result: Result<EvidenceTask, CommandError>) -> Vec<u8> {
    use wire::evidence_task_response::Result;
    wire::EvidenceTaskResponse {
        result: Some(match result.and_then(task_to_proto) {
            Ok(value) => Result::Value(Box::new(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

fn kind(value: EvidenceTaskKind) -> wire::EvidenceTaskKind {
    match value {
        EvidenceTaskKind::CarvePng => wire::EvidenceTaskKind::CarvePng,
        EvidenceTaskKind::CarveZip => wire::EvidenceTaskKind::CarveZip,
        EvidenceTaskKind::Digest => wire::EvidenceTaskKind::Digest,
        EvidenceTaskKind::NestedImport => wire::EvidenceTaskKind::NestedImport,
        EvidenceTaskKind::ContentIndex => wire::EvidenceTaskKind::ContentIndex,
        EvidenceTaskKind::RegistrySearch => wire::EvidenceTaskKind::RegistrySearch,
    }
}

fn state(value: EvidenceTaskState) -> wire::EvidenceTaskState {
    match value {
        EvidenceTaskState::Queued => wire::EvidenceTaskState::Queued,
        EvidenceTaskState::Running => wire::EvidenceTaskState::Running,
        EvidenceTaskState::Cancelling => wire::EvidenceTaskState::Cancelling,
        EvidenceTaskState::Completed => wire::EvidenceTaskState::Completed,
        EvidenceTaskState::Failed => wire::EvidenceTaskState::Failed,
        EvidenceTaskState::Cancelled => wire::EvidenceTaskState::Cancelled,
    }
}
