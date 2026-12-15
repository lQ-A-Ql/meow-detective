use prost::Message;

use crate::{proto::meow::digest::v1 as wire, CommandError};
use domain::{
    digest::{DigestResult, DigestResultsRequest},
    evidence_task::{DigestAlgorithm, DigestScope, DigestStatus, EvidenceDigest},
};

fn scope(value: DigestScope) -> wire::DigestScope {
    match value {
        DigestScope::ContainerFile => wire::DigestScope::ContainerFile,
        DigestScope::ContainerSet => wire::DigestScope::ContainerSet,
        DigestScope::LogicalDisk => wire::DigestScope::LogicalDisk,
        DigestScope::Partition => wire::DigestScope::Partition,
        DigestScope::File => wire::DigestScope::File,
        DigestScope::DerivedEvidence => wire::DigestScope::DerivedEvidence,
    }
}

fn algorithm(value: DigestAlgorithm) -> wire::DigestAlgorithm {
    match value {
        DigestAlgorithm::Md5 => wire::DigestAlgorithm::Md5,
        DigestAlgorithm::Sha1 => wire::DigestAlgorithm::Sha1,
        DigestAlgorithm::Sha256 => wire::DigestAlgorithm::Sha256,
        DigestAlgorithm::Sm3 => wire::DigestAlgorithm::Sm3,
    }
}

fn status(value: DigestStatus) -> wire::DigestStatus {
    match value {
        DigestStatus::Running => wire::DigestStatus::Running,
        DigestStatus::Completed => wire::DigestStatus::Completed,
        DigestStatus::Cancelled => wire::DigestStatus::Cancelled,
        DigestStatus::Failed => wire::DigestStatus::Failed,
    }
}

fn digest(value: EvidenceDigest) -> wire::EvidenceDigest {
    wire::EvidenceDigest {
        scope: scope(value.scope) as i32,
        algorithm: algorithm(value.algorithm) as i32,
        value: value.value,
        byte_length: value.byte_length,
        status: status(value.status) as i32,
    }
}

fn digest_result(value: DigestResult) -> wire::DigestResult {
    wire::DigestResult {
        digest: Some(digest(value.digest)),
        input_fingerprint: value.input_fingerprint,
        stale: value.stale,
    }
}

pub fn request(
    value: wire::ListDigestResultsRequest,
    active_case: &str,
) -> Result<DigestResultsRequest, CommandError> {
    if value.case_id != active_case || value.data_source_id.trim().is_empty() {
        return Err(CommandError::invalid_input(
            "digest results request is invalid",
        ));
    }
    let file_ref = value
        .file_ref
        .as_ref()
        .map(crate::evidence_reference::file_from_proto)
        .transpose()
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    if let Some(reference) = &file_ref {
        if reference.case_id() != active_case
            || reference.source().map(|source| source.source_id.as_str())
                != Some(value.data_source_id.as_str())
        {
            return Err(CommandError::invalid_input(
                "digest file reference does not match request scope",
            ));
        }
    }
    Ok(DigestResultsRequest {
        data_source_id: value.data_source_id,
        file_ref,
        partition_index: value.partition_index,
    })
}

pub fn response(result: Result<Vec<DigestResult>, CommandError>) -> Vec<u8> {
    use wire::list_digest_results_response::Result;
    let result = result.map(|values| wire::DigestResults {
        results: values.into_iter().map(digest_result).collect(),
    });
    wire::ListDigestResultsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
