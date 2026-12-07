use std::time::Duration;

use app_services::case_service;
use uuid::Uuid;

use super::super::transition::{
    active_case_identity, begin_active_case_transition, clear_active_case_if_matches,
};
use crate::state::AppState;

#[test]
fn rollback_restores_previous_active_case() {
    let parent = test_parent("rollback");
    let first = case_service::create_case(&parent, "first", Some("tester")).unwrap();
    let first_id = first.meta.id.0.clone();
    let second = case_service::create_case(&parent, "second", Some("tester")).unwrap();
    let second_id = second.meta.id.0.clone();
    let state = AppState::default();
    *state.active_case.lock().unwrap() = Some(first);

    let transition =
        begin_active_case_transition(&state, second, Duration::from_millis(100)).unwrap();
    assert_eq!(
        active_case_identity(&state).unwrap().unwrap().case_id,
        second_id
    );

    transition.rollback(&state, Duration::from_millis(100));

    assert_eq!(
        active_case_identity(&state).unwrap().unwrap().case_id,
        first_id
    );
    drop(state);
    std::fs::remove_dir_all(parent).unwrap();
}

#[test]
fn conditional_clear_does_not_remove_a_different_case() {
    let parent = test_parent("conditional-clear");
    let first = case_service::create_case(&parent, "first", Some("tester")).unwrap();
    let first_identity = {
        let state = AppState::default();
        *state.active_case.lock().unwrap() = Some(first);
        active_case_identity(&state).unwrap().unwrap()
    };
    let second = case_service::create_case(&parent, "second", Some("tester")).unwrap();
    let second_id = second.meta.id.0.clone();
    let state = AppState::default();
    *state.active_case.lock().unwrap() = Some(second);

    assert!(!clear_active_case_if_matches(&state, &first_identity).unwrap());
    assert_eq!(
        active_case_identity(&state).unwrap().unwrap().case_id,
        second_id
    );
    drop(state);
    std::fs::remove_dir_all(parent).unwrap();
}

#[test]
fn conditional_clear_rejects_a_reopened_session_of_the_same_case() {
    let parent = test_parent("reopened-session");
    let active = case_service::create_case(&parent, "current", None).unwrap();
    let root = active.case_root.clone();
    let state = AppState::default();
    *state.active_case.lock().unwrap() = Some(active);
    let expected = active_case_identity(&state).unwrap().unwrap();
    *state.active_case.lock().unwrap() = None;
    let reopened = case_service::open_case(&root).unwrap();
    assert_ne!(reopened.session_id, expected.session_id);
    *state.active_case.lock().unwrap() = Some(reopened);
    assert!(!clear_active_case_if_matches(&state, &expected).unwrap());
    assert!(state.active_case.lock().unwrap().is_some());
    drop(state);
    std::fs::remove_dir_all(parent).unwrap();
}

#[tokio::test]
async fn conditional_clear_releases_the_case_read_pool() {
    let parent = test_parent("read-pool-clear");
    let active = case_service::create_case(&parent, "pool", None).unwrap();
    let state = AppState::default();
    *state.active_case.lock().unwrap() = Some(active);
    let identity = active_case_identity(&state).unwrap().unwrap();
    drop(state.get_read_connection().unwrap());
    assert!(state.read_pool.lock().unwrap().is_some());
    let _access = state.case_transition().await.unwrap();
    assert!(clear_active_case_if_matches(&state, &identity).unwrap());
    assert!(state.read_pool.lock().unwrap().is_none());
    assert!(state.active_case.lock().unwrap().is_none());
    std::fs::remove_dir_all(parent).unwrap();
}

fn test_parent(label: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/test-workspaces/case-lifecycle")
        .join(format!(
            "Meow_Detective-case-transition-{label}-{}",
            Uuid::new_v4()
        ))
}

#[tokio::test]
async fn reopening_the_active_root_preserves_the_session_and_running_background_work() {
    use crate::commands::case_commands::open::current_case_summary;
    use source_kernel::task_runtime::TaskScope;
    use std::sync::{atomic::AtomicBool, mpsc, Arc};

    let parent = test_parent("same-case");
    let active = case_service::create_case(&parent, "current", None).unwrap();
    let root = active.case_root.clone();
    let database = active.db_path();
    let case_id = active.meta.id.0.clone();
    let session = active.session_id.clone();
    let state = AppState::default();
    *state.active_case.lock().unwrap() = Some(active);
    let (entered, started) = mpsc::channel();
    let (release, waiting) = mpsc::channel();
    state
        .task_manager
        .spawn_scoped(
            "same-case-reader".into(),
            TaskScope::case(&case_id, "same-case-reader"),
            Arc::new(AtomicBool::new(false)),
            move || {
                let connection =
                    persistence_sqlite::open_existing_case_read_only(&database).unwrap();
                connection
                    .query_row("SELECT COUNT(*) FROM cases", [], |row| row.get::<_, u64>(0))
                    .unwrap();
                entered.send(()).unwrap();
                waiting.recv().unwrap();
                Ok(())
            },
        )
        .unwrap();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let lifecycle = state.case_transition().await.unwrap();
    let current = current_case_summary(&state, &root.join("."))
        .unwrap()
        .unwrap();
    assert_eq!(current.id.0, case_id);
    assert_eq!(
        state
            .active_case
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .session_id,
        session
    );
    assert!(state.task_manager.is_running("same-case-reader"));
    drop(lifecycle);
    release.send(()).unwrap();
    state
        .task_manager
        .wait_task("same-case-reader", Duration::from_secs(5))
        .unwrap()
        .unwrap();
    drop(state);
    std::fs::remove_dir_all(parent).unwrap();
}
