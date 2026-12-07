use std::{path::Path, sync::atomic::AtomicBool};

use domain::{
    evidence_task::{self as model, EvidenceTaskRequest},
    CaseId,
};
use transport::CommandError;

use super::PreparedTaskInput;

pub fn execute_carving(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    request: &model::CarvingRequest,
    input: &PreparedTaskInput,
    zip: bool,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<model::CarvingSummary, CommandError> {
    let task = if zip {
        EvidenceTaskRequest::CarveZip(request.clone())
    } else {
        EvidenceTaskRequest::CarvePng(request.clone())
    };
    input.validate(connection, root, case, &task)?;
    let range = crate::carving_service::access::CarvingRange {
        source_id: &request.source_revision.source_id,
        offset: request.offset,
        length: request.length,
    };
    let result = crate::carving_service::run::execute(
        connection,
        root,
        case,
        range,
        if zip {
            crate::carving_service::run::Format::Zip
        } else {
            crate::carving_service::run::Format::Png
        },
        &input.scope,
        cancel,
        progress,
    )?;
    input
        .scope
        .validate_full()
        .map_err(CommandError::from_service_error)?;
    Ok(result)
}
