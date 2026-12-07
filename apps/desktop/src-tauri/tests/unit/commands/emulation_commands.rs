use super::support;
use crate::emulation_registry::{EmulationGuestPhase, EmulationSessionStatus, EmulationState};
use tauri::ipc::InvokeBody;
use transport::proto::meow::emulation::v1 as wire;

fn prepare() -> wire::PrepareRequest {
    wire::PrepareRequest {
        case_id: "case".into(),
        data_source_id: "source".into(),
        recovery_iso_path: None,
        allow_direct_boot: true,
        options: Some(wire::Options {
            network_mode: wire::NetworkMode::Off as i32,
            clipboard: false,
            time_sync: false,
            processor_count: 2,
            memory_mib: 4096,
        }),
    }
}

#[test]
fn emulation_binary_boundary_rejects_json_and_ambiguous_boot_requests() {
    assert!(
        crate::commands::protobuf::decode_body::<wire::PrepareRequest>(&InvokeBody::Json(
            serde_json::json!({"caseId":"case"})
        ),)
        .is_err()
    );
    assert!(support::options(&prepare()).is_ok());
    let mut input = prepare();
    input.allow_direct_boot = false;
    assert!(support::options(&input).is_err());
    input.recovery_iso_path = Some("recovery.iso".into());
    assert!(support::options(&input).is_ok());
    input.allow_direct_boot = true;
    assert!(support::options(&input).is_err());
}

#[test]
fn emulation_request_requires_explicit_valid_resources_and_network_mode() {
    let mut input = prepare();
    input.options = None;
    assert!(support::options(&input).is_err());
    for (cores, memory, mode) in [
        (0, 4096, 1),
        (65, 4096, 1),
        (2, 128, 1),
        (2, 4096, 0),
        (2, 4096, i32::MAX),
    ] {
        input.options = Some(wire::Options {
            processor_count: cores,
            memory_mib: memory,
            network_mode: mode,
            ..Default::default()
        });
        assert!(support::options(&input).is_err());
    }
}

#[test]
fn session_status_mapping_preserves_terminal_state_guest_phase_and_length() {
    for (state, expected) in [
        (EmulationState::Released, wire::SessionState::Released),
        (
            EmulationState::FailedCleanupPending,
            wire::SessionState::FailedCleanupPending,
        ),
    ] {
        let value = support::status(EmulationSessionStatus {
            session_id: "session".into(),
            data_source_id: "source".into(),
            state,
            guest_phase: EmulationGuestPhase::Booting,
            logical_length: u64::MAX,
            maintenance_media: false,
            error: None,
        });
        assert_eq!(value.state, expected as i32);
        assert_eq!(value.guest_phase, wire::GuestPhase::Booting as i32);
        assert_eq!(value.logical_length, u64::MAX);
    }
}
