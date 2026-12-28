use super::*;
use crate::commands::command_support::run_case_read_command;
use crate::state::require_active_case;
use std::time::Duration;

impl AppState {
    pub(crate) async fn case_transition(
        &self,
    ) -> Result<Arc<tokio::sync::OwnedRwLockWriteGuard<()>>, CommandError> {
        tokio::time::timeout(
            Duration::from_secs(5),
            self.case_lifecycle.clone().write_owned(),
        )
        .await
        .map(Arc::new)
        .map_err(|_| CommandError::timeout("Timed out waiting for active case operations"))
    }
}

fn case() -> (tempfile::TempDir, AppState) {
    let parent =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.codex-tmp/case-database");
    std::fs::create_dir_all(&parent).unwrap();
    let temp = tempfile::tempdir_in(parent).unwrap();
    let active = app_services::cases::create_case(temp.path(), "access", None).unwrap();
    let state = AppState::default();
    state.set_test_case(Some(active));
    (temp, state)
}

#[tokio::test]
async fn bound_writer_releases_the_case_mutex_while_retaining_lifecycle_access() {
    let (_temp, state) = case();
    let snapshot = require_active_case(&state).unwrap();
    state
        .with_case_write_session(&snapshot, |writer| {
            assert!(state.active_case.try_lock().is_ok());
            assert!(state.case_lifecycle.try_write().is_err());
            assert!(persistence_sqlite::repositories::CaseRepo::new(writer)
                .find_by_id(&snapshot.meta.id)
                .unwrap()
                .is_some());
            Ok(())
        })
        .unwrap();
    drop(snapshot);
    assert!(state.case_lifecycle.try_write().is_ok());
}

#[tokio::test]
async fn connections_and_snapshots_prevent_case_transition_until_released() {
    let (_temp, state) = case();
    let snapshot = require_active_case(&state).unwrap();
    let first = state.get_read_connection().unwrap();
    let second = state.get_read_connection().unwrap();
    assert!(state.case_lifecycle.try_write().is_err());
    drop(snapshot);
    drop(first);
    assert!(state.case_lifecycle.try_write().is_err());
    drop(second);
    let transition = state.case_transition().await.unwrap();
    assert_eq!(
        require_active_case(&state).unwrap_err().category,
        "validation"
    );
    assert!(state.get_connection().is_err());
    drop(transition);
    assert!(state.get_connection().is_ok());
}

#[test]
fn writer_policy_is_explicit_and_reader_rejects_mutation() {
    let (_temp, state) = case();
    let writer = state.get_connection().unwrap();
    let policy = persistence_sqlite::test_fixtures::writer_policy(writer.session()).unwrap();
    assert_eq!(policy.foreign_keys, 1);
    assert_eq!(policy.synchronous, 1);
    assert_eq!(policy.busy_timeout_ms, 30_000);
    let reader = state.get_read_connection().unwrap();
    assert!(persistence_sqlite::test_fixtures::reader_query_only(reader.session()).unwrap());
    let active = require_active_case(&state).unwrap();
    assert!(
        persistence_sqlite::test_fixtures::read_only_case_rename_is_rejected(
            reader.session(),
            &active.case_id,
        )
        .unwrap()
    );
}

#[tokio::test]
async fn aborted_async_query_retains_access_until_blocking_worker_exits() {
    let (_temp, state) = case();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let worker_state = state.clone();
    let task = tokio::spawn(async move {
        run_case_read_command(worker_state, move |conn, _| {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            persistence_sqlite::repositories::CaseRepo::new(conn)
                .list_all()
                .map(|cases| cases.len())
                .map_err(CommandError::from_typed_service_error)
        })
        .await
    });
    started_rx.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(state.case_lifecycle.try_write().is_err());
    release_tx.send(()).unwrap();
    let access = tokio::time::timeout(Duration::from_secs(2), state.case_lifecycle.write())
        .await
        .unwrap();
    drop(access);
}

#[test]
fn exhausted_pool_does_not_hold_pool_registry_mutex() {
    let (_temp, state) = case();
    let readers = (0..4)
        .map(|_| state.get_read_connection().unwrap())
        .collect::<Vec<_>>();
    let worker_state = state.clone();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        worker_state.get_read_connection().unwrap()
    });
    started_rx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert!(state.read_pool.try_lock().is_ok());
    assert!(state.case_lifecycle.try_write().is_err());
    drop(readers);
    drop(worker.join().unwrap());
    assert!(state.case_lifecycle.try_write().is_ok());
}

#[tokio::test]
async fn transition_timeout_preserves_case_and_allows_retry() {
    let (_temp, state) = case();
    let reader = state.get_read_connection().unwrap();
    let error = state.case_transition().await.unwrap_err();
    assert_eq!(error.category, "timeout");
    assert!(state.active_case.lock().unwrap().is_some());
    assert!(state.read_pool.lock().unwrap().is_some());
    assert!(state.clear_test_case().is_err());
    drop(reader);
    assert!(state.case_transition().await.is_ok());
}

#[test]
fn missing_case_database_is_not_created_by_writer_checkout() {
    let (temp, state) = case();
    let missing = temp.path().join("missing-workspace");
    state
        .active_case
        .lock()
        .unwrap()
        .as_mut()
        .and_then(Arc::get_mut)
        .expect("the fixture is the only owner before checkout")
        .case_root = missing.clone();
    assert!(state.get_connection().is_err());
    assert!(!missing.exists());
}

#[tokio::test]
async fn opaque_session_retains_the_captured_case_until_blocking_read_exits() {
    let (_temp, state) = case();
    let expected = require_active_case(&state).unwrap();
    let worker_state = state.clone();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let task = tokio::spawn(async move {
        tauri::async_runtime::spawn_blocking(move || {
            worker_state.with_case_read_session(&expected, |session| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                let _ = persistence_sqlite::investigation_steps::list_steps(
                    session,
                    &expected.case_id,
                    &Default::default(),
                )
                .unwrap();
                Ok(())
            })
        })
        .await
    });
    started_rx.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(state.case_lifecycle.try_write().is_err());
    assert!(state.read_pool.try_lock().is_ok());
    release_tx.send(()).unwrap();
    let transition = tokio::time::timeout(Duration::from_secs(5), state.case_lifecycle.write())
        .await
        .unwrap();
    drop(transition);
    let expected = require_active_case(&state).unwrap();
    state
        .with_case_read_session(&expected, |session| {
            assert!(
                persistence_sqlite::CaseReadAccess::current_schema_version(session)
                    .unwrap()
                    .is_some()
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn opaque_session_rejects_a_foreign_capture_and_returns_pool_slots_after_error() {
    let (_temp, state) = case();
    let (_other_temp, other_state) = case();
    let foreign = require_active_case(&other_state).unwrap();
    assert!(state.with_case_read_session(&foreign, |_| Ok(())).is_err());
    let expected = require_active_case(&state).unwrap();
    for _ in 0..6 {
        let result: Result<(), CommandError> = state.with_case_read_session(&expected, |_| {
            Err(CommandError::invalid_input("fixture failure"))
        });
        assert!(result.is_err());
    }
    state.with_case_read_session(&expected, |_| Ok(())).unwrap();
}
