use super::*;
use crate::state::require_active_case;
use crate::state::require_case;
use crate::state::snapshot_active_case;
use app_services::cases as case_service;
use uuid::Uuid;

#[test]
fn active_case_snapshot_and_pool_connection_stay_in_sync() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/case-access")
        .join(format!(
            "Meow_Detective-command-support-test-{}",
            Uuid::new_v4()
        ));
    let active = case_service::create_case(&root, "Command Support", Some("Codex Test")).unwrap();
    let state = AppState::default();

    assert!(snapshot_active_case(&state).unwrap().is_none());

    state.set_test_case(Some(active));
    state.get_connection().unwrap();

    let snapshot = require_active_case(&state).unwrap();
    assert!(require_case(&state, "another-case").is_err());
    let bound = require_case(&state, &snapshot.case_id).unwrap();
    assert_eq!(bound.session_id, snapshot.session_id);
    drop(bound);
    assert_eq!(snapshot.case_root.parent(), Some(root.as_path()));
    get_case_connection(&state).unwrap();
    drop(snapshot);

    state.set_test_case(None);
    let err = require_active_case(&state).unwrap_err();
    assert_eq!(err.code, "NO_ACTIVE_CASE");

    state.clear_test_case().unwrap();
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn emulation_audit_events_map_to_their_persisted_actions() {
    assert_eq!(
        EmulationAuditEvent::Prepare.action().as_str(),
        "emulation.prepare"
    );
    assert_eq!(
        EmulationAuditEvent::Launch.action().as_str(),
        "emulation.launch"
    );
    assert_eq!(
        EmulationAuditEvent::Release.action().as_str(),
        "emulation.release"
    );
}
