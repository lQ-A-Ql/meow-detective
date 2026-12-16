use domain::evidence_task::{EvidenceTaskRequest, EvidenceTaskResult, TaskInputIdentity};

use super::{EvidenceTaskError, PreparedTaskInput};

pub(super) fn require_result(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    input: &PreparedTaskInput,
    result: &EvidenceTaskResult,
) -> Result<(), EvidenceTaskError> {
    let matches = match (input.request(), result) {
        (EvidenceTaskRequest::Digest(request), EvidenceTaskResult::Digest(result)) => {
            super::digest::persisted_result_matches(connection, request, input, result)?
        }
        (EvidenceTaskRequest::CarvePng(_), EvidenceTaskResult::CarvePng(summary))
        | (EvidenceTaskRequest::CarveZip(_), EvidenceTaskResult::CarveZip(summary)) => {
            let TaskInputIdentity::Source {
                binding,
                input_fingerprint,
            } = input.identity()
            else {
                return Err(EvidenceTaskError::InvalidState(
                    "carving output has no source input",
                ));
            };
            summary.artifacts.iter().all(|artifact| {
                artifact.source_revision == binding.capture().source
                    && artifact.input_fingerprint == *input_fingerprint
            })
        }
        (EvidenceTaskRequest::NestedImport(request), EvidenceTaskResult::NestedImport(result)) => {
            result.lineage.parent_file_ref == request.file_ref
        }
        (EvidenceTaskRequest::ContentIndex(_), EvidenceTaskResult::ContentIndex(_))
        | (EvidenceTaskRequest::RegistrySearch(_), EvidenceTaskResult::RegistrySearch(_)) => true,
        _ => false,
    };
    if !matches {
        return Err(EvidenceTaskError::InvalidState(
            "evidence task output differs from its prepared request",
        ));
    }
    Ok(())
}
