use app_services::import_scheduler::{
    resolve_analysis_worker_count_for_memory, ImportAdmission, ImportAdmissionError,
    ImportAdmissionRequest, ImportSchedulingPolicy, ImportWorkload,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[test]
fn ordinary_and_cluster_policies_share_the_same_cpu_cap() {
    let ordinary = ImportSchedulingPolicy::for_workload(ImportWorkload::SingleSource, None, None);
    let cluster = ImportSchedulingPolicy::for_workload(
        ImportWorkload::LinuxEvidenceSet { member_count: 6 },
        None,
        None,
    );

    assert_eq!(
        ordinary.cpu_budget,
        app_services::import_scheduler::default_cpu_budget()
    );
    assert!(ordinary.import_workers <= ordinary.cpu_budget);
    assert!(ordinary.analysis_workers <= ordinary.cpu_budget);
    assert!(cluster.source_concurrency <= 2);
    assert!(cluster.import_workers <= cluster.cpu_budget);
    assert!(cluster.analysis_workers <= cluster.cpu_budget);
    assert!(
        cluster.admission_request().cpu_weight * cluster.source_concurrency <= cluster.cpu_budget
    );
}

#[test]
fn cluster_policy_uses_the_shared_workspace_capacity() {
    let policy = ImportSchedulingPolicy::for_linux_evidence_set(4, 1, 1, 6);

    assert_eq!(policy.source_concurrency, 1);
    assert_eq!(policy.source_worker_count(100), 1);
    assert_eq!(policy.source_worker_count(0), 0);
    assert_eq!(policy.import_workers, 1);
    assert_eq!(policy.analysis_workers, 1);
    assert_eq!(policy.memory_reservation_mb, 1020);
}

#[test]
fn cluster_policy_uses_available_cpu_with_six_cpu_budget() {
    let policy = ImportSchedulingPolicy::for_linux_evidence_set(6, 99, 99, 6);

    assert_eq!(policy.import_workers, 6);
    assert_eq!(policy.analysis_workers, 6);
    assert_eq!(policy.source_concurrency, 1);
    assert_eq!(policy.admission_request().cpu_weight, 6);
    assert_eq!(
        policy.admission_request().cpu_weight * policy.source_concurrency,
        6
    );
    assert_eq!(policy.memory_reservation_mb, 1020);
}

#[test]
fn cluster_policy_respects_a_small_cpu_budget() {
    let policy = ImportSchedulingPolicy::for_linux_evidence_set(1, 6, 6, 6);

    assert_eq!(policy.import_workers, 1);
    assert_eq!(policy.analysis_workers, 1);
    assert_eq!(policy.source_concurrency, 1);
    assert!(policy.admission_request().cpu_weight * policy.source_concurrency <= policy.cpu_budget);
}

#[test]
fn analysis_worker_budget_reduces_with_remaining_memory_headroom() {
    let cpu_bound = app_services::import_scheduler::default_cpu_budget().min(6);
    assert_eq!(
        resolve_analysis_worker_count_for_memory(Some(6), 0, 1536),
        cpu_bound
    );
    assert_eq!(
        resolve_analysis_worker_count_for_memory(Some(6), 384, 1536),
        cpu_bound
    );
    assert_eq!(
        resolve_analysis_worker_count_for_memory(Some(6), 768, 1536),
        cpu_bound.min(4)
    );
    assert_eq!(
        resolve_analysis_worker_count_for_memory(Some(6), 1152, 1536),
        cpu_bound.min(2)
    );
    assert_eq!(
        resolve_analysis_worker_count_for_memory(Some(6), 1344, 1536),
        1
    );
    assert_eq!(
        resolve_analysis_worker_count_for_memory(Some(6), 2048, 1536),
        1
    );
}

#[test]
fn admission_bounds_active_weight_and_releases_permits() {
    let admission = ImportAdmission::new(4);
    let active = Arc::new(AtomicUsize::new(0));
    let maximum = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();

    for _ in 0..4 {
        let admission = admission.clone();
        let active = Arc::clone(&active);
        let maximum = Arc::clone(&maximum);
        handles.push(thread::spawn(move || {
            let cancel = AtomicBool::new(false);
            let _permit = admission
                .acquire(ImportAdmissionRequest { cpu_weight: 2 }, &cancel)
                .expect("admission should eventually succeed");
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            maximum.fetch_max(now, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(20));
            active.fetch_sub(1, Ordering::SeqCst);
        }));
    }

    for handle in handles {
        handle.join().expect("admission worker should not panic");
    }
    assert!(maximum.load(Ordering::SeqCst) <= 2);
    assert_eq!(admission.snapshot().cpu_in_use, 0);
    assert_eq!(admission.snapshot().active_sources, 0);
    assert_eq!(admission.snapshot().peak_active_sources, 2);
    assert_eq!(admission.snapshot().peak_cpu_in_use, 4);
}

#[test]
fn admission_wait_is_cancelable() {
    let admission = ImportAdmission::new(1);
    let cancel = AtomicBool::new(false);
    let first = admission
        .acquire(ImportAdmissionRequest { cpu_weight: 1 }, &cancel)
        .expect("first permit should be admitted");
    let waiting_cancel = Arc::new(AtomicBool::new(false));
    let waiting_cancel_for_thread = Arc::clone(&waiting_cancel);
    let admission_for_thread = admission.clone();
    let waiter = thread::spawn(move || {
        admission_for_thread.acquire(
            ImportAdmissionRequest { cpu_weight: 1 },
            &waiting_cancel_for_thread,
        )
    });
    thread::sleep(Duration::from_millis(20));
    waiting_cancel.store(true, Ordering::Release);
    assert!(waiter.join().expect("waiter should not panic").is_err());
    drop(first);
}

#[test]
fn admission_wait_has_a_bounded_timeout() {
    let admission = ImportAdmission::new(1);
    let cancel = AtomicBool::new(false);
    let request = ImportAdmissionRequest { cpu_weight: 1 };
    let first = admission
        .acquire(request, &cancel)
        .expect("first permit should be admitted");

    let Err(error) = admission.acquire_with_timeout(request, &cancel, Duration::from_millis(20))
    else {
        panic!("a saturated scheduler must not admit the second request");
    };

    assert_eq!(error, ImportAdmissionError::TimedOut);
    drop(first);
    let snapshot = admission.snapshot();
    assert_eq!(snapshot.active_sources, 0);
    assert_eq!(snapshot.cpu_in_use, 0);
}

#[test]
fn cancelling_multiple_waiters_drains_without_leaking_capacity() {
    let admission = ImportAdmission::new(1);
    let owner_cancel = AtomicBool::new(false);
    let owner = admission
        .acquire(ImportAdmissionRequest { cpu_weight: 1 }, &owner_cancel)
        .expect("owner permit");
    let cancel = Arc::new(AtomicBool::new(false));
    let waiters = (0..3)
        .map(|_| {
            let admission = admission.clone();
            let cancel = Arc::clone(&cancel);
            thread::spawn(move || {
                admission.acquire(ImportAdmissionRequest { cpu_weight: 1 }, &cancel)
            })
        })
        .collect::<Vec<_>>();

    thread::sleep(Duration::from_millis(20));
    cancel.store(true, Ordering::Release);
    for waiter in waiters {
        assert!(waiter.join().expect("waiter should not panic").is_err());
    }
    drop(owner);
    let snapshot = admission.snapshot();
    assert_eq!(snapshot.active_sources, 0);
    assert_eq!(snapshot.cpu_in_use, 0);
}

#[test]
fn permit_releases_capacity_during_panic_unwind() {
    let admission = ImportAdmission::new(1);
    let admission_for_thread = admission.clone();
    let worker = thread::spawn(move || {
        let cancel = AtomicBool::new(false);
        let _permit = admission_for_thread
            .acquire(ImportAdmissionRequest { cpu_weight: 1 }, &cancel)
            .expect("permit before panic");
        panic!("synthetic worker failure");
    });

    assert!(worker.join().is_err());
    let snapshot = admission.snapshot();
    assert_eq!(snapshot.active_sources, 0);
    assert_eq!(snapshot.cpu_in_use, 0);
}

#[test]
fn defaults_use_available_cpu_while_explicit_limits_remain_bounded() {
    use app_services::import_scheduler::resolve_import_worker_count;
    let capacity = app_services::import_scheduler::default_cpu_budget();
    assert_eq!(resolve_import_worker_count(None), capacity);
    for requested in [1, 2, 4] {
        assert_eq!(
            resolve_import_worker_count(Some(requested)),
            capacity.min(requested)
        );
    }
}
