use super::*;

#[test]
fn file_must_have_two_chunks_per_parallel_lane() {
    assert_eq!(chunk_lanes(12 * MIB), 1);
    assert_eq!(chunk_lanes(16 * MIB), 2);
    assert_eq!(chunk_lanes(32 * MIB), 4);
}

#[test]
fn parallel_policy_uses_largest_jointly_affordable_count_and_releases_it() {
    let request = parallel_unit_resources(8 * MIB, 4, 8).unwrap();
    for (limits, expected) in [
        (Resources { cpu: 3, ..request }, Some(3)),
        (Resources { cpu: 8, ..request }, Some(4)),
        (
            Resources {
                cpu: 8,
                handles: 1024,
                ..request
            },
            Some(2),
        ),
        (
            Resources {
                cpu: 8,
                bytes: 128 * MIB,
                ..request
            },
            None,
        ),
    ] {
        let pool = ResourcePool::new(limits);
        let outcome = admit_parallel_unit(&pool, 8 * MIB, 8).unwrap();
        assert_eq!(outcome.as_ref().map(|(lanes, _)| *lanes), expected);
        assert_eq!(pool.snapshot().0.cpu, 0);
        drop(outcome);
        assert_eq!(pool.snapshot().0, Resources::default());
    }
}

#[test]
fn parallel_unit_covers_all_chunks_and_refuses_partial_joint_admission() {
    use source_kernel::resources::{ResourcePool, Resources, MIB};
    let request = parallel_unit_resources(8 * MIB, 2, 4).unwrap();
    assert_eq!(request.bytes, 2 * (8 + 64) * MIB + 16 * MIB + 65536);
    let root = ResourcePool::new(Resources {
        bytes: request.bytes,
        readers: 2,
        handles: 1024,
        cpu: 2,
        ..Default::default()
    });
    let blocker = root
        .try_acquire(
            Resources {
                handles: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(root
        .try_workspace(request, &std::sync::atomic::AtomicBool::new(false))
        .is_err());
    assert_eq!(root.snapshot().0.bytes, 0);
    assert_eq!(root.snapshot().0.readers, 0);
    drop(blocker);
    let unit = root
        .try_workspace(request, &std::sync::atomic::AtomicBool::new(false))
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, request.bytes);
    drop(unit);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn admitted_parallel_reader_buffers_live_until_last_reader_without_holding_cpu_idle() {
    use source_kernel::resources::{ResourcePool, Resources, MIB};
    let root = ResourcePool::new(Resources {
        bytes: 16 * MIB,
        readers: 2,
        handles: 2,
        cpu: 1,
        ..Default::default()
    });
    let owner = std::sync::Arc::new(root.bounded_scope(root.static_limits(), None).unwrap());
    let unit = std::sync::Arc::new(
        owner
            .pool()
            .try_workspace(
                Resources {
                    bytes: 8 * MIB,
                    ..Default::default()
                },
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap(),
    );
    let mut reader = AdmittedParallelReader {
        inner: Box::new(std::io::Cursor::new(vec![0x5a; 64])),
        _unit: unit.clone(),
        _owner: owner.clone(),
    };
    drop(unit);
    drop(owner);
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0x5a; 8]);
    assert_eq!(root.snapshot().0.cpu, 0);
    let cpu = root
        .try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    reader.read_exact(&mut bytes).unwrap();
    drop(cpu);
    reader.seek(std::io::SeekFrom::Start(0)).unwrap();
    assert_eq!(root.snapshot().0.cpu, 0);
    assert_eq!(root.snapshot().0.bytes, 8 * MIB);
    drop(reader);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn partial_open_busy_releases_all_readers_and_evidence_errors_remain_errors() {
    use source_kernel::resources::{ResourcePool, Resources, MIB};
    let root = ResourcePool::new(Resources {
        bytes: 16 * MIB,
        readers: 2,
        handles: 2,
        ..Default::default()
    });
    let owner = std::sync::Arc::new(root.bounded_scope(root.static_limits(), None).unwrap());
    let unit = std::sync::Arc::new(
        owner
            .pool()
            .try_workspace(
                Resources {
                    bytes: 8 * MIB,
                    ..Default::default()
                },
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap(),
    );
    let mut calls = 0;
    let result = collect_parallel_readers(2, || {
        calls += 1;
        if calls == 2 {
            return Err(FileServiceError::Io(
                source_kernel::resources::ResourceError::Busy.into_io(),
            ));
        }
        Ok(Some(Box::new(AdmittedParallelReader {
            inner: Box::new(std::io::Cursor::new(vec![0; 8])),
            _unit: unit.clone(),
            _owner: owner.clone(),
        }) as Box<dyn evidence_core::ReadSeek + Send>))
    })
    .unwrap();
    assert!(result.is_none());
    assert_eq!(std::sync::Arc::strong_count(&unit), 1);
    let result = collect_parallel_readers(2, || Err(FileServiceError::integrity("source changed")));
    assert!(matches!(result, Err(FileServiceError::Integrity(_))));
    drop(unit);
    drop(owner);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn optional_parallel_fallback_never_swallows_cancel_or_deadline() {
    for resource in [
        source_kernel::resources::ResourceError::Cancelled,
        source_kernel::resources::ResourceError::DeadlineExceeded,
    ] {
        let result = collect_parallel_readers(2, || Err(FileServiceError::Io(resource.into_io())));
        assert!(result.is_err());
    }
}

#[test]
fn optional_domain_probe_falls_back_only_for_resource_shortages() {
    use source_kernel::resources::ResourceKind;
    for error in [
        ResourceError::Busy,
        ResourceError::Limit {
            resource: ResourceKind::Handles,
            required: 1,
            limit: 0,
        },
    ] {
        assert!(!supports_parallel_domain(|| Err(error.into_io())).unwrap());
    }
    assert!(supports_parallel_domain(|| Err(ResourceError::Cancelled.into_io())).is_err());
    assert!(supports_parallel_domain(|| Err(ResourceError::DeadlineExceeded.into_io())).is_err());
    assert!(supports_parallel_domain(|| Err(io::ErrorKind::PermissionDenied.into())).is_err());
    assert!(supports_parallel_domain(|| Ok(true)).unwrap());
}
