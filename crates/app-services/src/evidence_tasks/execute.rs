use std::{path::Path, sync::atomic::AtomicBool};

use super::{EvidenceTaskError, PreparedTaskInput};
use domain::{
    evidence_task::{self as model, EvidenceTaskRequest},
    CaseId,
};

pub fn execute_carving(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    request: &model::CarvingRequest,
    input: &PreparedTaskInput,
    zip: bool,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<model::CarvingSummary, EvidenceTaskError> {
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
        range,
        if zip {
            crate::carving_service::run::Format::Zip
        } else {
            crate::carving_service::run::Format::Png
        },
        input.scope(),
        input_fingerprint,
        cancel,
        progress,
    )?;
    input.scope().validate_full()?;
    Ok(result)
}
