#[cfg(feature = "emulation")]
use super::*;
use crate::state::require_active_case;
use crate::state::require_case;
use crate::state::AppState;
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

    assert!(state.case_session_reader().snapshot().unwrap().is_none());

    state.set_test_case(Some(active));
    state.get_connection().unwrap();

    let snapshot = require_active_case(&state).unwrap();
    assert!(require_case(&state, "another-case").is_err());
    let bound = require_case(&state, &snapshot.case_id).unwrap();
    assert_eq!(bound.session_id, snapshot.session_id);
    drop(bound);
    assert_eq!(snapshot.case_root.parent(), Some(root.as_path()));
    state.get_read_connection().unwrap();
    drop(snapshot);

    state.set_test_case(None);
    let err = require_active_case(&state).unwrap_err();
    assert_eq!(err.code, "NO_ACTIVE_CASE");

    state.clear_test_case().unwrap();
    std::fs::remove_dir_all(root).ok();
}

#[cfg(feature = "emulation")]
#[test]
fn lifecycle_audit_uses_the_captured_case_and_session() {
    let workspace = tempfile::tempdir().unwrap();
    let state = AppState::new(workspace.path().to_owned());
    let active = case_service::create_case(workspace.path(), "Session audit", None).unwrap();
    state.set_test_case(Some(active));
    let bound = require_active_case(&state).unwrap();
    write_emulation_audit_log(
        &bound,
        EmulationAuditEvent::Prepare,
        "vm-session",
        "source",
        "DescriptorReady",
    );
    let db = app_services::cases::CaseReadSession::open(&bound.db_path()).unwrap();
    let entries = persistence_sqlite::repositories::AuditRepo::new(&db)
        .query(Some(&bound.case_id), Some("emulation.prepare"), 10, 0)
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].resource_id.as_deref(), Some("vm-session"));
    let details: serde_json::Value = serde_json::from_str(&entries[0].details).unwrap();
    assert_eq!(
        details,
        serde_json::json!({
            "sessionId": "vm-session", "dataSourceId": "source",
            "state": "DescriptorReady", "controlMode": "interactiveOnly"
        })
    );
}

#[cfg(feature = "emulation")]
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
