use prost::Message;

use crate::{
    proto::meow::carving::{actions::v1 as wire, tasks::v1 as task_wire},
    CommandError,
};
use domain::carving::{
    CarvedArtifactPage, CarvedExport, CarvedExportRequest,
    CarvedRange, CarvedRangeRequest, CarvedSearchRequest,
};

pub fn range_request(
    value: wire::ReadCarvedArtifactRangeRequest,
    active_case: &str,
) -> Result<CarvedRangeRequest, CommandError> {
    if value.case_id != active_case || value.artifact_id.trim().is_empty() || value.length == 0 {
        return Err(CommandError::invalid_input(
            "carved range request is invalid",
        ));
    }
    Ok(CarvedRangeRequest {
        artifact_id: value.artifact_id,
        offset: value.offset,
        length: value.length,
    })
}

pub fn export_request(
    value: wire::ExportCarvedArtifactRequest,
    active_case: &str,
) -> Result<CarvedExportRequest, CommandError> {
    if value.case_id != active_case
        || value.artifact_id.trim().is_empty()
        || value.destination_path.trim().is_empty()
    {
        return Err(CommandError::invalid_input(
            "carved export request is invalid",
        ));
    }
    Ok(CarvedExportRequest {
        artifact_id: value.artifact_id,
        destination_path: value.destination_path,
    })
}

pub fn search_request(
    value: wire::SearchCarvedArtifactsRequest,
    active_case: &str,
) -> Result<CarvedSearchRequest, CommandError> {
    if value.case_id != active_case || value.data_source_id.trim().is_empty() {
        return Err(CommandError::invalid_input(
            "carved search request is invalid",
        ));
    }
    Ok(CarvedSearchRequest {
        data_source_id: value.data_source_id,
        query: value.query,
        cursor: value.cursor,
    })
}

pub(crate) fn artifact(
    value: domain::evidence_task::CarvedArtifact,
) -> Result<task_wire::CarvedArtifact, CommandError> {
    let sha256 = hex::decode(&value.sha256)
        .map_err(|_| CommandError::internal("Carved artifact digest is invalid"))?;
    if sha256.len() != 32 {
        return Err(CommandError::internal("Carved artifact digest is incomplete"));
    }
    Ok(task_wire::CarvedArtifact {
        artifact_id: value.artifact_id,
        source_revision: Some(crate::binding::revision_to_proto(&value.source_revision)),
        input_fingerprint: value.input_fingerprint,
        view: value.view,
        offset: value.offset,
        length: value.length,
        sha256,
        validator_version: value.validator_version,
    })
}

fn page(value: CarvedArtifactPage) -> Result<wire::CarvedArtifactPage, CommandError> {
    Ok(wire::CarvedArtifactPage {
        items: value
            .items
            .into_iter()
            .map(artifact)
            .collect::<Result<_, _>>()?,
        next_cursor: value.next_cursor,
    })
}

pub fn range_response(result: Result<CarvedRange, CommandError>) -> Vec<u8> {
    use wire::read_carved_artifact_range_response::Result;
    let result = result.map(|value| wire::CarvedRange {
            artifact_id: value.artifact_id,
            offset: value.offset,
            bytes: value.bytes,
            eof: value.eof,
    });
    wire::ReadCarvedArtifactRangeResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn export_response(result: Result<CarvedExport, CommandError>) -> Vec<u8> {
    use wire::export_carved_artifact_response::Result;
    let result = result.map(|value| wire::CarvedExport {
            artifact_id: value.artifact_id,
            bytes_written: value.bytes_written,
            sha256: value.sha256,
    });
    wire::ExportCarvedArtifactResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn search_response(result: Result<CarvedArtifactPage, CommandError>) -> Vec<u8> {
    use wire::search_carved_artifacts_response::Result;
    let result = result.and_then(page);
    wire::SearchCarvedArtifactsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
