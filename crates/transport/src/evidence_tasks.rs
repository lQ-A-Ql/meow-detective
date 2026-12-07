mod coverage;
mod identity;
mod request;
mod result;
mod state;

pub use coverage::{
    coverage_request, coverage_response, coverage_to_proto, lineage_response, lineage_source,
    materialize_request,
};
pub use request::{request_from_proto, request_to_proto, start_request, task_request};
pub use state::{response, task_to_proto};

pub(super) fn invalid(message: impl Into<String>) -> crate::CommandError {
    crate::CommandError::invalid_input(message)
}

pub(super) fn source_revision(
    value: Option<crate::proto::meow::common::v1::SourceRevisionRef>,
) -> Result<domain::structure::SourceRevisionRef, crate::CommandError> {
    let value = value.ok_or_else(|| invalid("sourceRevision is required"))?;
    if value.case_id.trim().is_empty()
        || value.case_id.len() > 256
        || value.source_id.trim().is_empty()
        || value.source_id.len() > 256
        || value.revision == 0
    {
        return Err(invalid("sourceRevision is incomplete"));
    }
    Ok(domain::structure::SourceRevisionRef {
        case_id: value.case_id,
        source_id: value.source_id,
        revision: value.revision,
    })
}

pub(super) fn file_reference(
    value: Option<crate::proto::meow::evidence::v1::EvidenceRef>,
) -> Result<domain::evidence_lineage::EvidenceRef, crate::CommandError> {
    let value = value.ok_or_else(|| invalid("fileRef is required"))?;
    let reference = crate::evidence_reference::from_proto(&value)
        .map_err(|error| invalid(error.to_string()))?;
    if reference.kind() != domain::evidence_lineage::EvidenceKind::File {
        return Err(invalid("fileRef must identify a catalog file"));
    }
    Ok(reference)
}

pub(super) fn require_case(case_id: &str, source_case: &str) -> Result<(), crate::CommandError> {
    if case_id.trim().is_empty() || case_id.len() > 256 {
        return Err(invalid("caseId is required"));
    }
    if case_id != source_case {
        return Err(invalid("task input belongs to a different case"));
    }
    Ok(())
}
