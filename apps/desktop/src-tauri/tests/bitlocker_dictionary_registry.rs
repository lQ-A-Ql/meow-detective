use std::sync::{Arc, Barrier};
use std::time::Duration;

use domain::bitlocker::{BitLockerDictionaryBackend, BitLockerDictionaryPhase};
use domain::structure::{AcquisitionId, SourceBinding, SourceCaptureRef, SourceRevisionRef};
use forensics_desktop_lib::state::BitLockerDictionaryAttackRegistry;
use source_kernel::task_runtime::{TaskManager, TaskScope};

#[path = "bitlocker_dictionary_registry/revision.rs"]
mod revision;
#[path = "bitlocker_dictionary_registry/termination.rs"]
mod termination;

fn binding(revision: u64) -> SourceBinding {
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision,
    };
    SourceBinding::new(
        SourceCaptureRef::new(source.clone(), AcquisitionId("capture".into())).unwrap(),
        "ab".repeat(32),
        "physical",
        vec![source],
    )
    .unwrap()
}

#[test]
fn concurrent_admission_has_one_owner_and_preserves_its_backend() {
    let registry = Arc::new(BitLockerDictionaryAttackRegistry::default());
    let barrier = Arc::new(Barrier::new(2));
    let results = std::thread::scope(|threads| {
        let handles = [
            BitLockerDictionaryBackend::Cpu,
            BitLockerDictionaryBackend::Gpu,
        ]
        .into_iter()
        .map(|backend| {
            let registry = registry.clone();
            let barrier = barrier.clone();
            threads.spawn(move || {
                barrier.wait();
                registry
                    .admit(binding(1), 2, backend, 1024)
                    .map(|state| (backend, state))
            })
        })
        .collect::<Vec<_>>();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.len(), 1);
    let (backend, winner) = &results[0];
    let stored = registry
        .get(&winner.task_id, &binding(1).capture().source)
        .unwrap();
    assert_eq!(&stored.backend, backend);
    assert_eq!(stored.task_id, winner.task_id);
}

#[test]
fn completed_task_cannot_be_changed_to_cancelling_before_worker_return() {
    let registry = Arc::new(BitLockerDictionaryAttackRegistry::default());
    let task = registry
        .admit(binding(1), 2, BitLockerDictionaryBackend::Cpu, 1024)
        .unwrap();
    let published = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let task_manager = TaskManager::new();
    let worker_registry = registry.clone();
    let worker_published = published.clone();
    let worker_release = release.clone();
    let task_id = task.task_id.clone();
    task_manager
        .spawn_scoped(
            task_id.clone(),
            TaskScope::data_source("case", "source", &task_id),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            move || {
                assert!(worker_registry.finish(
                    &task.task_id,
                    BitLockerDictionaryPhase::Found,
                    Some((42, 1024, 1024)),
                    None
                ));
                worker_published.wait();
                worker_release.wait();
                Ok(())
            },
        )
        .unwrap();
    published.wait();
    let running = task_manager.is_running(&task_id);
    let cancelled = registry.request_cancel(&task_id, &binding(1).capture().source);
    let phase = registry
        .get(&task_id, &binding(1).capture().source)
        .unwrap()
        .phase;
    release.wait();
    assert!(task_manager
        .wait_task(&task_id, Duration::from_secs(5))
        .unwrap()
        .is_ok());
    assert!(running);
    assert!(!cancelled);
    assert_eq!(phase, BitLockerDictionaryPhase::Found);
}

#[test]
fn new_attempt_has_an_independent_identity_and_rejects_old_updates() {
    let registry = BitLockerDictionaryAttackRegistry::default();
    let old = registry
        .admit(binding(1), 2, BitLockerDictionaryBackend::Cpu, 100)
        .unwrap();
    assert!(registry.request_cancel(&old.task_id, &binding(1).capture().source));
    assert!(registry.finish(
        &old.task_id,
        BitLockerDictionaryPhase::Cancelled,
        None,
        None
    ));
    let next = registry
        .admit(binding(2), 2, BitLockerDictionaryBackend::Gpu, 200)
        .unwrap();
    assert_ne!(old.task_id, next.task_id);
    assert!(!registry.progress(&old.task_id, 100, 100, 100));
    assert!(!registry.request_cancel(&old.task_id, &binding(1).capture().source));
    assert!(registry
        .get(&next.task_id, &binding(1).capture().source)
        .is_none());
    let current = registry
        .get(&next.task_id, &binding(2).capture().source)
        .unwrap();
    assert_eq!(current.backend, BitLockerDictionaryBackend::Gpu);
    assert_eq!(current.phase, BitLockerDictionaryPhase::Queued);
    assert_eq!(current.tested_candidates, 0);
}

#[test]
fn cancellation_during_registration_is_applied_to_the_registered_task() {
    let registry = Arc::new(BitLockerDictionaryAttackRegistry::default());
    let task = registry
        .admit(binding(1), 2, BitLockerDictionaryBackend::Cpu, 1024)
        .unwrap();
    let task_manager = TaskManager::new();
    let selected_binding = binding(1);
    let selected = &selected_binding.capture().source;
    assert_eq!(
        registry
            .reconcile_volume(selected, 2, |task| task_manager.is_running(task))
            .unwrap()
            .phase,
        BitLockerDictionaryPhase::Queued
    );
    assert!(registry.request_cancel(&task.task_id, selected));
    let release = Arc::new(Barrier::new(2));
    let worker_release = release.clone();
    let token = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_token = token.clone();
    let worker_registry = registry.clone();
    let task_id = task.task_id.clone();
    task_manager
        .spawn_scoped(
            task_id.clone(),
            TaskScope::data_source("case", "source", &task_id),
            token,
            move || {
                worker_release.wait();
                assert!(worker_token.load(std::sync::atomic::Ordering::Acquire));
                worker_registry.finish(
                    &task.task_id,
                    BitLockerDictionaryPhase::Cancelled,
                    None,
                    None,
                );
                Ok(())
            },
        )
        .unwrap();
    let cancellation_pending = registry.registered(&task_id);
    let cancellation_requested = task_manager.cancel(&task_id);
    release.wait();
    assert!(task_manager
        .wait_task(&task_id, Duration::from_secs(5))
        .unwrap()
        .is_ok());
    assert!(cancellation_pending);
    assert!(cancellation_requested);
    assert_eq!(
        registry.get(&task_id, selected).unwrap().phase,
        BitLockerDictionaryPhase::Cancelled
    );
}
