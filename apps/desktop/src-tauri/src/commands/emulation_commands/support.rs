use crate::{
    commands::command_support::{require_active_case, ActiveCaseSnapshot},
    state::AppState,
};
use tauri::ipc::Response;
use transport::{proto::meow::emulation::v1 as wire, CommandError};

pub(super) fn case(state: &AppState, id: &str) -> Result<ActiveCaseSnapshot, CommandError> {
    let active = require_active_case(state)?;
    if id.trim().is_empty() || active.case_id != id {
        return Err(CommandError::conflict("案件已经切换"));
    }
    Ok(active)
}

pub(super) fn session(
    state: &AppState,
    case_id: &str,
    id: &str,
) -> Result<ActiveCaseSnapshot, CommandError> {
    if id.trim().is_empty() {
        return Err(CommandError::invalid_input("session id is required"));
    }
    let active = case(state, case_id)?;
    state
        .emulation_registry
        .require_case(case_id, id)
        .map_err(CommandError::from_typed_service_error)?;
    Ok(active)
}

pub(super) async fn run<T: Send + 'static>(
    name: &'static str,
    operation: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
    encode: fn(Result<T, CommandError>) -> Vec<u8>,
) -> Response {
    Response::new(encode(
        super::worker::run_emulation_blocking(name, operation).await,
    ))
}

pub(super) fn status(
    value: crate::emulation_registry::EmulationSessionStatus,
) -> wire::SessionStatus {
    use crate::emulation_registry::{EmulationGuestPhase, EmulationState};
    wire::SessionStatus {
        session_id: value.session_id,
        data_source_id: value.data_source_id,
        state: match value.state {
            EmulationState::DescriptorReady => wire::SessionState::DescriptorReady,
            EmulationState::Running => wire::SessionState::Running,
            EmulationState::Quiescing => wire::SessionState::Quiescing,
            EmulationState::Released => wire::SessionState::Released,
            EmulationState::FailedCleanupPending => wire::SessionState::FailedCleanupPending,
        } as i32,
        guest_phase: match value.guest_phase {
            EmulationGuestPhase::Unknown => wire::GuestPhase::Unknown,
            EmulationGuestPhase::Booting => wire::GuestPhase::Booting,
            EmulationGuestPhase::FilesystemMounted => wire::GuestPhase::FilesystemMounted,
        } as i32,
        logical_length: value.logical_length,
        maintenance_media: value.maintenance_media,
        error: value.error,
    }
}

pub(super) fn options(
    input: &wire::PrepareRequest,
) -> Result<evidence_emulation::VmOptions, CommandError> {
    if input.data_source_id.trim().is_empty()
        || input
            .recovery_iso_path
            .as_ref()
            .is_some_and(|path| path.trim().is_empty())
        || input.recovery_iso_path.is_some() == input.allow_direct_boot
    {
        return Err(CommandError::invalid_input(
            "emulation boot selection is invalid",
        ));
    }
    let value = input
        .options
        .as_ref()
        .ok_or_else(|| CommandError::invalid_input("emulation options are required"))?;
    if !(1..=64).contains(&value.processor_count) || !(512..=262_144).contains(&value.memory_mib) {
        return Err(CommandError::invalid_input(
            "emulation resources are invalid",
        ));
    }
    let network_mode = match wire::NetworkMode::try_from(value.network_mode) {
        Ok(wire::NetworkMode::Off) => evidence_emulation::VmNetworkMode::Off,
        Ok(wire::NetworkMode::HostOnly) => evidence_emulation::VmNetworkMode::HostOnly,
        Ok(wire::NetworkMode::Nat) => evidence_emulation::VmNetworkMode::Nat,
        Ok(wire::NetworkMode::Bridged) => evidence_emulation::VmNetworkMode::Bridged,
        _ => {
            return Err(CommandError::invalid_input(
                "emulation network mode is invalid",
            ))
        }
    };
    Ok(evidence_emulation::VmOptions {
        network_mode,
        clipboard: value.clipboard,
        time_sync: value.time_sync,
        processor_count: value.processor_count as u8,
        memory_mib: value.memory_mib,
    })
}
