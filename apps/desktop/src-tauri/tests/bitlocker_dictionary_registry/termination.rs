use super::*;

#[test]
fn registered_dictionary_worker_failure_is_reconciled_after_task_manager_completion() {
    for cancelling in [false, true] {
        let registry = Arc::new(BitLockerDictionaryAttackRegistry::default());
        let task = registry
            .admit(binding(1), 2, BitLockerDictionaryBackend::Cpu, 1024)
            .unwrap();
        let manager = TaskManager::new();
        let ready = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let worker_ready = ready.clone();
        let worker_release = release.clone();
        let worker_registry = registry.clone();
        let task_id = task.task_id.clone();
        let worker_task_id = task_id.clone();
        manager
            .spawn_scoped(
                task_id.clone(),
                TaskScope::data_source("case", "source", &task_id),
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
                move || {
                    worker_registry.progress(&worker_task_id, 1, 16, 1024);
                    worker_ready.wait();
                    worker_release.wait();
                    panic!("dictionary worker terminated before publishing a result");
                },
            )
            .unwrap();
        assert!(!registry.registered(&task_id));
        ready.wait();
        if cancelling {
            assert!(registry.request_cancel(&task_id, &binding(1).capture().source));
            assert!(manager.cancel(&task_id));
        }
        let phase = registry
            .reconcile_volume(&binding(1).capture().source, 2, |task| {
                manager.is_running(task)
            })
            .unwrap()
            .phase;
        assert_eq!(
            phase,
            if cancelling {
                BitLockerDictionaryPhase::Cancelling
            } else {
                BitLockerDictionaryPhase::Running
            }
        );
        release.wait();
        manager
            .wait_for_group_prefix("case", &task_id, &std::sync::atomic::AtomicBool::new(false))
            .unwrap();
        assert_eq!(
            manager.wait_task(&task_id, Duration::ZERO).unwrap(),
            Err("Task panicked".into())
        );
        let current = registry
            .reconcile_volume(&binding(1).capture().source, 2, |task| {
                manager.is_running(task)
            })
            .unwrap();
        assert_eq!(
            current.phase,
            if cancelling {
                BitLockerDictionaryPhase::Cancelled
            } else {
                BitLockerDictionaryPhase::Failed
            }
        );
        assert_eq!(
            current.error.as_deref(),
            (!cancelling).then_some("BITLOCKER_DICTIONARY_TASK_FAILED")
        );
        assert!(!registry.progress(&task_id, 2, 32, 1024));
        assert!(!registry.request_cancel(&task_id, &binding(1).capture().source));
    }
}
