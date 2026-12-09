use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{atomic::AtomicBool, mpsc},
    thread,
    time::{Duration, Instant},
};

use domain::{
    structure::{
        AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, ReadPriority, SourceCaptureRef,
        SourceRevisionRef,
    },
    CaseId,
};
use evidence_core::EvidenceReader;
use sha2::{Digest, Sha256};
use source_kernel::{
    resource_budget::{ResourcePool, Resources},
    source_runtime::{
        identify_host_io_domain as identify,
        leaf_admission::{LeafAdmission, LeafAdmissionLimits},
        leaf_schedule::{
            ConsumerTarget, GoalId, HostIoDomainId, LeafConsumer, LeafReadIdentity, LeafReadKey,
            SchedulerLimits,
        },
    },
};

const UNIT: u64 = 512;
const WAIT: Duration = Duration::from_secs(5);

pub(super) struct Source {
    path: PathBuf,
    e01: bool,
    expected: Vec<u8>,
    pub(super) domain: HostIoDomainId,
    key: LeafReadKey,
}

impl Source {
    pub(super) fn new(path: PathBuf, e01: bool) -> Self {
        let domain = identify([&File::open(&path).unwrap()]).unwrap();
        let mut reader: Box<dyn EvidenceReader> = if e01 {
            Box::new(image_e01::E01Reader::open(&path).unwrap())
        } else {
            Box::new(evidence_core::RawImageReader::open(&path).unwrap())
        };
        let mut expected = vec![0; 2 * UNIT as usize];
        reader.read_exact(&mut expected).unwrap();
        let source = SourceRevisionRef {
            case_id: "host-domain".into(),
            source_id: path.to_string_lossy().into_owned(),
            revision: 1,
        };
        let key = LeafReadKey::new(LeafReadIdentity {
            case_id: CaseId(source.case_id.clone()),
            backing: BackingVersionRef::new(
                SourceCaptureRef::new(source.clone(), AcquisitionId("native-input".into()))
                    .unwrap(),
                path.to_string_lossy().into_owned(),
                None,
                "native-handle-domain-v1".into(),
            )
            .unwrap(),
            source_revision: source,
            file_version: Some("opened-native-input".into()),
            space: AddressSpace::LogicalBlock,
            transform_identity: if e01 { "native-e01" } else { "native-raw" }.into(),
            verification_unit: "host-domain-test-window-1024".into(),
            version_witness_sha256: hex::encode(Sha256::digest(&expected)),
            policy_version: "host-domain-test/1".into(),
        })
        .unwrap();
        Self {
            path,
            e01,
            expected,
            domain,
            key,
        }
    }

    fn read(&self, range: ByteRange) -> (Vec<u8>, u64) {
        let mut reader: Box<dyn EvidenceReader> = if self.e01 {
            Box::new(image_e01::E01Reader::open(&self.path).unwrap())
        } else {
            Box::new(evidence_core::RawImageReader::open(&self.path).unwrap())
        };
        reader.seek(SeekFrom::Start(range.start())).unwrap();
        let before = reader.read_metrics().stored_bytes;
        let mut bytes = vec![0; range.length() as usize];
        reader.read_exact(&mut bytes).unwrap();
        let stored = reader
            .read_metrics()
            .stored_bytes
            .checked_sub(before)
            .unwrap();
        assert!(stored > 0);
        (bytes, stored)
    }
}

pub(super) fn fixture() -> (tempfile::TempDir, Source, Source) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/host-io-domains");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let raw = root.path().join("source.raw");
    let e01 = root.path().join("source.E01");
    std::fs::write(
        &raw,
        (0..4096)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/e01/tiny.E01"),
        &e01,
    )
    .unwrap();
    (root, Source::new(raw, false), Source::new(e01, true))
}

pub(super) fn pool() -> ResourcePool {
    ResourcePool::new(Resources {
        bytes: 1024 * 1024,
        readers: 2,
        handles: 2,
        workers: 2,
        cpu: 2,
        metadata: 1024 * 1024,
        catalogs: 2,
        io_domains: 256,
    })
}

pub(super) fn admission(pool: ResourcePool, known_limit: usize) -> LeafAdmission {
    LeafAdmission::new(
        pool,
        LeafAdmissionLimits {
            scheduler: SchedulerLimits {
                max_domains: 8,
                max_work_items: 16,
                max_consumers: 16,
                max_poll_steps: 16,
            },
            max_waiters: 16,
            known_domain_inflight: known_limit,
            wait_interval: Duration::from_millis(5),
        },
    )
    .unwrap()
}

fn consumer(name: &str) -> LeafConsumer {
    LeafConsumer {
        target: ConsumerTarget::new(GoalId::new("actual-host-io").unwrap(), name, name).unwrap(),
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
    }
}

pub(super) fn verify_shared_domain(first: &Source, second: &Source, known_limit: usize) {
    assert!(
        first.domain == second.domain
            || !first
                .domain
                .device_keys()
                .is_disjoint(second.domain.device_keys())
    );
    let pool = pool();
    let admission = admission(pool.clone(), known_limit);
    let cancel = AtomicBool::new(false);
    let request = Resources {
        bytes: UNIT,
        readers: 1,
        handles: 1,
        cpu: 1,
        ..Default::default()
    };
    let first_range = ByteRange::new(0, UNIT).unwrap();
    let first_permit = admission
        .acquire(
            first.key.clone(),
            first_range,
            consumer("first"),
            first.domain.clone(),
            &cancel,
            None,
            request,
            || Ok(()),
        )
        .unwrap();
    assert_eq!(first_permit.domain(), &first.domain);
    let (first_bytes, first_service) = first.read(first_range);
    assert_eq!(first_bytes, first.expected[..UNIT as usize]);
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::scope(|threads| {
        let admission = &admission;
        let cancel = &cancel;
        threads.spawn(move || {
            let range = ByteRange::new(UNIT, UNIT).unwrap();
            let permit = admission
                .acquire(
                    second.key.clone(),
                    range,
                    consumer("second"),
                    second.domain.clone(),
                    cancel,
                    None,
                    request,
                    || Ok(()),
                )
                .unwrap();
            let (bytes, stored) = second.read(range);
            permit.finish(stored).unwrap();
            sender.send((bytes, stored)).unwrap();
        });
        let started = Instant::now();
        while admission.snapshot().domain_busy_polls == 0 {
            assert!(
                started.elapsed() < WAIT,
                "second real reader did not reach device-capacity waiting"
            );
            thread::yield_now();
        }
        assert_eq!(admission.snapshot().callers, 2);
        assert_eq!(admission.snapshot().active, 1);
        assert!(pool.available().cpu >= 1);
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        first_permit.finish(first_service).unwrap();
        let (second_bytes, second_service) = receiver.recv_timeout(WAIT).unwrap();
        assert_eq!(
            second_bytes,
            second.expected[UNIT as usize..2 * UNIT as usize],
        );
        assert_eq!(
            admission.snapshot().completed_service_bytes,
            u128::from(first_service) + u128::from(second_service),
        );
    });
    assert_eq!(admission.snapshot().callers, 0);
    let snapshot = admission.snapshot();
    assert!(snapshot.completed_service_bytes > 0);
    let known = first.domain.as_known().is_some();
    assert_eq!(snapshot.completed_known_service_bytes > 0, known);
    assert_eq!(snapshot.completed_unknown_service_bytes > 0, !known);
    assert_eq!(pool.snapshot().0, Resources::default());
}

pub(super) fn verify_independent_domains(first: &Source, second: &Source) {
    assert!(first.domain.as_known().is_some());
    assert!(second.domain.as_known().is_some());
    assert!(first
        .domain
        .device_keys()
        .is_disjoint(second.domain.device_keys()));
    let pool = pool();
    let admission = admission(pool.clone(), 1);
    let cancel = AtomicBool::new(false);
    let resources = Resources {
        readers: 1,
        handles: 1,
        cpu: 1,
        ..Default::default()
    };
    let range = ByteRange::new(0, UNIT).unwrap();
    let first_permit = admission
        .acquire(
            first.key.clone(),
            range,
            consumer("independent-first"),
            first.domain.clone(),
            &cancel,
            None,
            resources,
            || Ok(()),
        )
        .unwrap();
    let (sender, receiver) = mpsc::sync_channel(1);
    let (release, wait) = mpsc::sync_channel(1);
    thread::scope(|threads| {
        let admission = &admission;
        let cancel = &cancel;
        threads.spawn(move || {
            let permit = admission
                .acquire(
                    second.key.clone(),
                    range,
                    consumer("independent-second"),
                    second.domain.clone(),
                    cancel,
                    None,
                    resources,
                    || Ok(()),
                )
                .unwrap();
            let (bytes, stored) = second.read(range);
            sender.send(bytes).unwrap();
            wait.recv_timeout(WAIT).unwrap();
            permit.finish(stored).unwrap();
        });
        assert_eq!(
            receiver.recv_timeout(WAIT).unwrap(),
            second.expected[..UNIT as usize]
        );
        assert_eq!(admission.snapshot().active, 2);
        let (bytes, stored) = first.read(range);
        assert_eq!(bytes, first.expected[..UNIT as usize]);
        first_permit.finish(stored).unwrap();
        release.send(()).unwrap();
    });
    assert_eq!(admission.snapshot().active, 0);
    assert_eq!(pool.snapshot().0, Resources::default());
}

pub(super) fn overlapping_sources(first: &Source, second: &Source) -> (Source, Source) {
    let mut combined = Source::new(first.path.clone(), false);
    combined.domain = identify([
        &File::open(&first.path).unwrap(),
        &File::open(&second.path).unwrap(),
    ])
    .unwrap();
    let single = Source::new(first.path.clone(), false);
    assert_eq!(
        combined.domain.device_keys().len(),
        first
            .domain
            .device_keys()
            .union(second.domain.device_keys())
            .count()
    );
    (combined, single)
}
