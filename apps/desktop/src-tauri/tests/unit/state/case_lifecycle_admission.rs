use super::*;
use crate::state::case_access::require_active_case;

#[tokio::test]
async fn transition_cancels_the_task_before_waiting_for_its_case_access() {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/case-lifecycle-admission");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let active = app_services::case_service::create_case(workspace.path(), "drain", None).unwrap();
    let state = AppState::default();
    state.set_test_case(Some(active));
    let snapshot = require_active_case(&state).unwrap();
    let identity = active_case_identity(&state).unwrap().unwrap();
    let (started_sender, started_receiver) = tokio::sync::oneshot::channel();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    state
        .task_manager()
        .spawn_scoped(
            "held-access".into(),
            crate::state::TaskScope::case(&identity.case_id, "held-access"),
            cancel,
            {
                move || {
                    let _access = snapshot;
                    started_sender.send(()).unwrap();
                    let deadline = std::time::Instant::now() + Duration::from_secs(5);
                    while !worker_cancel.load(std::sync::atomic::Ordering::Acquire) {
                        assert!(std::time::Instant::now() < deadline);
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                }
            },
        )
        .unwrap();
    started_receiver.await.unwrap();
    let access = tokio::time::timeout(
        Duration::from_secs(2),
        begin(&state, Retirement::Case(&identity)),
    )
    .await
    .expect("cancellation releases the original case access")
    .unwrap();
    assert_eq!(
        state.task_manager().task_count_for_case(&identity.case_id),
        0
    );
    assert!(require_active_case(&state).is_err());
    drop(access);
    assert!(require_active_case(&state).is_ok());
}

#[tokio::test]
async fn cancelled_admission_restores_the_original_case_task_admission() {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/case-lifecycle-admission");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let active = app_services::case_service::create_case(workspace.path(), "cancel", None).unwrap();
    let state = AppState::default();
    state.set_test_case(Some(active));
    let snapshot = require_active_case(&state).unwrap();
    let identity = active_case_identity(&state).unwrap().unwrap();
    let worker_state = state.clone();
    let worker_identity = identity.clone();
    let admission =
        tokio::spawn(async move { begin(&worker_state, Retirement::Case(&worker_identity)).await });
    tokio::time::timeout(Duration::from_secs(2), async {
        while state.case_access().is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    admission.abort();
    assert!(admission.await.unwrap_err().is_cancelled());
    drop(snapshot);
    let owner = tokio::time::timeout(
        Duration::from_secs(2),
        state.case_transition_owner.clone().lock_owned(),
    )
    .await
    .unwrap();
    drop(owner);
    state
        .task_manager()
        .spawn_scoped(
            "after-cancel".into(),
            crate::state::TaskScope::case(&identity.case_id, "after-cancel"),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            || Ok(()),
        )
        .unwrap();
    assert_eq!(
        state
            .task_manager()
            .wait_task("after-cancel", Duration::from_secs(2)),
        Some(Ok(())),
    );
}

#[tokio::test]
async fn opening_the_current_root_preserves_running_work_and_session() {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/case-lifecycle-admission");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let active = app_services::case_service::create_case(workspace.path(), "same", None).unwrap();
    let root = active.case_root.clone();
    let state = AppState::default();
    state.set_test_case(Some(active));
    let identity = active_case_identity(&state).unwrap().unwrap();
    let snapshot = require_active_case(&state).unwrap();
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (release, received) = std::sync::mpsc::channel();
    state
        .task_manager()
        .spawn_scoped(
            "kept".into(),
            crate::state::TaskScope::case(&identity.case_id, "kept"),
            cancel.clone(),
            move || {
                let _access = snapshot;
                received.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(())
            },
        )
        .unwrap();
    assert!(matches!(
        open(&state, &root).await.unwrap(),
        OpenAdmission::Current(_)
    ));
    assert!(!cancel.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(active_case_identity(&state).unwrap(), Some(identity));
    release.send(()).unwrap();
    assert_eq!(
        state
            .task_manager()
            .wait_task("kept", Duration::from_secs(2)),
        Some(Ok(()))
    );
}

#[tokio::test]
async fn lifecycle_release_reactivates_admission_before_unlocking_readers() {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/case-lifecycle-admission");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let active = app_services::case_service::create_case(workspace.path(), "order", None).unwrap();
    let state = AppState::default();
    state.set_test_case(Some(active));
    let identity = active_case_identity(&state).unwrap().unwrap();
    let access = begin(&state, Retirement::Case(&identity)).await.unwrap();
    let lifecycle = state.case_lifecycle.clone();
    let (started_sender, started_receiver) = tokio::sync::oneshot::channel();
    let (acquired_sender, mut acquired_receiver) = tokio::sync::oneshot::channel();
    let (release_sender, release_receiver) = tokio::sync::oneshot::channel();
    let reader = tokio::spawn(async move {
        started_sender.send(()).unwrap();
        let guard = lifecycle.read_owned().await;
        acquired_sender.send(()).unwrap();
        release_receiver.await.unwrap();
        drop(guard);
    });
    started_receiver.await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut acquired_receiver)
            .await
            .is_err()
    );
    drop(access);
    acquired_receiver.await.unwrap();
    state
        .task_manager()
        .spawn_scoped(
            "after-order".into(),
            crate::state::TaskScope::case(&identity.case_id, "after-order"),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            || Ok(()),
        )
        .unwrap();
    release_sender.send(()).unwrap();
    reader.await.unwrap();
}

#[tokio::test]
async fn lifecycle_release_ignores_a_poisoned_case_mutex() {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/case-lifecycle-admission");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let active = app_services::case_service::create_case(workspace.path(), "poison", None).unwrap();
    let state = AppState::default();
    state.set_test_case(Some(active));
    let identity = active_case_identity(&state).unwrap().unwrap();
    let access = begin(&state, Retirement::Case(&identity)).await.unwrap();
    let poisoned = state.clone();
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.active_case.lock().unwrap();
        panic!("poison active case mutex");
    })
    .join();
    drop(access);
    assert!(state.active_case.lock().is_err());
}
