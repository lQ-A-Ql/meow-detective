use domain::evidence_task as model;

use crate::{
    proto::meow::{
        carving::tasks::v1 as carving, content::index::v1 as index, digest::v1 as digest,
        nested::v1 as nested, registry::search::v1 as registry, tasks::result::v1 as wire,
    },
    CommandError,
};

pub(super) fn to_proto(
    value: model::EvidenceTaskResult,
) -> Result<wire::EvidenceTaskResult, CommandError> {
    use wire::evidence_task_result::Result;
    let result = match value {
        model::EvidenceTaskResult::CarvePng(value) => Result::CarvePng(carving(value)?),
        model::EvidenceTaskResult::CarveZip(value) => Result::CarveZip(carving(value)?),
        model::EvidenceTaskResult::Digest(value) => Result::Digest(digest::EvidenceDigest {
            scope: digest_scope(value.scope) as i32,
            algorithm: digest_algorithm(value.algorithm) as i32,
            value: value.value,
            byte_length: value.byte_length,
            status: match value.status {
                model::DigestStatus::Running => digest::DigestStatus::Running,
                model::DigestStatus::Completed => digest::DigestStatus::Completed,
                model::DigestStatus::Cancelled => digest::DigestStatus::Cancelled,
                model::DigestStatus::Failed => digest::DigestStatus::Failed,
            } as i32,
        }),
        model::EvidenceTaskResult::NestedImport(value) => {
            Result::NestedImport(nested::NestedMaterialized {
                lineage: Some(lineage(value.lineage)?),
                derived_data_source_id: value.derived_data_source_id,
                import_state: value.import_state,
                import_job_id: value.import_job_id,
            })
        }
        model::EvidenceTaskResult::ContentIndex(value) => {
            Result::ContentIndex(index_summary(value))
        }
        model::EvidenceTaskResult::RegistrySearch(value) => {
            Result::RegistrySearch(registry::RegistrySearchPage {
                hits: value
                    .hits
                    .into_iter()
                    .map(|hit| registry::RegistrySearchHit {
                        kind: hit.kind,
                        path: hit.path,
                        name: hit.name,
                        cell_offset: hit.cell_offset,
                        matched_field: hit.matched_field,
                        preview: hit.preview,
                        key_cell_offset: hit.key_cell_offset,
                        value_index: hit.value_index,
                        data_offset: hit.data_offset,
                        overlay_source: overlay(hit.overlay_source) as i32,
                        data_overlay_source: overlay(hit.data_overlay_source) as i32,
                    })
                    .collect(),
                scanned_keys: value.scanned_keys,
                scanned_values: value.scanned_values,
                skipped_count: value.skipped_count,
                truncated: value.truncated,
                total_matches: value.total_matches,
                complete: value.complete,
            })
        }
    };
    Ok(wire::EvidenceTaskResult {
        result: Some(result),
    })
}

pub(super) fn lineage(value: model::NestedLineage) -> Result<nested::NestedLineage, CommandError> {
    Ok(nested::NestedLineage {
        parent_file_ref: Some(
            crate::evidence_reference::to_proto(&value.parent_file_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        nested_file_path: value.nested_file_path,
        derived_data_source_id: value.derived_data_source_id,
        offset: value.offset,
        length: value.length,
        probe_kind: value.probe_kind,
    })
}

pub(super) fn index_summary(value: model::ContentIndexSummary) -> index::ContentIndexSummary {
    index::ContentIndexSummary {
        indexed: value.indexed,
        binary: value.binary,
        oversized: value.oversized,
        unreadable: value.unreadable,
        unsupported_encoding: value.unsupported_encoding,
        not_applicable: value.not_applicable,
        expected: value.expected,
        complete: value.complete,
    }
}

fn carving(value: model::CarvingSummary) -> Result<carving::CarvingSummary, CommandError> {
    let artifacts = value
        .artifacts
        .into_iter()
        .map(|value| {
            let sha256 = hex::decode(&value.sha256)
                .map_err(|error| CommandError::internal(error.to_string()))?;
            if sha256.len() != 32 {
                return Err(CommandError::internal(
                    "carved artifact digest is incomplete",
                ));
            }
            Ok(carving::CarvedArtifact {
                artifact_id: value.artifact_id,
                source_revision: Some(crate::binding::revision_to_proto(&value.source_revision)),
                input_fingerprint: value.input_fingerprint,
                view: value.view,
                offset: value.offset,
                length: value.length,
                sha256,
                validator_version: value.validator_version,
            })
        })
        .collect::<Result<Vec<_>, CommandError>>()?;
    Ok(carving::CarvingSummary {
        scanned_bytes: value.scanned_bytes,
        range_offset: value.range_offset,
        range_length: value.range_length,
        candidates: value.candidates,
        complete: value.complete,
        partial: value.partial,
        rejected: value.rejected,
        artifacts,
        artifacts_truncated: value.artifacts_truncated,
        rejections: value
            .rejections
            .into_iter()
            .map(|value| carving::CarvingRejection {
                offset: value.offset,
                status: value.status,
                reason: value.reason,
            })
            .collect(),
    })
}

pub(super) fn digest_algorithm(value: model::DigestAlgorithm) -> digest::DigestAlgorithm {
    match value {
        model::DigestAlgorithm::Md5 => digest::DigestAlgorithm::Md5,
        model::DigestAlgorithm::Sha1 => digest::DigestAlgorithm::Sha1,
        model::DigestAlgorithm::Sha256 => digest::DigestAlgorithm::Sha256,
        model::DigestAlgorithm::Sm3 => digest::DigestAlgorithm::Sm3,
    }
}

fn digest_scope(value: model::DigestScope) -> digest::DigestScope {
    match value {
        model::DigestScope::ContainerFile => digest::DigestScope::ContainerFile,
        model::DigestScope::ContainerSet => digest::DigestScope::ContainerSet,
        model::DigestScope::LogicalDisk => digest::DigestScope::LogicalDisk,
        model::DigestScope::Partition => digest::DigestScope::Partition,
        model::DigestScope::File => digest::DigestScope::File,
        model::DigestScope::DerivedEvidence => digest::DigestScope::DerivedEvidence,
    }
}

fn overlay(value: model::RegistryOverlaySource) -> registry::RegistryOverlaySource {
    match value {
        model::RegistryOverlaySource::Base => registry::RegistryOverlaySource::Base,
        model::RegistryOverlaySource::Recovered => registry::RegistryOverlaySource::Recovered,
        model::RegistryOverlaySource::Merged => registry::RegistryOverlaySource::Merged,
    }
}
