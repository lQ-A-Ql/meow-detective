use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

use source_kernel::{
    resources::{ResourceError, ResourcePool, Resources},
    task_runtime::{
        TaskCancellationError, TaskCancellationReason, TaskCancellationScope, TaskManager,
        TaskScope,
    },
};

fn targets(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|id| (*id).into()).collect()
}

fn start_root(manager: &TaskManager, id: &str, scope: TaskScope) -> mpsc::Sender<()> {
    let (release, wait) = mpsc::channel();
    manager
        .spawn_scoped(
            id.into(),
            scope,
            Arc::new(AtomicBool::new(false)),
            move || {
                wait.recv().unwrap();
                Ok(())
            },
        )
        .unwrap();
    release
}

fn finish_root(manager: &TaskManager, id: &str, release: mpsc::Sender<()>) {
    release.send(()).unwrap();
    assert_eq!(manager.wait_task(id, Duration::from_secs(2)), Some(Ok(())));
}

#[test]
fn retiring_one_input_cancels_the_shared_run_and_refuses_partial_readmission() {
    let manager = TaskManager::new();
    let scope = TaskScope::sources("case", targets(&["disk", "lv", "other"]), "assembly");
    let cancellation = Arc::new(AtomicBool::new(false));
    let registration = manager
        .reserve_scoped("assembly".into(), &scope, &cancellation)
        .unwrap();
    let unrelated = start_root(
        &manager,
        "unrelated",
        TaskScope::data_source("case", "b", "b"),
    );
    assert_eq!(manager.task_count_for_case_wide("case"), 0);
    for input in ["disk", "lv", "other"] {
        assert_eq!(
            manager.active_task_ids_for_data_source("case", input),
            ["assembly"]
        );
    }
    manager.retire_source_and_drain("case", "lv", Duration::ZERO);
    assert!(cancellation.load(Ordering::Acquire));
    drop(registration);
    assert!(manager
        .reserve_scoped("retry".into(), &scope, &Arc::new(AtomicBool::new(false)))
        .is_err());
    assert!(manager
        .active_task_ids_for_data_source("case", "disk")
        .is_empty());
    finish_root(&manager, "unrelated", unrelated);
}

#[test]
fn shared_consumers_and_late_children_use_the_same_attempt_cancellation() {
    let manager = TaskManager::new();
    let scope = manager.cancellation_scope("root", "attempt-a");
    assert_eq!(manager.task_count(), 0);
    assert!(!manager.cancel_consumers("root", "attempt-a", &targets(&["a"])));
    let release = start_root(&manager, "root", TaskScope::case("case", "group"));
    scope.synchronize_cancelled(&targets(&["a"])).unwrap();
    let shared = scope
        .register_child("shared", &targets(&["a", "b"]))
        .unwrap();
    assert!(!shared.cancel_token().load(Ordering::Acquire));
    assert_eq!(shared.reason(), None);
    assert!(manager.cancel_consumers("root", "attempt-a", &targets(&["a"])));
    assert!(!shared.cancel_token().load(Ordering::Acquire));
    assert!(!manager.cancel_consumers("root", "another-attempt", &targets(&["b"])));
    assert!(manager.cancel_consumers("root", "attempt-a", &targets(&["b"])));
    assert!(shared.cancel_token().load(Ordering::Acquire));
    assert_eq!(shared.reason(), Some(TaskCancellationReason::Consumers));
    let late = scope.register_child("late", &targets(&["a"])).unwrap();
    assert!(late.cancel_token().load(Ordering::Acquire));
    assert_eq!(manager.task_count(), 1);
    drop(shared);
    let reused = scope.register_child("shared", &targets(&["c"])).unwrap();
    assert!(!reused.cancel_token().load(Ordering::Acquire));
    finish_root(&manager, "root", release);
}

#[test]
fn root_group_case_source_and_all_cancellation_signal_children() {
    for action in ["root", "group", "case", "source", "all", "scope"] {
        let manager = TaskManager::new();
        let scope = manager.cancellation_scope("root", "attempt");
        let release = start_root(
            &manager,
            "root",
            TaskScope::data_source("case", "source", "group"),
        );
        let child = scope
            .register_child("input", &targets(&["target"]))
            .unwrap();
        let independent = manager.cancellation_scope("other", "attempt");
        let other_release = start_root(
            &manager,
            "other",
            TaskScope::data_source("other-case", "other-source", "other-group"),
        );
        let other_child = independent
            .register_child("input", &targets(&["target"]))
            .unwrap();
        match action {
            "root" => assert!(manager.cancel("root")),
            "group" => assert!(manager.cancel("group")),
            "case" => {
                manager.retire_case_and_drain("case", Duration::ZERO);
            }
            "source" => {
                manager.retire_source_and_drain("case", "source", Duration::ZERO);
            }
            "all" => manager.cancel_all(),
            "scope" => scope.cancel().unwrap(),
            _ => unreachable!(),
        }
        assert!(child.cancel_token().load(Ordering::Acquire), "{action}");
        assert_eq!(child.reason(), Some(TaskCancellationReason::Parent));
        assert_eq!(
            other_child.cancel_token().load(Ordering::Acquire),
            action == "all"
        );
        let late = scope.register_child("late", &targets(&["target"])).unwrap();
        assert_eq!(late.reason(), Some(TaskCancellationReason::Parent));
        finish_root(&manager, "root", release);
        finish_root(&manager, "other", other_release);
    }
}

#[test]
fn stale_scope_and_old_guard_cannot_modify_a_reused_root_task() {
    let manager = TaskManager::new();
    let old = manager.cancellation_scope("root", "attempt-a");
    let unused_old = manager.cancellation_scope("root", "attempt-a");
    let release = start_root(&manager, "root", TaskScope::case("case", "group"));
    let old_child = old.register_child("input", &targets(&["target"])).unwrap();
    finish_root(&manager, "root", release);
    let current = manager.cancellation_scope("root", "attempt-b");
    let release = start_root(&manager, "root", TaskScope::case("case", "group"));
    assert!(matches!(
        unused_old.cancel(),
        Err(TaskCancellationError::StaleAttempt)
    ));
    assert!(matches!(
        old.register_child("stale", &targets(&["target"])),
        Err(TaskCancellationError::StaleAttempt)
    ));
    assert!(matches!(
        old.cancel(),
        Err(TaskCancellationError::StaleAttempt)
    ));
    assert!(matches!(
        old.synchronize_cancelled(&targets(&["target"])),
        Err(TaskCancellationError::StaleAttempt)
    ));
    let current_child = current
        .register_child("input", &targets(&["target"]))
        .unwrap();
    assert!(!manager.cancel_consumers("root", "attempt-a", &targets(&["target"])));
    drop(old_child);
    assert!(manager.cancel_consumers("root", "attempt-b", &targets(&["target"])));
    assert_eq!(
        current_child.reason(),
        Some(TaskCancellationReason::Consumers)
    );
    finish_root(&manager, "root", release);
}

#[test]
fn duplicate_or_empty_consumer_registration_does_not_replace_a_live_child() {
    let manager = TaskManager::new();
    let scope = manager.cancellation_scope("root", "attempt");
    assert!(matches!(
        scope.register_child("input", &targets(&["target"])),
        Err(TaskCancellationError::ParentUnavailable)
    ));
    let release = start_root(&manager, "root", TaskScope::case("case", "group"));
    let child = scope
        .register_child("input", &targets(&["target"]))
        .unwrap();
    assert!(matches!(
        scope.register_child("input", &targets(&["another"])),
        Err(TaskCancellationError::DuplicateChild(_))
    ));
    assert!(matches!(
        scope.register_child("empty", &BTreeSet::new()),
        Err(TaskCancellationError::EmptyConsumers)
    ));
    manager.cancel_consumers("root", "attempt", &targets(&["target"]));
    assert!(child.cancel_token().load(Ordering::Acquire));
    finish_root(&manager, "root", release);
}

#[test]
fn consumer_cancellation_interrupts_actual_resource_wait_without_releasing_the_resource() {
    let manager = TaskManager::new();
    let scope: TaskCancellationScope = manager.cancellation_scope("root", "attempt");
    let pool = ResourcePool::new(Resources {
        readers: 1,
        ..Default::default()
    });
    let held = pool
        .try_acquire(
            Resources {
                readers: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let (entered, observed) = mpsc::channel();
    let worker_scope = scope.clone();
    manager
        .spawn_scoped(
            "root".into(),
            TaskScope::case("case", "group"),
            Arc::new(AtomicBool::new(false)),
            move || {
                let child = worker_scope
                    .register_child("input", &targets(&["target"]))
                    .unwrap();
                entered.send(()).unwrap();
                let result = pool.acquire_blocking(
                    Resources {
                        readers: 1,
                        ..Default::default()
                    },
                    &child.cancel_token(),
                );
                assert!(matches!(result, Err(ResourceError::Cancelled)));
                Ok(())
            },
        )
        .unwrap();
    observed.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(manager.wait_task("root", Duration::from_millis(75)), None);
    assert!(manager.cancel_consumers("root", "attempt", &targets(&["target"])));
    assert_eq!(
        manager.wait_task("root", Duration::from_secs(2)),
        Some(Ok(()))
    );
    drop(held);
}
