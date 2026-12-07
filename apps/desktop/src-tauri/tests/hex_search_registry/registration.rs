use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{sync_channel, SyncSender},
    Arc,
};
use std::time::Duration;

use source_kernel::task_runtime::{TaskManager, TaskPriority, TaskScope};

use super::*;

fn running_task(manager: &TaskManager, task_id: &str) -> (Arc<AtomicBool>, SyncSender<()>) {
    let token = Arc::new(AtomicBool::new(false));
    let (ready_sender, ready_receiver) = sync_channel(0);
    let (release_sender, release_receiver) = sync_channel(0);
    manager
        .spawn_scoped_parallel(
            task_id.to_string(),
            TaskScope::data_source("case", "a", task_id),
            TaskPriority::Interactive,
            token.clone(),
            move || {
                ready_sender.send(()).unwrap();
                release_receiver
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                Ok(())
            },
        )
        .unwrap();
    ready_receiver.recv_timeout(Duration::from_secs(5)).unwrap();
    (token, release_sender)
}

#[test]
fn cancellation_before_registration_is_preserved_until_the_task_can_be_cancelled() {
    let registry = HexSearchJobRegistry::default();
    let manager = TaskManager::new();
    let task_id = start(&registry, "case", "ds:a:1");
    assert_eq!(
        registry
            .reconcile("case", "ds:a:1", |task| manager.is_running(task))
            .unwrap()
            .phase,
        HexSearchPhase::Queued
    );
    assert!(registry.request_cancel("case", "ds:a:1", &task_id));
    assert!(!manager.cancel(&task_id));
    assert_eq!(
        registry
            .reconcile("case", "ds:a:1", |task| manager.is_running(task))
            .unwrap()
            .phase,
        HexSearchPhase::Cancelling
    );
    let (token, release) = running_task(&manager, &task_id);
    let pending = registry.registered("case", "ds:a:1", &task_id);
    let cancelled = pending && manager.cancel(&task_id);
    let token_cancelled = token.load(Ordering::Acquire);
    release.send(()).unwrap();
    assert!(manager
        .wait_task(&task_id, Duration::from_secs(5))
        .unwrap()
        .is_ok());
    assert!(pending);
    assert!(cancelled);
    assert!(token_cancelled);
    assert_eq!(
        registry
            .reconcile("case", "ds:a:1", |task| manager.is_running(task))
            .unwrap()
            .phase,
        HexSearchPhase::Cancelled
    );
}

#[test]
fn replacement_cancels_a_previous_task_that_registers_later() {
    let registry = HexSearchJobRegistry::default();
    let manager = TaskManager::new();
    let previous = start(&registry, "case", "ds:a:1");
    let HexSearchAdmission::Replace { status, .. } = registry.admit(
        "case",
        "ds:a:1",
        HexSearchMode::Ascii,
        b"AB",
        reference("case", "ds:a:1", 1),
        1000,
    ) else {
        panic!("different query must replace");
    };
    assert!(!manager.cancel(&previous));
    let (token, release) = running_task(&manager, &previous);
    let pending = registry.registered("case", "ds:a:1", &previous);
    let cancelled = pending && manager.cancel(&previous);
    let token_cancelled = token.load(Ordering::Acquire);
    release.send(()).unwrap();
    assert!(manager
        .wait_task(&previous, Duration::from_secs(5))
        .unwrap()
        .is_ok());
    assert!(pending);
    assert!(cancelled);
    assert!(token_cancelled);
    assert!(
        !registry.update_if_current("case", "ds:a:1", &previous, |state| {
            state.phase = HexSearchPhase::Completed;
        })
    );
    assert_eq!(
        registry
            .reconcile("case", "ds:a:1", |task| manager.is_running(task))
            .unwrap(),
        status
    );
}

#[test]
fn registered_tasks_are_reconciled_only_after_the_worker_returns() {
    for cancelling in [false, true] {
        let registry = HexSearchJobRegistry::default();
        let manager = TaskManager::new();
        let task_id = start(&registry, "case", "ds:a:1");
        let (_, release) = running_task(&manager, &task_id);
        assert!(!registry.registered("case", "ds:a:1", &task_id));
        if cancelling {
            assert!(registry.request_cancel("case", "ds:a:1", &task_id));
            assert!(manager.cancel(&task_id));
        }
        let phase = registry
            .reconcile("case", "ds:a:1", |task| manager.is_running(task))
            .unwrap()
            .phase;
        release.send(()).unwrap();
        assert!(manager
            .wait_task(&task_id, Duration::from_secs(5))
            .unwrap()
            .is_ok());
        assert_eq!(
            phase,
            if cancelling {
                HexSearchPhase::Cancelling
            } else {
                HexSearchPhase::Queued
            }
        );
        let settled = registry
            .reconcile("case", "ds:a:1", |task| manager.is_running(task))
            .unwrap();
        assert_eq!(
            settled.phase,
            if cancelling {
                HexSearchPhase::Cancelled
            } else {
                HexSearchPhase::Failed
            }
        );
        assert_eq!(
            settled.error.as_deref(),
            (!cancelling).then_some("task_interrupted")
        );
        complete(&registry, "case", "ds:a:1");
        assert!(!registry.request_cancel("case", "ds:a:1", &task_id));
        assert_eq!(
            registry
                .reconcile("case", "ds:a:1", |task| manager.is_running(task))
                .unwrap()
                .phase,
            HexSearchPhase::Completed
        );
    }
}
