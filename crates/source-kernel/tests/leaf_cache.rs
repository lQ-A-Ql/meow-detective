use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use domain::{
    structure::{
        AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, SourceCaptureRef,
        SourceRevisionRef,
    },
    CaseId,
};
use evidence_core::RawImageReader;
use sha2::{Digest, Sha256};
use source_kernel::{
    resources::{ResourceError, ResourcePool, Resources},
    source_runtime::{
        LeafCache, LeafCacheError, LeafCacheLimits, LeafReadIdentity, LeafReadKey,
        VerifiedLeafBuffer,
    },
};

const UNIT: u64 = 4096;
type FetchResult = Result<Arc<VerifiedLeafBuffer>, LeafCacheError>;

struct Fixture {
    _root: tempfile::TempDir,
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let parent =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/leaf-cache-tests");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let path = root.path().join("source.raw");
        let bytes = (0..UNIT * 4)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        std::fs::write(&path, &bytes).unwrap();
        Self {
            _root: root,
            path,
            bytes,
        }
    }

    fn key(&self) -> LeafReadKey {
        let source = SourceRevisionRef {
            case_id: "leaf-case".into(),
            source_id: "raw-source".into(),
            revision: 1,
        };
        let digest = hex::encode(Sha256::digest(&self.bytes));
        LeafReadKey::new(LeafReadIdentity {
            case_id: CaseId(source.case_id.clone()),
            backing: BackingVersionRef::new(
                SourceCaptureRef::new(source.clone(), AcquisitionId("raw-acquisition".into()))
                    .unwrap(),
                "raw-backing".into(),
                Some(digest.clone()),
                "raw-capture-v1".into(),
            )
            .unwrap(),
            source_revision: source,
            file_version: Some("raw-file-v1".into()),
            space: AddressSpace::PhysicalByte,
            transform_identity: "native-raw".into(),
            verification_unit: "sha256-unit-4096".into(),
            version_witness_sha256: digest,
            policy_version: "leaf-verification-v1".into(),
        })
        .unwrap()
    }

    fn fetch(
        &self,
        cache: &LeafCache,
        key: &LeafReadKey,
        range: ByteRange,
        reads: &AtomicUsize,
    ) -> FetchResult {
        cache.fetch(
            key,
            range,
            &AtomicBool::new(false),
            None,
            || validate_file(&self.path),
            |_| verified_load(&self.path, range, reads, &self.bytes),
        )
    }
}

struct CountedRaw<'a> {
    reader: RawImageReader,
    reads: &'a AtomicUsize,
}

impl Read for CountedRaw<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.reads.fetch_add(1, Ordering::AcqRel);
        self.reader.read(output)
    }
}

impl Seek for CountedRaw<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.reader.seek(position)
    }
}

fn validate_file(path: &Path) -> io::Result<()> {
    File::open(path)?.metadata()?;
    Ok(())
}

fn verified_load(
    path: &Path,
    range: ByteRange,
    reads: &AtomicUsize,
    oracle: &[u8],
) -> io::Result<Vec<u8>> {
    let mut reader = CountedRaw {
        reader: RawImageReader::open(path)?,
        reads,
    };
    reader.seek(SeekFrom::Start(range.start()))?;
    let mut bytes = vec![0; range.length() as usize];
    reader.read_exact(&mut bytes)?;
    let expected = &oracle[range.start() as usize..range.end() as usize];
    if Sha256::digest(&bytes) != Sha256::digest(expected) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "RAW unit checksum differs",
        ));
    }
    Ok(bytes)
}

fn cache(bytes: u64, entries: usize) -> (LeafCache, ResourcePool) {
    let resources = ResourcePool::new(Resources {
        bytes,
        ..Default::default()
    });
    (
        LeafCache::with_resource_pool(
            LeafCacheLimits {
                max_bytes: bytes,
                max_entries: entries,
            },
            resources.clone(),
        )
        .unwrap(),
        resources,
    )
}

fn range(index: u64) -> ByteRange {
    ByteRange::new(index * UNIT, UNIT).unwrap()
}

fn wait_for_waiters(cache: &LeafCache, count: usize) {
    let end = Instant::now() + Duration::from_secs(5);
    while cache.snapshot().unwrap().waiting < count {
        assert!(
            Instant::now() < end,
            "consumers did not join the actual load"
        );
        thread::yield_now();
    }
}

struct BlockedLoad {
    task: JoinHandle<FetchResult>,
    entered: Receiver<()>,
    release: Sender<()>,
}

fn blocked_load(
    fixture: &Fixture,
    cache: LeafCache,
    cancel: Arc<AtomicBool>,
    reads: Arc<AtomicUsize>,
    truncate: bool,
) -> BlockedLoad {
    let path = fixture.path.clone();
    let oracle = fixture.bytes.clone();
    let key = fixture.key();
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let task = thread::spawn(move || {
        cache.fetch(
            &key,
            range(0),
            &cancel,
            None,
            || validate_file(&path),
            |control| {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                control.check_io()?;
                if truncate {
                    File::options().write(true).open(&path)?.set_len(17)?;
                }
                verified_load(&path, range(0), &reads, &oracle)
            },
        )
    });
    BlockedLoad {
        task,
        entered,
        release,
    }
}

#[test]
fn complete_native_unit_has_exact_witness_hash_and_single_load_on_hit() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 4, 4);
    let reads = AtomicUsize::new(0);
    let first = fixture.fetch(&cache, &key, range(1), &reads).unwrap();
    let again = fixture.fetch(&cache, &key, range(1), &reads).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(reads.load(Ordering::Acquire), 1);
    assert_eq!(
        first.bytes(),
        &fixture.bytes[UNIT as usize..2 * UNIT as usize]
    );
    assert_eq!(first.witness().key, key);
    assert_eq!(first.witness().verified_unit_range, range(1));
    assert_eq!(
        first.witness().content_sha256,
        hex::encode(Sha256::digest(first.bytes())),
    );
    assert_eq!(cache.snapshot().unwrap().resident_bytes, UNIT);
    assert_eq!(cache.snapshot().unwrap().loader_calls, 1);
    assert_eq!(cache.snapshot().unwrap().cache_hits, 1);
    assert_eq!(cache.snapshot().unwrap().shared_waits, 0);
}

#[test]
fn concurrent_consumers_share_one_real_raw_load_and_same_buffer() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 4, 4);
    let reads = Arc::new(AtomicUsize::new(0));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        Arc::new(AtomicBool::new(false)),
        reads.clone(),
        false,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    thread::scope(|scope| {
        let waiters = (0..6)
            .map(|_| scope.spawn(|| fixture.fetch(&cache, &key, range(0), &reads)))
            .collect::<Vec<_>>();
        wait_for_waiters(&cache, 6);
        owner.release.send(()).unwrap();
        let first = owner.task.join().unwrap().unwrap();
        for waiter in waiters {
            assert!(Arc::ptr_eq(&first, &waiter.join().unwrap().unwrap()));
        }
    });
    assert_eq!(reads.load(Ordering::Acquire), 1);
    assert_eq!(cache.snapshot().unwrap().loading, 0);
    assert_eq!(cache.snapshot().unwrap().loader_calls, 1);
    assert_eq!(cache.snapshot().unwrap().shared_waits, 6);
}

#[test]
fn cancelling_one_waiting_consumer_keeps_owner_and_other_consumer_active() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 4, 4);
    let reads = Arc::new(AtomicUsize::new(0));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        Arc::new(AtomicBool::new(false)),
        reads.clone(),
        false,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let cancelled = scope.spawn(|| {
            cache.fetch(
                &key,
                range(0),
                &cancel,
                None,
                || validate_file(&fixture.path),
                |_| verified_load(&fixture.path, range(0), &reads, &fixture.bytes),
            )
        });
        let retained = scope.spawn(|| fixture.fetch(&cache, &key, range(0), &reads));
        wait_for_waiters(&cache, 2);
        cancel.store(true, Ordering::Release);
        assert!(matches!(
            cancelled.join().unwrap(),
            Err(LeafCacheError::Cancelled)
        ));
        assert_eq!(reads.load(Ordering::Acquire), 0);
        owner.release.send(()).unwrap();
        let first = owner.task.join().unwrap().unwrap();
        assert!(Arc::ptr_eq(&first, &retained.join().unwrap().unwrap()));
    });
    assert_eq!(reads.load(Ordering::Acquire), 1);
}

#[test]
fn cancelling_the_loading_consumer_still_publishes_for_its_waiter() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 4, 4);
    let reads = Arc::new(AtomicUsize::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        cancel.clone(),
        reads.clone(),
        false,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    thread::scope(|scope| {
        let retained = scope.spawn(|| fixture.fetch(&cache, &key, range(0), &reads));
        wait_for_waiters(&cache, 1);
        cancel.store(true, Ordering::Release);
        owner.release.send(()).unwrap();
        assert!(matches!(
            owner.task.join().unwrap(),
            Err(LeafCacheError::Cancelled)
        ));
        assert_eq!(
            retained.join().unwrap().unwrap().bytes(),
            &fixture.bytes[..UNIT as usize]
        );
    });
    fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    assert_eq!(reads.load(Ordering::Acquire), 1);
}

#[test]
fn actual_short_raw_read_error_is_shared_and_never_cached_as_success() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, resources) = cache(UNIT * 4, 4);
    let reads = Arc::new(AtomicUsize::new(0));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        Arc::new(AtomicBool::new(false)),
        reads.clone(),
        true,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    thread::scope(|scope| {
        let waiter = scope.spawn(|| fixture.fetch(&cache, &key, range(0), &reads));
        wait_for_waiters(&cache, 1);
        owner.release.send(()).unwrap();
        let Err(LeafCacheError::Io(first)) = owner.task.join().unwrap() else {
            panic!("real short RAW read must preserve its IO error");
        };
        let Err(LeafCacheError::Io(second)) = waiter.join().unwrap() else {
            panic!("waiting consumer must receive the same load failure");
        };
        assert_eq!(first.kind(), io::ErrorKind::UnexpectedEof);
        assert!(Arc::ptr_eq(&first, &second));
    });
    assert_eq!(cache.snapshot().unwrap().entries, 0);
    assert_eq!(resources.snapshot().0.bytes, 0);
    std::fs::write(&fixture.path, &fixture.bytes).unwrap();
    let retry = fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    assert_eq!(retry.bytes(), &fixture.bytes[..UNIT as usize]);
}

#[test]
fn changed_manifest_policy_and_native_unit_coordinates_never_share_entries() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 4, 4);
    let reads = AtomicUsize::new(0);
    let original = fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    let mut manifest = key.identity().clone();
    manifest.backing.content_manifest_sha256 =
        Some(hex::encode(Sha256::digest(b"another-actual-manifest")));
    let manifest = LeafReadKey::new(manifest).unwrap();
    let second = fixture.fetch(&cache, &manifest, range(0), &reads).unwrap();
    let mut policy = key.identity().clone();
    policy.policy_version = "leaf-policy-v2".into();
    let policy = LeafReadKey::new(policy).unwrap();
    let third = fixture.fetch(&cache, &policy, range(0), &reads).unwrap();
    let fourth = fixture.fetch(&cache, &key, range(1), &reads).unwrap();
    assert!(!Arc::ptr_eq(&original, &second));
    assert!(!Arc::ptr_eq(&original, &third));
    assert_ne!(
        original.witness().verified_unit_range,
        fourth.witness().verified_unit_range
    );
    assert_eq!(reads.load(Ordering::Acquire), 4);
}

#[test]
fn actual_units_are_isolated_by_case_revision_transform_unit_and_policy() {
    let fixture = Fixture::new();
    let original = fixture.key();
    let (cache, _) = cache(UNIT * 8, 8);
    let reads = AtomicUsize::new(0);
    let mutations: &[fn(&mut LeafReadIdentity)] = &[
        |identity| {
            identity.case_id.0 = "another-case".into();
            identity.source_revision.case_id = "another-case".into();
            identity.backing.capture.source.case_id = "another-case".into();
        },
        |identity| {
            identity.source_revision.revision += 1;
            identity.backing.capture.source.revision += 1;
        },
        |identity| identity.transform_identity = "another-transform".into(),
        |identity| identity.verification_unit = "another-native-unit".into(),
        |identity| identity.policy_version = "another-policy".into(),
    ];
    let first = fixture.fetch(&cache, &original, range(0), &reads).unwrap();
    for mutate in mutations {
        let mut identity = original.identity().clone();
        mutate(&mut identity);
        let key = LeafReadKey::new(identity).unwrap();
        let buffer = fixture.fetch(&cache, &key, range(0), &reads).unwrap();
        assert!(!Arc::ptr_eq(&first, &buffer));
        assert_eq!(buffer.witness().key, key);
        assert_eq!(buffer.bytes(), &fixture.bytes[..UNIT as usize]);
    }
    assert_eq!(reads.load(Ordering::Acquire), mutations.len() + 1);
    assert_eq!(
        cache.snapshot().unwrap().loader_calls,
        (mutations.len() + 1) as u64
    );
}

#[test]
fn revoked_real_file_is_rejected_on_a_cache_hit_without_loading_again() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 2, 2);
    let reads = AtomicUsize::new(0);
    let retained = fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    std::fs::remove_file(&fixture.path).unwrap();
    assert!(matches!(
        fixture.fetch(&cache, &key, range(0), &reads),
        Err(LeafCacheError::Io(error)) if error.kind() == io::ErrorKind::NotFound,
    ));
    assert_eq!(reads.load(Ordering::Acquire), 1);
    assert_eq!(retained.bytes(), &fixture.bytes[..UNIT as usize]);
}

#[test]
fn borrowed_buffer_keeps_both_memory_permits_after_invalidation_and_cache_drop() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, resources) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    let retained = fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    assert_eq!(cache.invalidate_key(&key).unwrap(), 1);
    assert_eq!(cache.snapshot().unwrap().resident_bytes, UNIT);
    assert!(matches!(
        fixture.fetch(&cache, &key, range(1), &reads),
        Err(LeafCacheError::Resource(error)) if matches!(*error, ResourceError::Busy),
    ));
    assert_eq!(reads.load(Ordering::Acquire), 1);
    drop(cache);
    assert_eq!(resources.snapshot().0.bytes, UNIT);
    drop(retained);
    assert_eq!(resources.snapshot().0.bytes, 0);
}

#[test]
fn least_recently_used_completed_entry_is_evicted_with_exact_capacity() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, resources) = cache(UNIT * 2, 2);
    let reads = AtomicUsize::new(0);
    drop(fixture.fetch(&cache, &key, range(0), &reads).unwrap());
    drop(fixture.fetch(&cache, &key, range(1), &reads).unwrap());
    drop(fixture.fetch(&cache, &key, range(0), &reads).unwrap());
    drop(fixture.fetch(&cache, &key, range(2), &reads).unwrap());
    assert_eq!(reads.load(Ordering::Acquire), 3);
    drop(fixture.fetch(&cache, &key, range(0), &reads).unwrap());
    assert_eq!(reads.load(Ordering::Acquire), 3);
    drop(fixture.fetch(&cache, &key, range(1), &reads).unwrap());
    assert_eq!(reads.load(Ordering::Acquire), 4);
    assert_eq!(cache.snapshot().unwrap().entries, 2);
    assert_eq!(resources.snapshot().0.bytes, UNIT * 2);
}

#[test]
fn invalidate_in_flight_unit_wakes_waiter_and_prevents_reinsertion() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, resources) = cache(UNIT * 2, 2);
    let reads = Arc::new(AtomicUsize::new(0));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        Arc::new(AtomicBool::new(false)),
        reads.clone(),
        false,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    thread::scope(|scope| {
        let waiter = scope.spawn(|| fixture.fetch(&cache, &key, range(0), &reads));
        wait_for_waiters(&cache, 1);
        assert_eq!(cache.invalidate_key(&key).unwrap(), 1);
        assert!(matches!(
            waiter.join().unwrap(),
            Err(LeafCacheError::Invalidated)
        ));
        owner.release.send(()).unwrap();
        assert!(matches!(
            owner.task.join().unwrap(),
            Err(LeafCacheError::Invalidated)
        ));
    });
    assert_eq!(cache.snapshot().unwrap().entries, 0);
    assert_eq!(resources.snapshot().0.bytes, 0);
    fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    assert_eq!(reads.load(Ordering::Acquire), 1);
}

#[test]
fn loading_entries_cannot_be_evicted_to_bypass_the_entry_bound() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 2, 1);
    let reads = Arc::new(AtomicUsize::new(0));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        Arc::new(AtomicBool::new(false)),
        reads.clone(),
        false,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        fixture.fetch(&cache, &key, range(1), &reads),
        Err(LeafCacheError::EntryLimit { limit: 1 }),
    ));
    assert_eq!(cache.snapshot().unwrap().loading, 1);
    owner.release.send(()).unwrap();
    owner.task.join().unwrap().unwrap();
}

#[test]
fn deadlines_and_pre_cancelled_consumers_never_run_a_load() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    for (cancelled, deadline) in [(true, None), (false, Some(0))] {
        let result = cache.fetch(
            &key,
            range(0),
            &AtomicBool::new(cancelled),
            deadline,
            || validate_file(&fixture.path),
            |_| verified_load(&fixture.path, range(0), &reads, &fixture.bytes),
        );
        assert!(matches!(
            (cancelled, result),
            (true, Err(LeafCacheError::Cancelled)) | (false, Err(LeafCacheError::DeadlineExceeded)),
        ));
    }
    assert_eq!(reads.load(Ordering::Acquire), 0);
    assert_eq!(cache.snapshot().unwrap().entries, 0);
}

#[test]
fn a_waiting_deadline_does_not_stop_shared_native_io() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT, 1);
    let reads = Arc::new(AtomicUsize::new(0));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        Arc::new(AtomicBool::new(false)),
        reads.clone(),
        false,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let deadline = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 40;
    let result = cache.fetch(
        &key,
        range(0),
        &AtomicBool::new(false),
        Some(deadline),
        || validate_file(&fixture.path),
        |_| verified_load(&fixture.path, range(0), &reads, &fixture.bytes),
    );
    assert!(matches!(result, Err(LeafCacheError::DeadlineExceeded)));
    owner.release.send(()).unwrap();
    owner.task.join().unwrap().unwrap();
    assert_eq!(reads.load(Ordering::Acquire), 1);
}

#[test]
fn callbacks_can_reenter_cache_without_locking_io_inside_the_cache_mutex() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 2, 2);
    let reads = AtomicUsize::new(0);
    let buffer = cache
        .fetch(
            &key,
            range(0),
            &AtomicBool::new(false),
            None,
            || {
                cache.snapshot().map_err(io::Error::other)?;
                validate_file(&fixture.path)
            },
            |_| {
                cache.snapshot().map_err(io::Error::other)?;
                let nested = fixture
                    .fetch(&cache, &key, range(1), &reads)
                    .map_err(io::Error::other)?;
                assert_eq!(
                    nested.bytes(),
                    &fixture.bytes[UNIT as usize..2 * UNIT as usize]
                );
                verified_load(&fixture.path, range(0), &reads, &fixture.bytes)
            },
        )
        .unwrap();
    assert_eq!(buffer.bytes(), &fixture.bytes[..UNIT as usize]);
    assert_eq!(reads.load(Ordering::Acquire), 2);
}

#[test]
fn empty_oversized_and_wrong_length_units_fail_without_success_entries() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    assert!(matches!(
        fixture.fetch(&cache, &key, ByteRange::new(0, 0).unwrap(), &reads),
        Err(LeafCacheError::EmptyUnit),
    ));
    assert!(matches!(
        fixture.fetch(&cache, &key, ByteRange::new(0, UNIT + 1).unwrap(), &reads),
        Err(LeafCacheError::UnitTooLarge { required, limit }) if required == UNIT + 1 && limit == UNIT,
    ));
    assert!(matches!(
        cache.fetch(
            &key,
            range(0),
            &AtomicBool::new(false),
            None,
            || validate_file(&fixture.path),
            |_| verified_load(
                &fixture.path,
                ByteRange::new(0, 17).unwrap(),
                &reads,
                &fixture.bytes
            ),
        ),
        Err(LeafCacheError::LengthMismatch {
            expected: UNIT,
            actual: 17
        }),
    ));
    assert_eq!(cache.snapshot().unwrap().entries, 0);
    assert_eq!(cache.snapshot().unwrap().resident_bytes, 0);
}

#[test]
fn revoked_source_lease_rejects_a_cached_hit_and_preserves_the_original_error() {
    use source_kernel::source_runtime::{SourceInvalidated, SourceReadLease};

    let fixture = Fixture::new();
    let (cache, _) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    let mut identity = fixture.key().identity().clone();
    let case = uuid::Uuid::new_v4().to_string();
    identity.case_id.0 = case.clone();
    identity.source_revision.case_id = case.clone();
    identity.backing.capture.source.case_id = case.clone();
    let key = LeafReadKey::new(identity).unwrap();
    let lease = SourceReadLease::acquire(&case, "raw-source");
    let retained = cache
        .fetch(
            &key,
            range(0),
            &AtomicBool::new(false),
            None,
            || lease.validate(),
            |_| verified_load(&fixture.path, range(0), &reads, &fixture.bytes),
        )
        .unwrap();
    domain::structure::revoke_source_revision(&case, "raw-source");
    let result = cache.fetch(
        &key,
        range(0),
        &AtomicBool::new(false),
        None,
        || lease.validate(),
        |_| verified_load(&fixture.path, range(0), &reads, &fixture.bytes),
    );
    assert!(matches!(
        result,
        Err(LeafCacheError::Io(error))
            if error.get_ref().is_some_and(|error| error.is::<SourceInvalidated>()),
    ));
    assert_eq!(reads.load(Ordering::Acquire), 1);
    drop(lease);
    assert_eq!(retained.bytes(), &fixture.bytes[..UNIT as usize]);
}

#[test]
fn actual_checksum_failure_cannot_publish_a_successful_cache_entry() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, resources) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    let mut corrupted = fixture.bytes.clone();
    corrupted[173] ^= 0x80;
    std::fs::write(&fixture.path, corrupted).unwrap();
    assert!(matches!(
        fixture.fetch(&cache, &key, range(0), &reads),
        Err(LeafCacheError::Io(error)) if error.kind() == io::ErrorKind::InvalidData,
    ));
    assert_eq!(cache.snapshot().unwrap().entries, 0);
    assert_eq!(resources.snapshot().0.bytes, 0);
    std::fs::write(&fixture.path, &fixture.bytes).unwrap();
    fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    assert_eq!(reads.load(Ordering::Acquire), 2);
}

#[test]
fn post_load_source_revocation_prevents_publication() {
    use source_kernel::source_runtime::SourceReadLease;

    let fixture = Fixture::new();
    let (cache, resources) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    let case = uuid::Uuid::new_v4().to_string();
    let mut identity = fixture.key().identity().clone();
    identity.case_id.0 = case.clone();
    identity.source_revision.case_id = case.clone();
    identity.backing.capture.source.case_id = case.clone();
    let key = LeafReadKey::new(identity).unwrap();
    let lease = SourceReadLease::acquire(&case, "raw-source");
    let result = cache.fetch(
        &key,
        range(0),
        &AtomicBool::new(false),
        None,
        || lease.validate(),
        |_| {
            let bytes = verified_load(&fixture.path, range(0), &reads, &fixture.bytes)?;
            domain::structure::revoke_source_revision(&case, "raw-source");
            Ok(bytes)
        },
    );
    assert!(matches!(result, Err(LeafCacheError::Io(_))));
    assert_eq!(reads.load(Ordering::Acquire), 1);
    assert_eq!(cache.snapshot().unwrap().entries, 0);
    assert_eq!(resources.snapshot().0.bytes, 0);
}

#[test]
fn invalid_limits_and_oversized_identity_are_rejected_before_real_io() {
    for limits in [
        LeafCacheLimits {
            max_bytes: 0,
            max_entries: 1,
        },
        LeafCacheLimits {
            max_bytes: UNIT,
            max_entries: 0,
        },
    ] {
        assert!(matches!(
            LeafCache::new(limits),
            Err(LeafCacheError::InvalidLimits)
        ));
    }
    let fixture = Fixture::new();
    let mut identity = fixture.key().identity().clone();
    identity.verification_unit = "x".repeat(UNIT as usize + 1);
    let key = LeafReadKey::new(identity).unwrap();
    let (cache, _) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    assert!(matches!(
        fixture.fetch(&cache, &key, range(0), &reads),
        Err(LeafCacheError::WitnessTooLarge { required, limit }) if required > UNIT && limit == UNIT,
    ));
    assert_eq!(reads.load(Ordering::Acquire), 0);
    assert_eq!(cache.snapshot().unwrap().entries, 0);
}

#[test]
fn actual_vec_capacity_is_checked_before_retaining_a_verified_raw_buffer() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, resources) = cache(UNIT, 1);
    let reads = AtomicUsize::new(0);
    let result = cache.fetch(
        &key,
        range(0),
        &AtomicBool::new(false),
        None,
        || validate_file(&fixture.path),
        |_| {
            let mut bytes = verified_load(&fixture.path, range(0), &reads, &fixture.bytes)?;
            bytes.reserve(UNIT as usize);
            Ok(bytes)
        },
    );
    assert!(matches!(
        result,
        Err(LeafCacheError::UnitTooLarge { required, limit }) if required >= UNIT * 2 && limit == UNIT,
    ));
    assert_eq!(cache.snapshot().unwrap().entries, 0);
    assert_eq!(resources.snapshot().0.bytes, 0);
}

#[test]
fn cancelling_every_consumer_stops_the_loader_at_its_next_io_checkpoint() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, resources) = cache(UNIT, 1);
    let reads = Arc::new(AtomicUsize::new(0));
    let owner_cancel = Arc::new(AtomicBool::new(false));
    let owner = blocked_load(
        &fixture,
        cache.clone(),
        owner_cancel.clone(),
        reads.clone(),
        false,
    );
    owner.entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let waiter_cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            cache.fetch(
                &key,
                range(0),
                &waiter_cancel,
                None,
                || validate_file(&fixture.path),
                |control| {
                    control.check_io()?;
                    verified_load(&fixture.path, range(0), &reads, &fixture.bytes)
                },
            )
        });
        wait_for_waiters(&cache, 1);
        owner_cancel.store(true, Ordering::Release);
        waiter_cancel.store(true, Ordering::Release);
        assert!(matches!(
            waiter.join().unwrap(),
            Err(LeafCacheError::Cancelled)
        ));
        owner.release.send(()).unwrap();
        assert!(matches!(
            owner.task.join().unwrap(),
            Err(LeafCacheError::Cancelled)
        ));
    });
    assert_eq!(reads.load(Ordering::Acquire), 0);
    assert_eq!(cache.snapshot().unwrap().entries, 0);
    assert_eq!(cache.snapshot().unwrap().loader_calls, 1);
    assert_eq!(resources.snapshot().0.bytes, 0);
}

#[test]
fn case_and_source_clear_keep_unrelated_cached_units_and_exact_stats() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, _) = cache(UNIT * 4, 4);
    let reads = AtomicUsize::new(0);
    let mut other = key.identity().clone();
    other.source_revision.source_id = "other-source".into();
    other.backing.capture.source.source_id = "other-source".into();
    let other = LeafReadKey::new(other).unwrap();
    let mut another_case = key.identity().clone();
    another_case.case_id.0 = "another-case".into();
    another_case.source_revision.case_id = "another-case".into();
    another_case.backing.capture.source.case_id = "another-case".into();
    let another_case = LeafReadKey::new(another_case).unwrap();
    drop(fixture.fetch(&cache, &key, range(0), &reads).unwrap());
    drop(fixture.fetch(&cache, &key, range(1), &reads).unwrap());
    drop(fixture.fetch(&cache, &other, range(0), &reads).unwrap());
    drop(
        fixture
            .fetch(&cache, &another_case, range(0), &reads)
            .unwrap(),
    );
    assert_eq!(cache.clear_key("leaf-case", Some("raw-source")).unwrap(), 2);
    drop(fixture.fetch(&cache, &other, range(0), &reads).unwrap());
    drop(
        fixture
            .fetch(&cache, &another_case, range(0), &reads)
            .unwrap(),
    );
    assert_eq!(cache.snapshot().unwrap().loader_calls, 4);
    assert_eq!(cache.snapshot().unwrap().cache_hits, 2);
    assert_eq!(reads.load(Ordering::Acquire), 4);
    assert_eq!(cache.clear_key("leaf-case", None).unwrap(), 1);
    assert_eq!(cache.snapshot().unwrap().entries, 1);
    assert_eq!(cache.clear_key("another-case", None).unwrap(), 1);
    assert!(matches!(
        cache.clear_key("", None),
        Err(LeafCacheError::InvalidScope)
    ));
}

#[test]
fn global_cache_is_one_shared_bounded_instance_without_starting_a_worker() {
    use source_kernel::source_runtime::global_leaf_cache;

    assert!(std::ptr::eq(global_leaf_cache(), global_leaf_cache()));
}

#[test]
fn idle_eviction_preserves_borrowed_buffer_and_charges_root_exactly_once() {
    let fixture = Fixture::new();
    let key = fixture.key();
    let (cache, root) = cache(UNIT * 2, 2);
    let reads = AtomicUsize::new(0);
    let borrowed = fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    let shared = fixture.fetch(&cache, &key, range(0), &reads).unwrap();
    assert!(Arc::ptr_eq(&borrowed, &shared));
    assert_eq!(root.snapshot().0.bytes, UNIT);
    let snapshot = cache.snapshot().unwrap();
    assert_eq!(snapshot.resident_bytes, UNIT);
    assert_eq!(snapshot.indexed_bytes, UNIT);
    assert_eq!(snapshot.reclaimable_bytes, 0);
    assert_eq!(snapshot.pinned_bytes, UNIT);
    assert_eq!(cache.evict_idle().unwrap(), 1);
    let snapshot = cache.snapshot().unwrap();
    assert_eq!(snapshot.entries, 0);
    assert_eq!(snapshot.indexed_bytes, 0);
    assert_eq!(snapshot.resident_bytes, UNIT);
    assert_eq!(root.snapshot().0.bytes, UNIT);
    assert_eq!(borrowed.bytes(), &fixture.bytes[..UNIT as usize]);
    drop(borrowed);
    assert_eq!(root.snapshot().0.bytes, UNIT);
    drop(shared);
    assert_eq!(root.snapshot().0.bytes, 0);
    assert_eq!(cache.snapshot().unwrap().resident_bytes, 0);
}

#[test]
fn completed_unborrowed_cache_buffer_reports_reclaimable_not_extra_ram() {
    let fixture = Fixture::new();
    let (cache, root) = cache(UNIT * 2, 2);
    let reads = AtomicUsize::new(0);
    drop(
        fixture
            .fetch(&cache, &fixture.key(), range(0), &reads)
            .unwrap(),
    );
    let snapshot = cache.snapshot().unwrap();
    assert_eq!(snapshot.resident_bytes, UNIT);
    assert_eq!(snapshot.indexed_bytes, UNIT);
    assert_eq!(snapshot.reclaimable_bytes, UNIT);
    assert_eq!(snapshot.pinned_bytes, 0);
    assert_eq!(cache.evict_idle().unwrap(), 1);
    assert_eq!(root.snapshot().0.bytes, 0);
}

#[test]
fn local_leaf_limit_is_not_removed_when_process_root_has_more_capacity() {
    let fixture = Fixture::new();
    let root = ResourcePool::new(Resources {
        bytes: 4 * UNIT,
        ..Default::default()
    });
    let cache = LeafCache::with_resource_pool(
        LeafCacheLimits {
            max_bytes: UNIT,
            max_entries: 4,
        },
        root.clone(),
    )
    .unwrap();
    let reads = AtomicUsize::new(0);
    let first = fixture
        .fetch(&cache, &fixture.key(), range(0), &reads)
        .unwrap();
    assert!(fixture
        .fetch(&cache, &fixture.key(), range(1), &reads)
        .is_err());
    assert_eq!(root.snapshot().0.bytes, UNIT);
    drop(first);
    assert_eq!(root.snapshot().0.bytes, 0);
}
