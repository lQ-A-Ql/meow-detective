use domain::hex_search::{HexSearchMode, HexSearchPhase, HexSearchRequest, HexSearchStatus};
use prost::Message;

use crate::{proto::meow::preview::hex::v1 as wire, CommandError};

fn reference(
    value: Option<crate::proto::meow::evidence::v1::EvidenceRef>,
) -> Result<domain::evidence_lineage::EvidenceRef, CommandError> {
    let value = value.ok_or_else(|| CommandError::invalid_input("fileRef is required"))?;
    crate::evidence_reference::file_from_proto(&value)
        .map_err(|error| CommandError::invalid_input(error.to_string()))
}

pub fn start_request(value: wire::StartSearchRequest) -> Result<HexSearchRequest, CommandError> {
    let file_ref = reference(value.file_ref)?;
    let mode = match wire::SearchMode::try_from(value.mode) {
        Ok(wire::SearchMode::Hex) => HexSearchMode::Hex,
        Ok(wire::SearchMode::Ascii) => HexSearchMode::Ascii,
        _ => return Err(CommandError::invalid_input("search mode is invalid")),
    };
    Ok(HexSearchRequest {
        file_ref,
        mode,
        pattern: value.pattern,
        max_matches: value.max_matches,
    })
}

pub fn file_request(
    value: wire::SearchFileRequest,
) -> Result<domain::evidence_lineage::EvidenceRef, CommandError> {
    reference(value.file_ref)
}

pub fn status(value: HexSearchStatus) -> Result<wire::SearchStatus, CommandError> {
    Ok(wire::SearchStatus {
        task_id: value.task_id,
        file_id: value.file_id,
        phase: match value.phase {
            HexSearchPhase::Queued => wire::SearchPhase::Queued,
            HexSearchPhase::Running => wire::SearchPhase::Running,
            HexSearchPhase::Cancelling => wire::SearchPhase::Cancelling,
            HexSearchPhase::Completed => wire::SearchPhase::Completed,
            HexSearchPhase::Cancelled => wire::SearchPhase::Cancelled,
            HexSearchPhase::Failed => wire::SearchPhase::Failed,
        } as i32,
        scanned_bytes: value.scanned_bytes,
        total_bytes: value.total_bytes,
        matches: value.matches,
        truncated: value.truncated,
        error: value.error,
        file_ref: Some(
            crate::evidence_reference::to_proto(&value.file_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
    })
}

pub fn start_response(result: Result<HexSearchStatus, CommandError>) -> Vec<u8> {
    use wire::start_search_response::Result;
    wire::StartSearchResponse {
        result: Some(match result.and_then(status) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn status_response(result: Result<Option<HexSearchStatus>, CommandError>) -> Vec<u8> {
    use wire::search_status_response::Result;
    wire::SearchStatusResponse {
        result: Some(
            match result.and_then(|value| value.map(status).transpose()) {
                Ok(status) => Result::Value(wire::SearchStatusResult { status }),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}

pub fn cancel_response(result: Result<bool, CommandError>) -> Vec<u8> {
    use wire::cancel_search_response::Result;
    wire::CancelSearchResponse {
        result: Some(match result {
            Ok(cancelled) => Result::Value(wire::CancelSearchResult { cancelled }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
