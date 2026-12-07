use serde::{Deserialize, Serialize};

use super::{
    CalculateEvidenceDigestRequest, CarvingRequest, ContentIndexRequest, EvidenceTaskKind,
    NestedImportRequest, RegistrySearchRequest, TaskInputError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "request",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum EvidenceTaskRequest {
    CarvePng(CarvingRequest),
    CarveZip(CarvingRequest),
    Digest(CalculateEvidenceDigestRequest),
    NestedImport(NestedImportRequest),
    ContentIndex(ContentIndexRequest),
    RegistrySearch(RegistrySearchRequest),
}

impl EvidenceTaskRequest {
    pub fn validate(&self, case_id: &str) -> Result<(), TaskInputError> {
        let source = self.source().ok_or(TaskInputError::InvalidSourceRevision)?;
        if source.case_id.trim().is_empty()
            || source.source_id.trim().is_empty()
            || source.revision == 0
        {
            return Err(TaskInputError::InvalidSourceRevision);
        }
        if source.case_id != case_id {
            return Err(TaskInputError::WrongCase);
        }
        match self {
            Self::CarvePng(request) | Self::CarveZip(request) => {
                if request
                    .length
                    .is_some_and(|length| !(1..=1024 * 1024 * 1024).contains(&length))
                {
                    return Err(TaskInputError::InvalidCarvingRange);
                }
                if let (Some(offset), Some(length)) = (request.offset, request.length) {
                    offset
                        .checked_add(length)
                        .ok_or(TaskInputError::InvalidCarvingRange)?;
                }
            }
            Self::Digest(request) => {
                if let super::DigestTarget::File(reference) = &request.target {
                    validate_file(reference)?;
                }
            }
            Self::NestedImport(request) => validate_file(&request.file_ref)?,
            Self::RegistrySearch(request) => {
                validate_file(&request.file_ref)?;
                if request.session_id.trim().is_empty()
                    || request.session_id.len() > 128
                    || request.query.trim().is_empty()
                    || request.query.len() > 256
                {
                    return Err(TaskInputError::InvalidRegistrySearch);
                }
            }
            Self::ContentIndex(_) => {}
        }
        Ok(())
    }

    pub fn kind(&self) -> EvidenceTaskKind {
        match self {
            Self::CarvePng(_) => EvidenceTaskKind::CarvePng,
            Self::CarveZip(_) => EvidenceTaskKind::CarveZip,
            Self::Digest(_) => EvidenceTaskKind::Digest,
            Self::NestedImport(_) => EvidenceTaskKind::NestedImport,
            Self::ContentIndex(_) => EvidenceTaskKind::ContentIndex,
            Self::RegistrySearch(_) => EvidenceTaskKind::RegistrySearch,
        }
    }

    pub fn source(&self) -> Option<&crate::structure::SourceRevisionRef> {
        match self {
            Self::CarvePng(request) | Self::CarveZip(request) => Some(&request.source_revision),
            Self::Digest(request) => request.target.source(),
            Self::NestedImport(request) => request.file_ref.source(),
            Self::ContentIndex(request) => Some(&request.source_revision),
            Self::RegistrySearch(request) => request.file_ref.source(),
        }
    }
}

fn validate_file(reference: &crate::evidence_lineage::EvidenceRef) -> Result<(), TaskInputError> {
    reference.validate()?;
    if reference.kind() != crate::evidence_lineage::EvidenceKind::File {
        return Err(TaskInputError::NotFile);
    }
    Ok(())
}
