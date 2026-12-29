use domain::evidence_task as model;

#[cfg(feature = "test-fixtures")]
use crate::proto::meow::{
    common::v1 as common, content::index::v1 as index, nested::v1 as nested,
    registry::search::v1 as registry,
};
use crate::{
    proto::meow::{
        carving::tasks::v1 as carving, digest::v1 as digest, tasks::request::v1 as wire,
    },
    CommandError,
};

use super::{file_reference, invalid, require_case, source_revision};

pub fn start_request(
    value: wire::StartEvidenceTaskRequest,
) -> Result<(String, model::EvidenceTaskRequest), CommandError> {
    let request = request_from_proto(
        value
            .request
            .ok_or_else(|| invalid("task request is required"))?,
    )?;
    let source = request
        .source()
        .ok_or_else(|| invalid("task source is required"))?;
    require_case(&value.case_id, &source.case_id)?;
    request
        .validate(&value.case_id)
        .map_err(|error| invalid(error.to_string()))?;
    Ok((value.case_id, request))
}

pub fn task_request(
    value: wire::EvidenceTaskRequestById,
) -> Result<(String, String), CommandError> {
    require_case(&value.case_id, &value.case_id)?;
    if value.task_id.trim().is_empty() || value.task_id.len() > 128 {
        return Err(invalid("taskId is required"));
    }
    Ok((value.case_id, value.task_id))
}

pub fn request_from_proto(
    value: wire::EvidenceTaskRequest,
) -> Result<model::EvidenceTaskRequest, CommandError> {
    use wire::evidence_task_request::Task;
    Ok(
        match value.task.ok_or_else(|| invalid("task kind is required"))? {
            Task::CarvePng(value) => model::EvidenceTaskRequest::CarvePng(carving_request(value)?),
            Task::CarveZip(value) => model::EvidenceTaskRequest::CarveZip(carving_request(value)?),
            Task::Digest(value) => model::EvidenceTaskRequest::Digest(digest_request(value)?),
            Task::NestedImport(value) => {
                model::EvidenceTaskRequest::NestedImport(model::NestedImportRequest {
                    file_ref: file_reference(value.file_ref)?,
                })
            }
            Task::ContentIndex(value) => {
                model::EvidenceTaskRequest::ContentIndex(model::ContentIndexRequest {
                    source_revision: source_revision(value.source_revision)?,
                })
            }
            Task::RegistrySearch(value) => {
                if value.session_id.trim().is_empty()
                    || value.session_id.len() > 128
                    || value.query.trim().is_empty()
                    || value.query.len() > 256
                {
                    return Err(invalid("registry search input is invalid"));
                }
                model::EvidenceTaskRequest::RegistrySearch(model::RegistrySearchRequest {
                    file_ref: file_reference(value.file_ref)?,
                    session_id: value.session_id,
                    query: value.query,
                })
            }
        },
    )
}

fn carving_request(value: carving::CarvingRequest) -> Result<model::CarvingRequest, CommandError> {
    if value
        .length
        .is_some_and(|length| !(1..=1024 * 1024 * 1024).contains(&length))
    {
        return Err(invalid("carving range exceeds its task budget"));
    }
    if let (Some(offset), Some(length)) = (value.offset, value.length) {
        offset
            .checked_add(length)
            .ok_or_else(|| invalid("carving range overflows"))?;
    }
    Ok(model::CarvingRequest {
        source_revision: source_revision(value.source_revision)?,
        offset: value.offset,
        length: value.length,
    })
}

fn digest_request(
    value: digest::DigestRequest,
) -> Result<model::CalculateEvidenceDigestRequest, CommandError> {
    use digest::digest_request::Target;
    let target = match value
        .target
        .ok_or_else(|| invalid("digest target is required"))?
    {
        Target::ContainerFile(value) => {
            model::DigestTarget::ContainerFile(source_revision(Some(value))?)
        }
        Target::ContainerSet(value) => {
            model::DigestTarget::ContainerSet(source_revision(Some(value))?)
        }
        Target::LogicalDisk(value) => {
            model::DigestTarget::LogicalDisk(source_revision(Some(value))?)
        }
        Target::Partition(value) => model::DigestTarget::Partition {
            source_revision: source_revision(value.source_revision)?,
            partition_index: value.partition_index,
        },
        Target::File(value) => model::DigestTarget::File(file_reference(Some(value))?),
        Target::DerivedEvidence(value) => {
            model::DigestTarget::DerivedEvidence(source_revision(Some(value))?)
        }
    };
    let algorithm = match digest::DigestAlgorithm::try_from(value.algorithm) {
        Ok(digest::DigestAlgorithm::Md5) => model::DigestAlgorithm::Md5,
        Ok(digest::DigestAlgorithm::Sha1) => model::DigestAlgorithm::Sha1,
        Ok(digest::DigestAlgorithm::Sha256) => model::DigestAlgorithm::Sha256,
        Ok(digest::DigestAlgorithm::Sm3) => model::DigestAlgorithm::Sm3,
        _ => return Err(invalid("digest algorithm is required")),
    };
    Ok(model::CalculateEvidenceDigestRequest {
        target,
        algorithm,
        force_recompute: value.force_recompute,
    })
}

#[cfg(feature = "test-fixtures")]
pub fn request_to_proto(
    value: &model::EvidenceTaskRequest,
) -> Result<wire::EvidenceTaskRequest, CommandError> {
    use wire::evidence_task_request::Task;
    let task = match value {
        model::EvidenceTaskRequest::CarvePng(value) => Task::CarvePng(carving_proto(value)),
        model::EvidenceTaskRequest::CarveZip(value) => Task::CarveZip(carving_proto(value)),
        model::EvidenceTaskRequest::Digest(value) => Task::Digest(digest_proto(value)?),
        model::EvidenceTaskRequest::NestedImport(value) => {
            Task::NestedImport(nested::NestedImportRequest {
                file_ref: Some(
                    crate::evidence_reference::to_proto(&value.file_ref)
                        .map_err(|error| CommandError::internal(error.to_string()))?,
                ),
            })
        }
        model::EvidenceTaskRequest::ContentIndex(value) => {
            Task::ContentIndex(index::ContentIndexRequest {
                source_revision: Some(crate::binding::revision_to_proto(&value.source_revision)),
            })
        }
        model::EvidenceTaskRequest::RegistrySearch(value) => {
            Task::RegistrySearch(registry::RegistrySearchRequest {
                file_ref: Some(
                    crate::evidence_reference::to_proto(&value.file_ref)
                        .map_err(|error| CommandError::internal(error.to_string()))?,
                ),
                session_id: value.session_id.clone(),
                query: value.query.clone(),
            })
        }
    };
    Ok(wire::EvidenceTaskRequest { task: Some(task) })
}

#[cfg(feature = "test-fixtures")]
fn carving_proto(value: &model::CarvingRequest) -> carving::CarvingRequest {
    carving::CarvingRequest {
        source_revision: Some(crate::binding::revision_to_proto(&value.source_revision)),
        offset: value.offset,
        length: value.length,
    }
}

#[cfg(feature = "test-fixtures")]
fn digest_proto(
    value: &model::CalculateEvidenceDigestRequest,
) -> Result<digest::DigestRequest, CommandError> {
    use digest::digest_request::Target;
    let source = |value: &domain::structure::SourceRevisionRef| -> common::SourceRevisionRef {
        crate::binding::revision_to_proto(value)
    };
    let target = match &value.target {
        model::DigestTarget::ContainerFile(value) => Target::ContainerFile(source(value)),
        model::DigestTarget::ContainerSet(value) => Target::ContainerSet(source(value)),
        model::DigestTarget::LogicalDisk(value) => Target::LogicalDisk(source(value)),
        model::DigestTarget::Partition {
            source_revision,
            partition_index,
        } => Target::Partition(digest::PartitionDigestTarget {
            source_revision: Some(source(source_revision)),
            partition_index: *partition_index,
        }),
        model::DigestTarget::File(value) => Target::File(
            crate::evidence_reference::to_proto(value)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        model::DigestTarget::DerivedEvidence(value) => Target::DerivedEvidence(source(value)),
    };
    Ok(digest::DigestRequest {
        algorithm: super::result::digest_algorithm(value.algorithm) as i32,
        force_recompute: value.force_recompute,
        target: Some(target),
    })
}
