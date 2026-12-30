use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use domain::{
    structure::{
        AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, ReadPriority, ResourceKind,
        SourceCaptureRef, SourceRevisionRef,
    },
    CaseId,
};
use sha2::{Digest, Sha256};
use source_kernel::{
    resources::{ResourceError, ResourcePool, Resources},
    source_runtime::{
        global_leaf_admission, ConsumerTarget, GoalId, HostIoDomainId, LeafAdmission,
        LeafAdmissionError, LeafAdmissionLimits, LeafConsumer, LeafIoPermit, LeafRangeDemand,
        LeafReadIdentity, LeafReadKey, LeafScheduleError, SchedulerLimits,
    },
};

const UNIT: u64 = 4096;
const WAIT: Duration = Duration::from_secs(5);

struct Fixture {
    _root: tempfile::TempDir,
    path: PathBuf,
    bytes: Vec<u8>,
    key: LeafReadKey,
}

impl Fixture {
    fn new() -> Self {
        let parent =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/leaf-admission-tests");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let path = root.path().join("source.raw");
        let bytes = (0..UNIT * 8)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        std::fs::write(&path, &bytes).unwrap();
        let source = SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: 1,
        };
        let key = LeafReadKey::new(LeafReadIdentity {
            case_id: CaseId("case".into()),
            backing: BackingVersionRef::new(
                SourceCaptureRef::new(source.clone(), AcquisitionId("capture".into())).unwrap(),
                path.to_string_lossy().into_owned(),
                Some(hex::encode(Sha256::digest(&bytes))),
                "fixed-file-v1".into(),
            )
            .unwrap(),
            source_revision: source,
            file_version: Some("file-v1".into()),
            space: AddressSpace::PhysicalByte,
            transform_identity: "identity".into(),
            verification_unit: "raw-range-v1".into(),
            version_witness_sha256: "b".repeat(64),
            policy_version: "leaf-admission-v1".into(),
        })
        .unwrap();
        Self {
            _root: root,
            path,
            bytes,
            key,
        }
    }

    fn acquire<'cancel>(
        &self,
        admission: &LeafAdmission,
        index: u64,
        name: &str,
        cancel: &'cancel AtomicBool,
    ) -> Result<LeafIoPermit<'cancel>, LeafAdmissionError> {
        admission.acquire(
            self.key.clone(),
            range(index),
            consumer(name),
            HostIoDomainId::unknown(),
            cancel,
            Some(deadline(4000)),
            resources(),
            || Ok(()),
        )
    }

    fn acquire_domain<'cancel>(
        &self,
        admission: &LeafAdmission,
        index: u64,
        domain: HostIoDomainId,
        cancel: &'cancel AtomicBool,
    ) -> Result<LeafIoPermit<'cancel>, LeafAdmissionError> {
        admission.acquire(
            self.key.clone(),
            range(index),
            consumer(&format!("known-{index}")),
            domain,
            cancel,
            Some(deadline(4000)),
            resources(),
            || Ok(()),
        )
    }
}

fn resources() -> Resources {
    Resources {
        bytes: UNIT,
        readers: 1,
        handles: 1,
        workers: 1,
        cpu: 1,
        metadata: 32,
        catalogs: 1,
        io_domains: 1,
    }
}

fn pool(slots: u64) -> ResourcePool {
    let request = resources();
    ResourcePool::new(Resources {
        bytes: request.bytes * slots,
        readers: slots,
        handles: slots,
        workers: slots,
        cpu: slots,
        metadata: request.metadata * slots,
        catalogs: slots,
        io_domains: slots,
    })
}

fn admission(pool: ResourcePool, known_limit: usize) -> LeafAdmission {
    LeafAdmission::new(
        pool,
        LeafAdmissionLimits {
            scheduler: SchedulerLimits {
                max_domains: 8,
                max_work_items: 32,
                max_consumers: 64,
                max_poll_steps: 64,
            },
            max_waiters: 64,
            known_domain_inflight: known_limit,
            wait_interval: Duration::from_millis(5),
        },
    )
    .unwrap()
}

fn consumer(name: &str) -> LeafConsumer {
    LeafConsumer {
        target: ConsumerTarget::new(GoalId::new("goal").unwrap(), name, "file-output").unwrap(),
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
    }
}

fn range(index: u64) -> ByteRange {
    ByteRange::new(index * UNIT, UNIT).unwrap()
}

fn wait_until(predicate: impl Fn() -> bool) {
    let started = Instant::now();
    while !predicate() {
        assert!(started.elapsed() < WAIT, "bounded wait exceeded");
        thread::sleep(Duration::from_millis(1));
    }
}

fn deadline(after: u64) -> u64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    u64::try_from(millis).unwrap() + after
}

fn read_range(path: &std::path::Path, requested: ByteRange) -> Vec<u8> {
    let mut reader = File::open(path).unwrap();
    reader.seek(SeekFrom::Start(requested.start())).unwrap();
    let mut bytes = vec![0; usize::try_from(requested.length()).unwrap()];
    reader.read_exact(&mut bytes).unwrap();
    bytes
}

#[test]
fn global_admission_has_one_shared_instance_and_real_vector_is_released() {
    assert!(std::ptr::eq(
        global_leaf_admission(),
        global_leaf_admission()
    ));
    let fixture = Fixture::new();
    let pool = pool(2);
    let admission = admission(pool.clone(), 2);
    let cancel = AtomicBool::new(false);
    let mut permit = fixture.acquire(&admission, 0, "one", &cancel).unwrap();
    assert_eq!(pool.snapshot().0, resources());
    assert_eq!(permit.key(), &fixture.key);
    assert_eq!(permit.domain(), &HostIoDomainId::unknown());
    assert_eq!(permit.consumer_target(), &consumer("one").target);
    permit.check_active().unwrap();
    let bytes = read_range(&fixture.path, permit.range());
    permit.record_service_bytes(bytes.len() as u64).unwrap();
    assert_eq!(permit.recorded_service_bytes(), UNIT);
    permit.finish(UNIT).unwrap();
    assert_eq!(bytes, fixture.bytes[..UNIT as usize]);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(
        admission.snapshot().completed_service_bytes,
        u128::from(UNIT)
    );
    assert_eq!(admission.snapshot().callers, 0);
}

#[test]
fn unknown_domain_serializes_real_reads_and_requeues_identical_external_consumers() {
    let fixture = Fixture::new();
    let admission = admission(pool(3), 2);
    let cancel = AtomicBool::new(false);
    let first = fixture.acquire(&admission, 0, "same", &cancel).unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        for index in 0..2 {
            let sender = sender.clone();
            let fixture = &fixture;
            let admission = &admission;
            scope.spawn(move || {
                let cancel = AtomicBool::new(false);
                let permit = fixture.acquire(admission, index, "same", &cancel).unwrap();
                let bytes = read_range(&fixture.path, permit.range());
                permit.finish(bytes.len() as u64).unwrap();
                sender.send((index, bytes)).unwrap();
            });
        }
        wait_until(|| admission.snapshot().callers == 3);
        assert_eq!(admission.snapshot().active, 1);
        assert!(receiver.try_recv().is_err());
        let bytes = read_range(&fixture.path, range(0));
        first.finish(bytes.len() as u64).unwrap();
        for _ in 0..2 {
            let (index, bytes) = receiver.recv_timeout(WAIT).unwrap();
            assert_eq!(
                bytes,
                fixture.bytes[(index * UNIT) as usize..((index + 1) * UNIT) as usize]
            );
        }
    });
    assert_eq!(admission.snapshot().callers, 0);
}

#[test]
fn cancelling_one_waiter_keeps_the_other_identical_leaf_subscription() {
    let fixture = Fixture::new();
    let admission = admission(pool(2), 2);
    let blocker_cancel = AtomicBool::new(false);
    let blocker = fixture
        .acquire(&admission, 1, "blocker", &blocker_cancel)
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        for index in 0..2 {
            let sender = sender.clone();
            let admission = &admission;
            let fixture = &fixture;
            let cancelled = if index == 0 {
                cancel.clone()
            } else {
                Arc::new(AtomicBool::new(false))
            };
            scope.spawn(move || {
                let result = fixture
                    .acquire(admission, 0, "same", &cancelled)
                    .map(|permit| {
                        let bytes = read_range(&fixture.path, permit.range());
                        permit.finish(bytes.len() as u64).unwrap();
                        bytes
                    });
                sender.send((index, result)).unwrap();
            });
        }
        wait_until(|| admission.snapshot().callers == 3);
        cancel.store(true, Ordering::Release);
        let (index, result) = receiver.recv_timeout(WAIT).unwrap();
        assert_eq!(index, 0);
        assert!(matches!(result, Err(LeafAdmissionError::Cancelled)));
        assert_eq!(admission.snapshot().callers, 2);
        drop(blocker);
        let (index, result) = receiver.recv_timeout(WAIT).unwrap();
        assert_eq!(index, 1);
        assert_eq!(result.unwrap(), fixture.bytes[..UNIT as usize]);
    });
    assert_eq!(admission.snapshot().callers, 0);
}

#[test]
fn resource_busy_refunds_then_admits_after_actual_pool_release() {
    let fixture = Fixture::new();
    let pool = pool(1);
    let held = pool.try_acquire(resources(), None).unwrap();
    let admission = admission(pool.clone(), 1);
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            let cancel = AtomicBool::new(false);
            let permit = fixture.acquire(&admission, 0, "waiting", &cancel).unwrap();
            let bytes = read_range(&fixture.path, permit.range());
            permit.finish(bytes.len() as u64).unwrap();
            sender.send(bytes).unwrap();
        });
        wait_until(|| admission.snapshot().resource_busy_requeues > 0);
        assert_eq!(admission.snapshot().active, 0);
        assert!(receiver.try_recv().is_err());
        drop(held);
        assert_eq!(
            receiver.recv_timeout(WAIT).unwrap(),
            fixture.bytes[..UNIT as usize]
        );
    });
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(admission.snapshot().callers, 0);
}

#[test]
fn resource_wait_rechecks_consumer_control_without_holding_the_scheduler_lock() {
    let fixture = Fixture::new();
    let pool = pool(1);
    let held = pool.try_acquire(resources(), None).unwrap();
    let admission = admission(pool.clone(), 1);
    let consumer_cancel = AtomicBool::new(false);
    let shared_cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let worker = scope.spawn(|| {
            admission.acquire(
                fixture.key.clone(),
                range(0),
                consumer("cancel-during-admission"),
                HostIoDomainId::unknown(),
                &shared_cancel,
                Some(deadline(4000)),
                resources(),
                || {
                    assert_eq!(admission.snapshot().active, 0);
                    if consumer_cancel.load(Ordering::Acquire) {
                        Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
                    } else {
                        Ok(())
                    }
                },
            )
        });
        wait_until(|| admission.snapshot().resource_busy_requeues > 0);
        consumer_cancel.store(true, Ordering::Release);
        assert!(matches!(
            worker.join().unwrap(),
            Err(LeafAdmissionError::Control(error))
                if error.kind() == std::io::ErrorKind::Interrupted
        ));
    });
    assert!(!shared_cancel.load(Ordering::Acquire));
    assert_eq!(admission.snapshot().callers, 0);
    assert_eq!(pool.snapshot().0, resources());
    drop(held);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn deadlines_remove_queued_and_resource_waiting_consumers_without_leaking_tickets() {
    let fixture = Fixture::new();
    let pool = pool(1);
    let admission = admission(pool.clone(), 1);
    let cancel = AtomicBool::new(false);
    let blocker = fixture.acquire(&admission, 0, "owner", &cancel).unwrap();
    let mut queued = consumer("queued");
    queued.deadline_unix_ms = Some(deadline(25));
    assert!(matches!(
        admission.acquire(
            fixture.key.clone(),
            range(1),
            queued,
            HostIoDomainId::unknown(),
            &cancel,
            Some(deadline(1000)),
            resources(),
            || Ok(()),
        ),
        Err(LeafAdmissionError::DeadlineExceeded)
    ));
    assert_eq!(admission.snapshot().callers, 1);
    drop(blocker);
    let held = pool.try_acquire(resources(), None).unwrap();
    assert!(matches!(
        admission.acquire(
            fixture.key.clone(),
            range(0),
            consumer("busy"),
            HostIoDomainId::unknown(),
            &cancel,
            Some(deadline(25)),
            resources(),
            || Ok(()),
        ),
        Err(LeafAdmissionError::DeadlineExceeded)
    ));
    assert_eq!(admission.snapshot().callers, 0);
    assert_eq!(admission.snapshot().selected, 0);
    drop(held);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn known_domain_has_an_explicit_bound_and_other_domains_can_progress() {
    let fixture = Fixture::new();
    let admission = admission(pool(4), 2);
    let cancel = AtomicBool::new(false);
    let domain = HostIoDomainId::known("host-device").unwrap();
    let first = fixture
        .acquire_domain(&admission, 0, domain.clone(), &cancel)
        .unwrap();
    let second = fixture
        .acquire_domain(&admission, 1, domain.clone(), &cancel)
        .unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            let permit = fixture
                .acquire_domain(&admission, 2, domain.clone(), &cancel)
                .unwrap();
            let bytes = read_range(&fixture.path, permit.range());
            permit.finish(bytes.len() as u64).unwrap();
            sender.send(bytes).unwrap();
        });
        wait_until(|| admission.snapshot().callers == 3);
        assert_eq!(admission.snapshot().active, 2);
        assert!(receiver.try_recv().is_err());
        let other_domain = HostIoDomainId::known("independent-device").unwrap();
        let other = fixture
            .acquire_domain(&admission, 3, other_domain, &cancel)
            .unwrap();
        let bytes = read_range(&fixture.path, other.range());
        other.finish(bytes.len() as u64).unwrap();
        drop(first);
        assert_eq!(
            receiver.recv_timeout(WAIT).unwrap(),
            fixture.bytes[(UNIT * 2) as usize..(UNIT * 3) as usize]
        );
    });
    drop(second);
    assert_eq!(admission.snapshot().active, 0);
}

#[test]
fn drop_after_real_partial_read_and_cancellation_settles_recorded_service() {
    let fixture = Fixture::new();
    let pool = pool(1);
    let admission = admission(pool.clone(), 1);
    let cancel = AtomicBool::new(false);
    let mut permit = fixture.acquire(&admission, 0, "partial", &cancel).unwrap();
    let mut file = File::open(&fixture.path).unwrap();
    let mut bytes = [0; 137];
    file.read_exact(&mut bytes).unwrap();
    permit.record_service_bytes(bytes.len() as u64).unwrap();
    cancel.store(true, Ordering::Release);
    assert!(matches!(
        permit.check_active(),
        Err(LeafAdmissionError::Cancelled)
    ));
    drop(file);
    drop(permit);
    assert_eq!(bytes, fixture.bytes[..137]);
    assert_eq!(admission.snapshot().completed_service_bytes, 137);
    assert_eq!(admission.snapshot().callers, 0);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn invalid_vectors_and_pre_cancelled_calls_do_not_enter_the_queue() {
    let fixture = Fixture::new();
    let pool = pool(1);
    let admission = admission(pool.clone(), 1);
    let cancel = AtomicBool::new(true);
    assert!(matches!(
        fixture.acquire(&admission, 0, "cancelled", &cancel),
        Err(LeafAdmissionError::Cancelled)
    ));
    cancel.store(false, Ordering::Release);
    let oversized = Resources {
        handles: 2,
        ..resources()
    };
    let result = admission.acquire(
        fixture.key.clone(),
        range(0),
        consumer("limit"),
        HostIoDomainId::unknown(),
        &cancel,
        None,
        oversized,
        || Ok(()),
    );
    assert!(matches!(result, Err(LeafAdmissionError::Resource(error))
    if matches!(*error, ResourceError::Limit {
        resource: ResourceKind::Handles,
        required: 2,
        limit: 1,
    })));
    assert_eq!(admission.snapshot().callers, 0);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn plan_demands_decomposes_overlaps_and_enforces_scheduler_budget() {
    let fixture = Fixture::new();
    let pool = ResourcePool::new(Resources {
        cpu: 1,
        io_domains: 1,
        ..Default::default()
    });
    let limited = LeafAdmission::new(
        pool,
        LeafAdmissionLimits {
            scheduler: SchedulerLimits {
                max_domains: 1,
                max_work_items: 3,
                max_consumers: 2,
                max_poll_steps: 8,
            },
            max_waiters: 2,
            known_domain_inflight: 1,
            wait_interval: Duration::from_millis(5),
        },
    )
    .unwrap();
    let a = LeafRangeDemand {
        key: fixture.key.clone(),
        range: ByteRange::new(0, 8).unwrap(),
        consumer: consumer("A"),
    };
    let b = LeafRangeDemand {
        key: fixture.key.clone(),
        range: ByteRange::new(4, 8).unwrap(),
        consumer: consumer("B"),
    };
    let swept = limited.plan_demands(&[a.clone(), b.clone()]).unwrap();
    assert_eq!(swept.intervals.len(), 3);
    assert_eq!(swept.intervals[1].consumers.len(), 2);
    assert_eq!(swept.output_links, 4);
    let c = LeafRangeDemand {
        key: fixture.key.clone(),
        range: ByteRange::new(8, 8).unwrap(),
        consumer: consumer("C"),
    };
    assert!(matches!(
        limited.plan_demands(&[a, b, c]),
        Err(LeafScheduleError::BudgetExceeded("sweep_inputs"))
    ));
}
