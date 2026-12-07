use domain::capability::{
    CapabilityAttempt, CapabilityKind, CapabilityMatrix, CapabilityProgress, CapabilityState,
};
use prost::Message;

use crate::{proto::meow::capability::v1 as wire, CommandError};

pub fn matrix_request(value: wire::GetSourceCapabilitiesRequest) -> Result<String, CommandError> {
    if value.case_id.trim().is_empty() {
        return Err(CommandError::invalid_input("caseId is required"));
    }
    Ok(value.case_id)
}

pub fn request(
    value: wire::SourceCapabilityRequest,
) -> Result<(String, String, CapabilityKind), CommandError> {
    if value.case_id.trim().is_empty() {
        return Err(CommandError::invalid_input("caseId is required"));
    }
    if value.data_source_id.trim().is_empty() {
        return Err(CommandError::invalid_input("dataSourceId is required"));
    }
    let kind = match kind_from_proto(value.capability)? {
        CapabilityKind::Timeline => CapabilityKind::Timeline,
        CapabilityKind::Artifacts => CapabilityKind::Artifacts,
        CapabilityKind::Search => CapabilityKind::Search,
        _ => {
            return Err(CommandError::invalid_input(
                "capability has no executable task",
            ))
        }
    };
    Ok((value.case_id, value.data_source_id, kind))
}

pub fn kind_to_proto(value: CapabilityKind) -> wire::CapabilityKind {
    match value {
        CapabilityKind::Catalog => wire::CapabilityKind::Catalog,
        CapabilityKind::Search => wire::CapabilityKind::Search,
        CapabilityKind::Timeline => wire::CapabilityKind::Timeline,
        CapabilityKind::Graph => wire::CapabilityKind::Graph,
        CapabilityKind::PlatformFacts => wire::CapabilityKind::PlatformFacts,
        CapabilityKind::Artifacts => wire::CapabilityKind::Artifacts,
    }
}

pub fn kind_from_proto(value: i32) -> Result<CapabilityKind, CommandError> {
    match wire::CapabilityKind::try_from(value) {
        Ok(wire::CapabilityKind::Catalog) => Ok(CapabilityKind::Catalog),
        Ok(wire::CapabilityKind::Search) => Ok(CapabilityKind::Search),
        Ok(wire::CapabilityKind::Timeline) => Ok(CapabilityKind::Timeline),
        Ok(wire::CapabilityKind::Graph) => Ok(CapabilityKind::Graph),
        Ok(wire::CapabilityKind::PlatformFacts) => Ok(CapabilityKind::PlatformFacts),
        Ok(wire::CapabilityKind::Artifacts) => Ok(CapabilityKind::Artifacts),
        _ => Err(CommandError::invalid_input("capability kind is invalid")),
    }
}

pub fn state_to_proto(value: CapabilityState) -> wire::CapabilityState {
    match value {
        CapabilityState::Pending => wire::CapabilityState::Pending,
        CapabilityState::Queued => wire::CapabilityState::Queued,
        CapabilityState::Running => wire::CapabilityState::Running,
        CapabilityState::Ready => wire::CapabilityState::Ready,
        CapabilityState::Partial => wire::CapabilityState::Partial,
        CapabilityState::Deferred => wire::CapabilityState::Deferred,
        CapabilityState::Failed => wire::CapabilityState::Failed,
        CapabilityState::Stale => wire::CapabilityState::Stale,
        CapabilityState::Cancelled => wire::CapabilityState::Cancelled,
        CapabilityState::NotApplicable => wire::CapabilityState::NotApplicable,
    }
}

pub fn state_from_proto(value: i32) -> Result<CapabilityState, CommandError> {
    match wire::CapabilityState::try_from(value) {
        Ok(wire::CapabilityState::Pending) => Ok(CapabilityState::Pending),
        Ok(wire::CapabilityState::Queued) => Ok(CapabilityState::Queued),
        Ok(wire::CapabilityState::Running) => Ok(CapabilityState::Running),
        Ok(wire::CapabilityState::Ready) => Ok(CapabilityState::Ready),
        Ok(wire::CapabilityState::Partial) => Ok(CapabilityState::Partial),
        Ok(wire::CapabilityState::Deferred) => Ok(CapabilityState::Deferred),
        Ok(wire::CapabilityState::Failed) => Ok(CapabilityState::Failed),
        Ok(wire::CapabilityState::Stale) => Ok(CapabilityState::Stale),
        Ok(wire::CapabilityState::Cancelled) => Ok(CapabilityState::Cancelled),
        Ok(wire::CapabilityState::NotApplicable) => Ok(CapabilityState::NotApplicable),
        _ => Err(CommandError::invalid_input("capability state is invalid")),
    }
}
fn progress(value: CapabilityProgress) -> wire::CapabilityProgress {
    wire::CapabilityProgress {
        done: value.done,
        total: value.total,
        phase: value.phase,
    }
}

fn attempt(value: CapabilityAttempt) -> wire::CapabilityAttempt {
    wire::CapabilityAttempt {
        run_id: value.run_id,
        attempt_id: value.attempt_id,
        state: state_to_proto(value.state) as i32,
        progress: value.progress.map(progress),
        detail: value.detail,
    }
}

pub fn matrix_response(result: Result<CapabilityMatrix, CommandError>) -> Vec<u8> {
    use wire::capability_matrix_response::Result;
    wire::CapabilityMatrixResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::CapabilityMatrix {
                sources: value
                    .sources
                    .into_iter()
                    .map(|source| wire::SourceCapability {
                        data_source_id: source.data_source_id,
                        capability: kind_to_proto(source.capability) as i32,
                        state: state_to_proto(source.state) as i32,
                        revision: source.revision,
                        progress: source.progress.map(progress),
                        detail: source.detail,
                        error_code: source.error_code,
                        derived: source.derived,
                        updated_at: source.updated_at,
                        active_attempt: source.active_attempt.map(attempt),
                        result_receipt: source
                            .result_receipt
                            .as_ref()
                            .map(crate::receipt_reference::to_proto),
                        result_sha256: source.result_sha256,
                    })
                    .collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn cancel_response(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::cancel_source_capability_response::Result;
    wire::CancelSourceCapabilityResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::CancelSourceCapabilityResult {}),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
