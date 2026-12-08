use std::{path::Path, sync::atomic::AtomicBool};

use domain::{
    evidence_task::{self as model, EvidenceTaskRequest},
    CaseId,
};
use transport::CommandError;

use super::PreparedTaskInput;

pub fn execute(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    request: &model::CalculateEvidenceDigestRequest,
    input: &PreparedTaskInput,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<model::EvidenceDigest, CommandError> {
    input.validate(
        connection,
        root,
        case,
        &EvidenceTaskRequest::Digest(request.clone()),
    )?;
    let source = request.target.source().expect("validated digest source");
    let file_id = match &request.target {
        model::DigestTarget::File(file) => Some(
            source_kernel::source_db::GlobalFileId::new(
                domain::DataSourceId(source.source_id.clone()),
                domain::FileEntryId(file.local_id().expect("validated file").into()),
            )
            .encode()
            .0,
        ),
        _ => None,
    };
    let partition = match &request.target {
        model::DigestTarget::Partition {
            partition_index, ..
        } => Some(*partition_index),
        _ => None,
    };
    evidence_access::digest_service::calculate_evidence_digest_with_scope(
        connection,
        root,
        case,
        request.target.scope(),
        request.algorithm,
        evidence_access::digest_service::DigestTarget {
            data_source_id: Some(&source.source_id),
            file_id: file_id.as_deref(),
            partition_index: partition,
        },
        evidence_access::digest_service::DigestExecution {
            cancelled: cancel,
            progress,
        },
        &input.scope,
    )
    .map_err(CommandError::from_typed_service_error)
}
