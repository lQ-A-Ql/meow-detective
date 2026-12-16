use std::path::Path;

use super::{input, record, EvidenceTaskError, EvidenceTaskPlan};
use domain::{evidence_task::EvidenceTaskRequest, CaseId};
use persistence_sqlite::repositories::EvidenceTaskRecord;
use persistence_sqlite::repositories::EvidenceTaskRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteSession;
use persistence_sqlite::CaseWriteTx;

pub fn plan(
    connection: &mut CaseWriteSession,
    root: &Path,
    case: &CaseId,
    request: EvidenceTaskRequest,
    registry: Option<super::PreparedRegistryInput>,
) -> Result<EvidenceTaskPlan, EvidenceTaskError> {
    connection.with_immediate_tx(|transaction| {
        plan_in_transaction(transaction, root, case, request, registry)
    })
}

pub fn plan_in_transaction(
    connection: &CaseWriteTx<'_>,
    root: &Path,
    case: &CaseId,
    request: EvidenceTaskRequest,
    registry: Option<super::PreparedRegistryInput>,
) -> Result<EvidenceTaskPlan, EvidenceTaskError> {
    let input = input::prepare(connection, root, case, &request, registry)?;
    let request_json = serde_json::to_string(&request)?;
    let fingerprint = domain::structure::canonical_identity_digest(
        "evidence-task-v2",
        &(&request, input.identity()),
    )?;
    input.validate(connection, root, case, &request)?;
    if let Some(previous) = EvidenceTaskRepo::new(connection).reusable(&case.0, &fingerprint)? {
        let force =
            matches!(&request, EvidenceTaskRequest::Digest(request) if request.force_recompute);
        if previous.state != "completed"
            || (!force && completed_digest_is_current(connection, &request, &input, &previous)?)
        {
            let task = record::task(previous)?;
            if &task.input != input.identity() {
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
    if EvidenceTaskRepo::new(connection).active_count(&case.0)? >= 32 {
        return Err(EvidenceTaskError::QueueFull);
    }
    let kind = request.kind();
    let id = JobRepo::new(connection).create(&case.0, kind.as_str())?;
    let stored = EvidenceTaskRecord {
        task_id: id.0,
        case_id: case.0.clone(),
        kind: kind.as_str().into(),
        state: "queued".into(),
        request_json,
        fingerprint,
        input_json: serde_json::to_string(input.identity())?,
        bytes_processed: 0,
        total_bytes: 0,
        result_json: None,
        error_code: None,
    };
    EvidenceTaskRepo::new(connection).insert(&stored)?;
    input.scope().validate_full()?;
    Ok(EvidenceTaskPlan {
        task: record::task(stored)?,
        request,
        input,
        launch: true,
    })
}

fn completed_digest_is_current(
    connection: &(impl CaseReadAccess + ?Sized),
    request: &EvidenceTaskRequest,
    input: &super::PreparedTaskInput,
    stored: &EvidenceTaskRecord,
) -> Result<bool, EvidenceTaskError> {
    let EvidenceTaskRequest::Digest(request) = request else {
        return Ok(false);
    };
    let task = record::task(stored.clone())?;
    let Some(domain::evidence_task::EvidenceTaskResult::Digest(result)) = task.result else {
        return Err(EvidenceTaskError::InvalidState(
            "Completed digest task has no digest result",
        ));
    };
    super::digest::persisted_result_matches(connection, request, input, &result)
}

pub fn plan_relaunch(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    task_id: &str,
) -> Result<EvidenceTaskPlan, EvidenceTaskError> {
    let stored = EvidenceTaskRepo::new(connection)
        .find(&case.0, task_id)?
        .ok_or(EvidenceTaskError::NotFound)?;
    let request: EvidenceTaskRequest = serde_json::from_str(&stored.request_json)?;
    let task = record::task(stored)?;
    let registry = match &task.input {
        domain::evidence_task::TaskInputIdentity::Source { .. } => None,
        domain::evidence_task::TaskInputIdentity::RegistrySession { .. } => {
            return Err(EvidenceTaskError::InvalidInput(
                "Registry task must be submitted from its live session".into(),
            ))
        }
    };
    let input = input::prepare(connection, root, case, &request, registry)?;
    if input.identity() != &task.input {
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
