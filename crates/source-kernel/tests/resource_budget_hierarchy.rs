use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use source_kernel::resources::{
    current_pool, global_pool, ResourceError, ResourceKind, ResourcePool, Resources, GLOBAL_BYTES,
    MIB,
};

const WORKSPACE_BYTES: u64 = 1020 * MIB;

fn fixture_workspace_request() -> Resources {
    Resources {
        bytes: WORKSPACE_BYTES,
        ..Default::default()
    }
}

fn limits() -> Resources {
    Resources {
        bytes: GLOBAL_BYTES,
        metadata: GLOBAL_BYTES,
        readers: 2,
        handles: 4,
        cpu: 2,
        workers: 2,
        catalogs: 2,
        io_domains: 2,
    }
}

fn deadline_after(duration: Duration) -> u64 {
    u64::try_from(
        (SystemTime::now() + duration)
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

#[test]
fn nested_workspace_accounts_every_dimension_and_keeps_borrowed_permits_until_release() {
    let root = ResourcePool::new(limits());
    let run = root.bounded_scope(limits(), None).unwrap();
    let run_pool = run.pool();
    let workspace = run_pool
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let pool = workspace.pool();
    let request = Resources {
        bytes: MIB,
        metadata: MIB,
        readers: 1,
        handles: 1,
        cpu: 1,
        workers: 1,
        catalogs: 1,
        io_domains: 1,
    };
    let permit = pool.try_acquire(request, None).unwrap();
    let charged = Resources {
        bytes: WORKSPACE_BYTES,
        ..request
    };
    assert_eq!(root.snapshot().0, charged);
    assert_eq!(run_pool.snapshot().0, charged);
    assert_eq!(pool.snapshot().0, request);
    drop(workspace);
    assert_eq!(root.snapshot().0, request);
    assert_eq!(run_pool.snapshot().0, request);
    drop(run);
    assert!(!pool.active());
    assert!(matches!(
        pool.try_acquire(Resources::default(), None),
        Err(ResourceError::Busy)
    ));
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
    assert_eq!(run_pool.snapshot().0, Resources::default());
}

#[test]
fn activity_floor_reuses_parser_capacity_and_survives_until_completion_release() {
    for parser_bytes in [384 * MIB, 1024 * MIB] {
        let limits = Resources {
            bytes: parser_bytes,
            ..limits()
        };
        let root = ResourcePool::new(limits);
        let run = root.bounded_scope(limits, None).unwrap();
        let floor = Resources {
            bytes: MIB,
            ..Default::default()
        };
        let activity = run
            .pool()
            .try_workspace(floor, &AtomicBool::new(false))
            .unwrap();
        let pool = activity.pool();
        assert_eq!(root.snapshot().0, floor);
        assert_eq!(pool.snapshot().0, Resources::default());
        let routing = pool.enter();
        let parser = root
            .try_acquire(
                Resources {
                    bytes: parser_bytes,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(root.snapshot().0.bytes, parser_bytes);
        assert_eq!(run.pool().snapshot().0.bytes, parser_bytes);
        drop(parser);
        assert_eq!(root.snapshot().0, floor);
        let retained = pool
            .try_acquire(
                Resources {
                    bytes: 4096,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        drop(routing);
        drop(activity);
        assert!(!pool.active());
        assert_eq!(root.snapshot().0.bytes, 4096);
        drop(retained);
        assert_eq!(root.snapshot().0, Resources::default());
    }
}

#[test]
fn busy_activity_workspace_releases_its_floor_before_parser_readmission() {
    let root = ResourcePool::new(limits());
    let run = root.bounded_scope(limits(), None).unwrap();
    let cancel = AtomicBool::new(false);
    let floor = Resources {
        bytes: MIB,
        ..Default::default()
    };
    let activity = run.pool().try_workspace(floor, &cancel).unwrap();
    let held = root
        .try_acquire(
            Resources {
                bytes: GLOBAL_BYTES - WORKSPACE_BYTES,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let retained = activity
        .pool()
        .try_acquire(
            Resources {
                bytes: MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        activity
            .pool()
            .try_workspace(fixture_workspace_request(), &cancel),
        Err(ResourceError::Busy)
    ));
    drop(retained);
    drop(activity);
    assert_eq!(root.snapshot().0.bytes, GLOBAL_BYTES - WORKSPACE_BYTES);
    assert_eq!(root.snapshot().0.cpu, 0);
    drop(held);
    let activity = run.pool().try_workspace(floor, &cancel).unwrap();
    let native = activity
        .pool()
        .try_workspace(fixture_workspace_request(), &cancel)
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
    drop(native);
    assert_eq!(root.snapshot().0, floor);
    drop(activity);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn preparation_admission_reuses_its_floor_and_rejects_retained_self_contention() {
    let capacity = Resources {
        bytes: 8192,
        ..limits()
    };
    let root = ResourcePool::new(capacity);
    let run = root.bounded_scope(capacity, None).unwrap();
    let cancel = AtomicBool::new(false);
    let preparation = run
        .pool()
        .workspace_for(
            Resources {
                bytes: 4096,
                ..Default::default()
            },
            &cancel,
        )
        .unwrap();
    let parser = preparation
        .pool()
        .try_acquire(
            Resources {
                bytes: 4096,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 4096);
    drop(parser);
    drop(preparation);
    let retained = run
        .pool()
        .try_acquire(
            Resources {
                bytes: 1024,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        run.pool().workspace_for(
            Resources {
                bytes: 8192,
                ..Default::default()
            },
            &cancel,
        ),
        Err(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required: 9216,
            limit: 8192
        })
    ));
    assert_eq!(root.snapshot().0.bytes, 1024);
    assert_eq!(root.snapshot().0.cpu, 0);
    drop(retained);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn sibling_run_admission_obeys_the_shared_parent_in_all_dimensions() {
    let root = ResourcePool::new(limits());
    let first = root.bounded_scope(limits(), None).unwrap();
    let second = root.bounded_scope(limits(), None).unwrap();
    let held = first.pool().try_acquire(limits(), None).unwrap();
    let pool = second.pool();
    for request in [
        Resources {
            bytes: 1,
            ..Default::default()
        },
        Resources {
            metadata: 1,
            ..Default::default()
        },
        Resources {
            readers: 1,
            ..Default::default()
        },
        Resources {
            handles: 1,
            ..Default::default()
        },
        Resources {
            cpu: 1,
            ..Default::default()
        },
        Resources {
            workers: 1,
            ..Default::default()
        },
        Resources {
            catalogs: 1,
            ..Default::default()
        },
        Resources {
            io_domains: 1,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            pool.try_acquire(request, None),
            Err(ResourceError::Busy)
        ));
        assert_eq!(pool.snapshot().0, Resources::default());
    }
    drop(held);
    let permit = pool.try_acquire(limits(), None).unwrap();
    assert_eq!(root.snapshot().0, limits());
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn thread_scope_routes_existing_root_admission_and_restores_nested_scope() {
    let root = ResourcePool::new(limits());
    let run = root
        .bounded_scope(
            Resources {
                bytes: 2 * MIB,
                ..limits()
            },
            None,
        )
        .unwrap();
    let child = run
        .pool()
        .bounded_scope(
            Resources {
                bytes: MIB,
                ..limits()
            },
            None,
        )
        .unwrap();
    let outer = run.pool().enter();
    let first = root
        .try_acquire(
            Resources {
                bytes: MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(run.pool().snapshot().0.bytes, MIB);
    assert_eq!(
        source_kernel::resources::pool_for(None).snapshot().0.bytes,
        MIB
    );
    let inner = child.pool().enter();
    let second = root
        .try_acquire(
            Resources {
                bytes: MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(child.pool().snapshot().0.bytes, MIB);
    assert_eq!(run.pool().snapshot().0.bytes, 2 * MIB);
    drop(inner);
    assert_eq!(current_pool().snapshot().0.bytes, 2 * MIB);
    drop(outer);
    drop(first);
    drop(second);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn waiting_child_cancels_without_leaking_and_can_resume_after_sibling_release() {
    let root = ResourcePool::new(limits());
    let first = root.bounded_scope(limits(), None).unwrap();
    let second = root
        .bounded_scope(limits(), Some(deadline_after(Duration::from_secs(10))))
        .unwrap();
    let request = Resources {
        cpu: 2,
        ..Default::default()
    };
    let held = first.pool().try_acquire(request, None).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let (started, waiting) = mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let pool = second.pool();
        let token = Arc::clone(&cancel);
        let worker = scope.spawn(move || {
            assert!(matches!(
                pool.try_acquire(request, None),
                Err(ResourceError::Busy)
            ));
            started.send(()).unwrap();
            pool.acquire_blocking(request, &token)
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        cancel.store(true, Ordering::Release);
        assert!(matches!(
            worker.join().unwrap(),
            Err(ResourceError::Cancelled)
        ));
    });
    assert_eq!(second.pool().snapshot().0, Resources::default());
    drop(held);
    let next = second
        .pool()
        .acquire_blocking(request, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(root.snapshot().0.cpu, 2);
    drop(next);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn sibling_run_workspaces_wait_without_cpu_and_cancel_or_resume_when_capacity_returns() {
    let root = ResourcePool::new(limits());
    let first = root.bounded_scope(limits(), None).unwrap();
    let second = root.bounded_scope(limits(), None).unwrap();
    let first_workspace = first
        .pool()
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let (started, waiting) = mpsc::sync_channel(1);
    let (finished, result) = mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let pool = second.pool();
        let token = Arc::clone(&cancel);
        let worker = scope.spawn(move || {
            started.send(()).unwrap();
            finished
                .send(pool.workspace_for(fixture_workspace_request(), &token))
                .unwrap();
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            result.recv_timeout(Duration::from_millis(75)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
        assert_eq!(root.snapshot().0.cpu, 0);
        assert_eq!(second.pool().snapshot().0, Resources::default());
        cancel.store(true, Ordering::Release);
        assert!(matches!(
            result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err(ResourceError::Cancelled)
        ));
        worker.join().unwrap();
    });
    assert_eq!(second.pool().snapshot().0, Resources::default());
    let (started, waiting) = mpsc::sync_channel(1);
    let (finished, result) = mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let pool = second.pool();
        let worker = scope.spawn(move || {
            started.send(()).unwrap();
            finished
                .send(pool.workspace_for(fixture_workspace_request(), &AtomicBool::new(false)))
                .unwrap();
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            result.recv_timeout(Duration::from_millis(75)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        assert_eq!(root.snapshot().0.cpu, 0);
        drop(first_workspace);
        let second_workspace = result
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
        assert_eq!(root.snapshot().0.cpu, 0);
        drop(second_workspace);
    });
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn configured_and_process_memory_caps_are_explicit_upper_bounds() {
    let root = ResourcePool::new(limits());
    let run = root
        .bounded_scope(
            Resources {
                bytes: MIB,
                ..limits()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        run.pool().try_acquire(
            Resources {
                bytes: MIB + 1,
                ..Default::default()
            },
            None
        ),
        Err(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required,
            limit: MIB,
        }) if required == MIB + 1
    ));
    let process_limit = global_pool().static_limits().bytes;
    assert!(global_pool().limits().bytes <= process_limit);
    assert!(matches!(
        global_pool().try_acquire(
            Resources {
                bytes: process_limit + 1,
                ..Default::default()
            },
            None
        ),
        Err(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required,
            limit,
        }) if required == process_limit + 1 && limit == process_limit
    ));
}

#[test]
fn every_dimension_reports_the_actual_request_and_limit_through_io() {
    let root = ResourcePool::new(limits());
    let run = root.bounded_scope(limits(), None).unwrap();
    for (resource, request, expected_limit) in [
        (
            ResourceKind::Bytes,
            Resources {
                bytes: GLOBAL_BYTES + 1,
                ..Default::default()
            },
            GLOBAL_BYTES,
        ),
        (
            ResourceKind::Metadata,
            Resources {
                metadata: GLOBAL_BYTES + 1,
                ..Default::default()
            },
            GLOBAL_BYTES,
        ),
        (
            ResourceKind::Readers,
            Resources {
                readers: 3,
                ..Default::default()
            },
            2,
        ),
        (
            ResourceKind::Handles,
            Resources {
                handles: 5,
                ..Default::default()
            },
            4,
        ),
        (
            ResourceKind::Workers,
            Resources {
                workers: 3,
                ..Default::default()
            },
            2,
        ),
        (
            ResourceKind::Cpu,
            Resources {
                cpu: 3,
                ..Default::default()
            },
            2,
        ),
        (
            ResourceKind::Catalogs,
            Resources {
                catalogs: 3,
                ..Default::default()
            },
            2,
        ),
        (
            ResourceKind::IoDomains,
            Resources {
                io_domains: 3,
                ..Default::default()
            },
            2,
        ),
    ] {
        let error = match run.pool().try_acquire(request, None) {
            Err(error) => error.into_io(),
            Ok(_) => panic!("the actual dimension exceeds the run budget"),
        };
        assert_eq!(error.kind(), std::io::ErrorKind::OutOfMemory);
        assert!(matches!(
            error.get_ref().unwrap().downcast_ref::<ResourceError>(),
            Some(ResourceError::Limit {
                resource: actual_resource,
                required,
                limit,
            }) if *actual_resource == resource
                && *required == expected_limit + 1
                && *limit == expected_limit
        ));
        let typed = ResourceError::find(&error).unwrap();
        let command = transport::CommandError::from_typed_service_error(*typed);
        assert_eq!(command.code, "RESOURCE_LIMIT");
        assert_eq!(
            serde_json::to_value(&command).unwrap()["details"],
            serde_json::json!({
                "kind": "resource_limit",
                "resource": resource,
                "required": (expected_limit + 1).to_string(),
                "limit": expected_limit.to_string(),
            })
        );
        assert_eq!(root.snapshot().0, Resources::default());
        assert_eq!(run.pool().snapshot().0, Resources::default());
    }
    for (required, limit) in [
        (9_007_199_254_740_993, 9_007_199_254_740_992),
        (u64::MAX, 9_007_199_254_740_993),
    ] {
        let pool = ResourcePool::new(Resources {
            bytes: limit,
            ..Default::default()
        });
        let error = match pool.try_acquire(
            Resources {
                bytes: required,
                ..Default::default()
            },
            None,
        ) {
            Err(error) => error.into_io(),
            Ok(_) => panic!("the actual byte request exceeds the budget"),
        };
        let typed = ResourceError::find(&error).unwrap();
        let command = transport::CommandError::from_typed_service_error(*typed);
        let wire = serde_json::to_value(&command).unwrap();
        assert_eq!(wire["code"], "RESOURCE_LIMIT");
        assert_eq!(
            wire["details"],
            serde_json::json!({
                "kind": "resource_limit",
                "resource": "bytes",
                "required": required.to_string(),
                "limit": limit.to_string(),
            })
        );
        let restored: transport::CommandError =
            serde_json::from_str(&serde_json::to_string(&command).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(restored).unwrap(), wire);
        let failure = domain::structure::TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required,
            limit,
        };
        failure.validate().unwrap();
        let domain_wire = serde_json::to_value(failure).unwrap();
        assert_eq!(domain_wire["required"].as_u64(), Some(required));
        assert_eq!(domain_wire["limit"].as_u64(), Some(limit));
        assert_eq!(pool.snapshot().0, Resources::default());
    }
}

#[test]
fn routed_cpu_wait_inherits_run_deadline_and_never_changes_cancellation() {
    let root = ResourcePool::new(limits());
    let request = Resources {
        cpu: 2,
        ..Default::default()
    };
    let held = root.try_acquire(request, None).unwrap();
    let deadline = deadline_after(Duration::from_millis(150));
    let run = root.bounded_scope(limits(), Some(deadline)).unwrap();
    let child = run
        .pool()
        .bounded_scope(limits(), Some(deadline + 60_000))
        .unwrap();
    let routing = child.pool().enter();
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    assert!(matches!(
        root.acquire_blocking(request, &cancel),
        Err(ResourceError::DeadlineExceeded)
    ));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!cancel.load(Ordering::Acquire));
    assert_eq!(child.pool().snapshot().0, Resources::default());
    assert_eq!(run.pool().snapshot().0, Resources::default());
    assert_eq!(root.snapshot().0, request);
    drop(held);
    assert!(matches!(
        root.acquire_blocking(request, &cancel),
        Err(ResourceError::DeadlineExceeded)
    ));
    drop(routing);
    let permit = root.acquire_blocking(request, &cancel).unwrap();
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
    let timeout = ResourceError::DeadlineExceeded.into_io();
    assert_eq!(timeout.kind(), std::io::ErrorKind::TimedOut);
    assert!(matches!(
        ResourceError::find(&timeout),
        Some(ResourceError::DeadlineExceeded)
    ));
    let command =
        transport::CommandError::from_typed_service_error(*ResourceError::find(&timeout).unwrap());
    assert_eq!(command.category, "timeout");
    assert_eq!(command.code, "TIMEOUT");
}

#[test]
fn waiting_native_workspace_expires_without_parent_reservations_or_cpu() {
    let root = ResourcePool::new(limits());
    let held = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let run = root
        .bounded_scope(limits(), Some(deadline_after(Duration::from_millis(150))))
        .unwrap();
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        run.pool()
            .workspace_for(fixture_workspace_request(), &cancel),
        Err(ResourceError::DeadlineExceeded)
    ));
    assert!(!cancel.load(Ordering::Acquire));
    assert_eq!(run.pool().snapshot().0, Resources::default());
    assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
    assert_eq!(root.snapshot().0.cpu, 0);
    drop(held);
    assert_eq!(root.snapshot().0, Resources::default());
    let fresh = root.bounded_scope(limits(), None).unwrap();
    let workspace = fresh
        .pool()
        .workspace_for(fixture_workspace_request(), &cancel)
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
    drop(workspace);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn earlier_child_deadline_is_inherited_without_expiring_the_parent() {
    let root = ResourcePool::new(limits());
    let request = Resources {
        cpu: 2,
        ..Default::default()
    };
    let held = root.try_acquire(request, None).unwrap();
    let run = root
        .bounded_scope(limits(), Some(deadline_after(Duration::from_secs(10))))
        .unwrap();
    let child = run
        .pool()
        .bounded_scope(limits(), Some(deadline_after(Duration::from_millis(150))))
        .unwrap();
    let descendant = child.pool().bounded_scope(limits(), None).unwrap();
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        descendant.pool().acquire_blocking(request, &cancel),
        Err(ResourceError::DeadlineExceeded)
    ));
    assert!(!cancel.load(Ordering::Acquire));
    assert_eq!(descendant.pool().snapshot().0, Resources::default());
    assert_eq!(child.pool().snapshot().0, Resources::default());
    assert_eq!(run.pool().snapshot().0, Resources::default());
    drop(held);
    let permit = run.pool().acquire_blocking(request, &cancel).unwrap();
    assert_eq!(root.snapshot().0, request);
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn waiting_child_with_deadline_resumes_when_the_real_resource_is_released() {
    let root = ResourcePool::new(limits());
    let request = Resources {
        cpu: 2,
        ..Default::default()
    };
    let held = root.try_acquire(request, None).unwrap();
    let run = root
        .bounded_scope(limits(), Some(deadline_after(Duration::from_secs(10))))
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let (started, waiting) = mpsc::sync_channel(1);
    let (finished, result) = mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let pool = run.pool();
        let token = Arc::clone(&cancel);
        let worker = scope.spawn(move || {
            started.send(()).unwrap();
            finished
                .send(pool.acquire_blocking(request, &token))
                .unwrap();
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            result.recv_timeout(Duration::from_millis(25)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        assert_eq!(run.pool().snapshot().0, Resources::default());
        drop(held);
        let permit = result
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert_eq!(root.snapshot().0, request);
        assert_eq!(run.pool().snapshot().0, request);
        drop(permit);
    });
    assert!(!cancel.load(Ordering::Acquire));
    assert_eq!(run.pool().snapshot().0, Resources::default());
    assert_eq!(root.snapshot().0, Resources::default());
}
