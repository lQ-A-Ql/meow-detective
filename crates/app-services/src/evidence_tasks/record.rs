use domain::evidence_task::{EvidenceTask, EvidenceTaskKind, EvidenceTaskState};
use persistence_sqlite::repositories::evidence_task_repo::EvidenceTaskRecord;
use transport::CommandError;

pub(super) fn task(record: EvidenceTaskRecord) -> Result<EvidenceTask, CommandError> {
    let kind = match record.kind.as_str() {
        "carvePng" => EvidenceTaskKind::CarvePng,
        "carveZip" => EvidenceTaskKind::CarveZip,
        "digest" => EvidenceTaskKind::Digest,
        "nestedImport" => EvidenceTaskKind::NestedImport,
        "contentIndex" => EvidenceTaskKind::ContentIndex,
        "registrySearch" => EvidenceTaskKind::RegistrySearch,
        _ => {
            return Err(CommandError::internal(
                "Stored evidence task kind is invalid",
            ))
        }
    };
    let state = match record.state.as_str() {
        "queued" => EvidenceTaskState::Queued,
        "running" => EvidenceTaskState::Running,
        "cancelling" => EvidenceTaskState::Cancelling,
        "completed" => EvidenceTaskState::Completed,
        "failed" => EvidenceTaskState::Failed,
        "cancelled" => EvidenceTaskState::Cancelled,
        _ => {
            return Err(CommandError::internal(
                "Stored evidence task state is invalid",
            ))
        }
    };
    let input: domain::evidence_task::TaskInputIdentity = serde_json::from_str(&record.input_json)
        .map_err(|_| CommandError::internal("Stored evidence task input is invalid"))?;
    if input.binding().capture().source.case_id != record.case_id {
        return Err(CommandError::internal(
            "Stored evidence task case differs from its input",
        ));
    }
    let result: Option<domain::evidence_task::EvidenceTaskResult> = record
        .result_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| CommandError::internal("Stored task result is invalid"))?;
    if result.as_ref().is_some_and(|result| result.kind() != kind) {
        return Err(CommandError::internal(
            "Stored task result differs from its kind",
        ));
    }
    Ok(EvidenceTask {
        case_id: record.case_id,
        task_id: record.task_id,
        kind,
        state,
        input,
        bytes_processed: record.bytes_processed,
        total_bytes: record.total_bytes,
        result,
        error_code: record.error_code,
    })
}
