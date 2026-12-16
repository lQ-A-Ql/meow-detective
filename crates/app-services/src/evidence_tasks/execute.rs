use std::{path::Path, sync::atomic::AtomicBool};

use super::{EvidenceTaskError, PreparedTaskInput};
use domain::{
    evidence_task::{self as model, EvidenceTaskRequest},
    CaseId,
};

pub fn execute_carving(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: &model::CarvingRequest,
    input: &PreparedTaskInput,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<model::CarvingSummary, EvidenceTaskError> {
    let (task, format) = match input.request() {
        EvidenceTaskRequest::CarveZip(_) => (
            EvidenceTaskRequest::CarveZip(request.clone()),
            crate::carving_service::run::Format::Zip,
        ),
        EvidenceTaskRequest::CarvePng(_) => (
            EvidenceTaskRequest::CarvePng(request.clone()),
            crate::carving_service::run::Format::Png,
        ),
        _ => {
            return Err(EvidenceTaskError::InvalidState(
                "prepared task does not select a carving format",
            ))
        }
    };
    input.validate(connection, root, case, &task)?;
    let range = crate::carving_service::access::CarvingRange {
        source_id: &request.source_revision.source_id,
        offset: request.offset,
        length: request.length,
    };
    let model::TaskInputIdentity::Source {
        input_fingerprint, ..
    } = input.identity()
    else {
        return Err(EvidenceTaskError::InvalidState(
            "carving requires a source identity",
        ));
    };
    let result = crate::carving_service::run::execute(
        connection,
        root,
        case,
        crate::carving_service::run::CarvingInput {
            range,
            format,
            read_scope: input.scope(),
            input_fingerprint,
        },
        cancel,
        progress,
    )?;
    input.scope().validate_full()?;
    Ok(result)
}
