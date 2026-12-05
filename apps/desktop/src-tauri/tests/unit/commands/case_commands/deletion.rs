use super::release_active_case_for_deletion;
use crate::commands::case_commands::transition::active_case_identity;
use crate::state::AppState;
use app_services::case_service;

#[tokio::test]
async fn deletion_releases_active_sqlite_and_pooled_connections_before_removing_files() {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/test-workspaces/case-lifecycle");
    std::fs::create_dir_all(&parent).unwrap();
    let directory = tempfile::tempdir_in(parent).unwrap();
    let active = case_service::create_case(directory.path(), "delete-active", None).unwrap();
    let root = active.case_root.clone();
    let state = AppState::default();
    *state.active_case.lock().unwrap() = Some(active);
    drop(state.get_read_connection().unwrap());
    let identity = active_case_identity(&state).unwrap().unwrap();
    let _lifecycle = state.case_transition().await.unwrap();

    release_active_case_for_deletion(&state, &identity).unwrap();
    assert!(state.active_case.lock().unwrap().is_none());
    assert!(state.read_pool.lock().unwrap().is_none());
    case_service::delete_case_in(&root).unwrap();
    assert!(!root.exists());
}
