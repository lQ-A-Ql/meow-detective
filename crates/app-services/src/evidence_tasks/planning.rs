use std::path::Path;

use domain::{evidence_task::EvidenceTaskRequest, CaseId};
use persistence_sqlite::repositories::{
    evidence_task_repo::{EvidenceTaskRecord, EvidenceTaskRepo},
    job_repo::JobRepo,
};
use transport::CommandError;

use super::{input, record, EvidenceTaskPlan};

pub fn plan(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    request: EvidenceTaskRequest,
    registry: Option<super::PreparedRegistryInput>,
) -> Result<EvidenceTaskPlan, CommandError> {
    let input = input::prepare(connection, root, case, &request, registry)?;
    let request_json = serde_json::to_string(&request).map_err(CommandError::from_service_error)?;
    let fingerprint = domain::structure::canonical_identity_digest(
        "evidence-task-v2",
        &(&request, &input.identity),
    )
    .map_err(CommandError::from_service_error)?;
    let transaction = connection
        .is_autocommit()
        .then(|| {
            rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )
        })
        .transpose()
        .map_err(CommandError::from_service_error)?;
    if let Some(previous) = EvidenceTaskRepo::new(connection)
        .reusable(&case.0, &fingerprint)
        .map_err(CommandError::from_service_error)?
    {
        let force =
            matches!(&request, EvidenceTaskRequest::Digest(request) if request.force_recompute);
        if previous.state != "completed"
            || (!force && completed_digest_is_current(connection, &request, &input, &previous)?)
        {
            let task = record::task(previous)?;
            if task.input != input.identity {
                return Err(input::changed());
            }
            return Ok(EvidenceTaskPlan {
                task,
                request,
                input,
                launch: false,
            });
        }
    }
    if EvidenceTaskRepo::new(connection)
        .active_count(&case.0)
        .map_err(CommandError::from_service_error)?
        >= 32
    {
        return Err(CommandError::conflict("Evidence task queue is full"));
    }
    input.validate(connection, root, case, &request)?;
    let kind = request.kind();
    let id = JobRepo::new(connection)
        .create(&case.0, kind.as_str())
        .map_err(CommandError::from_service_error)?;
    let stored = EvidenceTaskRecord {
        task_id: id.0,
        case_id: case.0.clone(),
        kind: kind.as_str().into(),
        state: "queued".into(),
        request_json,
        fingerprint,
        input_json: serde_json::to_string(&input.identity)
            .map_err(CommandError::from_service_error)?,
        bytes_processed: 0,
        total_bytes: 0,
        result_json: None,
        error_code: None,
    };
    EvidenceTaskRepo::new(connection)
        .insert(&stored)
        .map_err(CommandError::from_service_error)?;
    input
        .scope
        .validate_full()
        .map_err(CommandError::from_service_error)?;
    if let Some(transaction) = transaction {
        transaction
            .commit()
            .map_err(CommandError::from_service_error)?;
    }
    Ok(EvidenceTaskPlan {
        task: record::task(stored)?,
        request,
        input,
        launch: true,
    })
}

fn completed_digest_is_current(
    connection: &rusqlite::Connection,
    request: &EvidenceTaskRequest,
    input: &super::PreparedTaskInput,
    stored: &EvidenceTaskRecord,
) -> Result<bool, CommandError> {
    let EvidenceTaskRequest::Digest(request) = request else {
        return Ok(false);
    };
    let task = record::task(stored.clone())?;
    let Some(domain::evidence_task::EvidenceTaskResult::Digest(result)) = task.result else {
        return Err(CommandError::internal(
            "Completed digest task has no digest result",
        ));
    };
    let domain::evidence_task::TaskInputIdentity::Source {
        input_fingerprint,
        binding,
    } = &input.identity
    else {
        return Err(CommandError::internal("Digest input is not source bound"));
    };
    let source = &binding.capture().source;
    let file = match &request.target {
        domain::evidence_task::DigestTarget::File(reference) => Some(
            source_kernel::source_db::GlobalFileId::new(
                domain::DataSourceId(source.source_id.clone()),
                domain::FileEntryId(reference.local_id().expect("validated file").into()),
            )
            .encode()
            .0,
        ),
        _ => None,
    };
    let partition = match &request.target {
        domain::evidence_task::DigestTarget::Partition {
            partition_index, ..
        } => Some(*partition_index),
        _ => None,
    };
    let values =
        persistence_sqlite::repositories::evidence_digest_repo::EvidenceDigestRepo::new(connection)
            .list(
                &source.case_id,
                &source.source_id,
                file.as_deref(),
                partition,
            )
            .map_err(CommandError::from_service_error)?;
    Ok(values.into_iter().any(|record| {
        record.scope == format!("{:?}", result.scope)
            && record.algorithm == result.algorithm.label()
            && record.file_id == file
            && record.partition_index == partition
            && record.status == "completed"
            && record.source_revision == *input_fingerprint
            && record.value == result.value
            && record.byte_length == result.byte_length
    }))
}

pub fn plan_relaunch(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    task_id: &str,
) -> Result<EvidenceTaskPlan, CommandError> {
    let stored = EvidenceTaskRepo::new(connection)
        .find(&case.0, task_id)
        .map_err(CommandError::from_service_error)?
        .ok_or_else(|| CommandError::not_found("Evidence task"))?;
    let request: EvidenceTaskRequest =
        serde_json::from_str(&stored.request_json).map_err(CommandError::from_service_error)?;
    let task = record::task(stored)?;
    let registry = match &task.input {
        domain::evidence_task::TaskInputIdentity::Source { .. } => None,
        domain::evidence_task::TaskInputIdentity::RegistrySession { .. } => {
            return Err(CommandError::invalid_input(
                "Registry task must be submitted from its live session",
            ))
        }
    };
    let input = input::prepare(connection, root, case, &request, registry)?;
    if input.identity != task.input {
        return Err(input::changed());
    }
    let launch = task.state == domain::evidence_task::EvidenceTaskState::Queued;
    Ok(EvidenceTaskPlan {
        task,
        request,
        input,
        launch,
    })
}
