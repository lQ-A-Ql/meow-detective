use std::{path::Path, sync::atomic::AtomicBool};

use super::{EvidenceTaskError, PreparedTaskInput};
use domain::{
    evidence_task::{self as model, EvidenceTaskRequest},
    CaseId,
};

pub fn execute(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    request: &model::CalculateEvidenceDigestRequest,
    input: &PreparedTaskInput,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<model::EvidenceDigest, EvidenceTaskError> {
    input.validate(
        connection,
        root,
        case,
        &EvidenceTaskRequest::Digest(request.clone()),
    )?;
    let source = request.target.source().expect("validated digest source");
    let file_id = match &request.target {
        model::DigestTarget::File(file) => Some(
            persistence_source::control::GlobalFileId::new(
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
        evidence_access::digest_service::DigestContext {
            connection,
            case_root: root,
            case_id: case,
        },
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
        input.scope(),
    )
    .map_err(EvidenceTaskError::from)
}

pub(super) fn persisted_result_matches(
    connection: &rusqlite::Connection,
    request: &model::CalculateEvidenceDigestRequest,
    input: &PreparedTaskInput,
    result: &model::EvidenceDigest,
) -> Result<bool, EvidenceTaskError> {
    let model::TaskInputIdentity::Source {
        input_fingerprint,
        binding,
    } = input.identity()
    else {
        return Err(EvidenceTaskError::InvalidState(
            "Digest input is not source bound",
        ));
    };
    let source = &binding.capture().source;
    if request.target.source() != Some(source)
        || result.scope != request.target.scope()
        || result.algorithm != request.algorithm
        || result.status != model::DigestStatus::Completed
    {
        return Ok(false);
    }
    let file = match &request.target {
        model::DigestTarget::File(reference) => Some(
            persistence_source::control::GlobalFileId::new(
                domain::DataSourceId(source.source_id.clone()),
                domain::FileEntryId(reference.local_id().expect("validated file").into()),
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
    let values =
        persistence_sqlite::repositories::evidence_digest_repo::EvidenceDigestRepo::new(connection)
            .list(
                &source.case_id,
                &source.source_id,
                file.as_deref(),
                partition,
            )?;
    Ok(values.into_iter().any(|record| {
        record.case_id == source.case_id
            && record.data_source_id.as_deref() == Some(source.source_id.as_str())
            && record.scope == format!("{:?}", result.scope)
            && record.algorithm == result.algorithm.label()
            && record.file_id == file
            && record.partition_index == partition
            && record.status == "completed"
            && record.source_revision == *input_fingerprint
            && record.value == result.value
            && record.byte_length == result.byte_length
    }))
}
