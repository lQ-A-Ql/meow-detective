use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::ResourceKind, DataSourceKind};
use evidence_access::datasource_service::ImageCollectionPlan;
use evidence_access::datasource_service::LvmDiscoverySource;
use evidence_access::storage_pools::discover_mdraid_from_collection;
use evidence_access::storage_pools::discover_volumes_from_collection;
use evidence_access::storage_pools::LvmVolumePlan;
use evidence_access::storage_pools::MdRaidArrayPlan;
use evidence_core::{EvidenceReader, SharedReaderFactory};
use sha2::{Digest, Sha256};
use source_kernel::resources::global_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::Resources;

enum Plan {
    Md(MdRaidArrayPlan),
    Lvm(LvmVolumePlan),
}

impl Plan {
    fn open(&self, cancel: &AtomicBool) -> std::io::Result<Box<dyn EvidenceReader>> {
        match self {
            Self::Md(plan) => evidence_access::storage_pools::open_mdraid_reader(plan, cancel)
                .map(|reader| Box::new(reader) as Box<dyn EvidenceReader>)
                .map_err(std::io::Error::other),
            Self::Lvm(plan) => evidence_access::storage_pools::open_lvm_volume_reader(plan, cancel)
                .map_err(std::io::Error::other),
        }
    }

    fn descriptor(&self, root: &Path) -> (PathBuf, DataSourceKind) {
        match self {
            Self::Md(plan) => (
                evidence_access::storage_pools::write_mdraid_descriptor(root, plan).unwrap(),
                DataSourceKind::MdRaid,
            ),
            Self::Lvm(plan) => (
                evidence_access::storage_pools::write_lvm_descriptor(root, plan).unwrap(),
                DataSourceKind::LvmLogicalVolume,
            ),
        }
    }
}

struct Fixture {
    root: tempfile::TempDir,
    plan: Plan,
    collection: Arc<ImageCollectionPlan>,
}

impl Fixture {
    fn new(md: bool) -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/composite-reader-resources");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let (directory, prefix) = if md {
            ("mdraid/raid0-v12", "member")
        } else {
            ("lvm-native/shared-ext4", "pv")
        };
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small")
            .join(directory);
        let sources = (0..2)
            .map(|index| {
                let path = root.path().join(format!("{prefix}-{index}.raw"));
                std::io::copy(
                    &mut flate2::read::GzDecoder::new(
                        File::open(fixtures.join(format!("{prefix}-{index}.raw.gz"))).unwrap(),
                    ),
                    &mut File::create(&path).unwrap(),
                )
                .unwrap();
                LvmDiscoverySource::new(path, DataSourceKind::Raw)
            })
            .collect::<Vec<_>>();
        let cancel = AtomicBool::new(false);
        let collection = ImageCollectionPlan::prepare(&sources, &cancel).unwrap();
        let plan = if md {
            let mut plans = discover_mdraid_from_collection(&collection, &cancel).unwrap();
            assert_eq!(plans.len(), 1);
            Plan::Md(plans.pop().unwrap())
        } else {
            let mut plans = discover_volumes_from_collection(&collection, &cancel).unwrap();
            assert_eq!(plans.len(), 1);
            Plan::Lvm(plans.pop().unwrap())
        };
        Self {
            root,
            plan,
            collection: Arc::new(collection),
        }
    }

    fn factory(&self) -> SharedReaderFactory {
        let (path, kind) = self.plan.descriptor(self.root.path());
        evidence_access::source_runtime::open_factory(&path, &kind).unwrap()
    }
}

fn limits(readers: u64, handles: u64) -> Resources {
    Resources {
        bytes: source_kernel::resources::GLOBAL_BYTES,
        metadata: source_kernel::resources::GLOBAL_BYTES,
        readers,
        handles,
        workers: 1,
        cpu: 1,
        ..Default::default()
    }
}

fn assert_limit(error: &std::io::Error, resource: ResourceKind, required: u64, limit: u64) {
    assert!(
        matches!(
            ResourceError::find(error),
            Some(ResourceError::Limit {
                resource: actual_resource,
                required: actual_required,
                limit: actual_limit,
            }) if *actual_resource == resource && *actual_required == required && *actual_limit == limit
        ),
        "{error:?}"
    );
}

fn reject_small_budget(fixture: &Fixture, factory: &SharedReaderFactory) {
    let (handle_limit, required_handles) = if cfg!(windows) { (4, 5) } else { (2, 3) };
    for (readers, handles, resource, required, limit) in [
        (1, 64, ResourceKind::Readers, 2, 1),
        (
            2,
            handle_limit,
            ResourceKind::Handles,
            required_handles,
            handle_limit,
        ),
    ] {
        let workspace = global_pool()
            .bounded_scope(limits(readers, handles), None)
            .unwrap();
        let pool = workspace.pool();
        let routing = pool.enter();
        let cancel = AtomicBool::new(false);
        let error = fixture.plan.open(&cancel).err().unwrap();
        assert_limit(&error, resource, required, limit);
        assert_eq!(pool.snapshot().0, Resources::default());
        drop(routing);
        factory.bind_reader_scope(Arc::new(source_kernel::source_runtime::WorkspaceAdmission(
            pool.clone(),
        )));
        let error = factory.open_reader_with_cancel(&cancel).err().unwrap();
        assert_limit(&error, resource, required, limit);
        assert!(!cancel.load(std::sync::atomic::Ordering::Acquire));
        assert_eq!(pool.snapshot().0, Resources::default());
        drop(workspace);
    }
}

fn read_complete(
    factory: SharedReaderFactory,
    handles: u64,
    expected_handles: u64,
    expected_bytes: u64,
    expected_sha: &str,
) {
    let workspace = global_pool()
        .bounded_scope(limits(2, handles), None)
        .unwrap();
    let pool = workspace.pool();
    let routing = pool.enter();
    factory.bind_reader_scope(Arc::new(source_kernel::source_runtime::WorkspaceAdmission(
        pool.clone(),
    )));
    let occupied = pool
        .try_acquire(
            Resources {
                readers: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let cancel = AtomicBool::new(false);
    let error = factory.try_open_reader_with_cancel(&cancel).err().unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock, "{error:?}");
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, 0);
    drop(occupied);
    let mut reader = factory.open_reader_with_cancel(&cancel).unwrap();
    assert_eq!(pool.snapshot().0.readers, 2);
    assert_eq!(pool.snapshot().0.handles, expected_handles);
    drop(factory);
    let mut digest = Sha256::new();
    let mut total = 0u64;
    let mut bytes = vec![0; 64 * 1024];
    loop {
        let count = reader.read(&mut bytes).unwrap();
        if count == 0 {
            break;
        }
        digest.update(&bytes[..count]);
        total += count as u64;
    }
    assert_eq!(total, expected_bytes);
    assert_eq!(hex::encode(digest.finalize()), expected_sha);
    assert_eq!(pool.snapshot().0.readers, 2);
    drop(reader);
    assert_eq!(pool.snapshot().0.readers, 0);
    assert_eq!(pool.snapshot().0.handles, 0);
    evidence_access::storage_pools::clear_mapping_cache();
    assert_eq!(pool.snapshot().0, Resources::default());
    drop(routing);
    drop(workspace);
}

#[test]
fn md_members_reject_impossible_reader_and_handle_limits_and_return_all_permits() {
    let fixture = Fixture::new(true);
    let factory = fixture.factory();
    let mut baseline = fixture.plan.open(&AtomicBool::new(false)).unwrap();
    let mut expected = Vec::new();
    baseline.read_to_end(&mut expected).unwrap();
    let oracle = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/mdraid/oracle.bin"),
    )
    .unwrap();
    assert_eq!(expected[..oracle.len()], oracle);
    assert!(expected[oracle.len()..].iter().all(|byte| *byte == 0));
    assert_eq!(expected.len() as u64, baseline.info().size);
    drop(baseline);
    reject_small_budget(&fixture, &factory);
    read_complete(
        factory,
        64,
        if cfg!(windows) { 4 } else { 2 },
        expected.len() as u64,
        &hex::encode(Sha256::digest(&expected)),
    );
}

#[test]
fn lvm_members_reject_impossible_reader_and_handle_limits_and_preserve_kernel_digest() {
    let fixture = Fixture::new(false);
    let factory = fixture.factory();
    let expected_handles = if cfg!(windows) { 4 } else { 2 };
    reject_small_budget(&fixture, &factory);
    read_complete(
        factory,
        64,
        expected_handles,
        80 * 1024 * 1024,
        "e8c4c41f356b5e202206ad532b467954e3fe3b5826de1f19f236c66f60849586",
    );
}

#[test]
fn prepared_lvm_factories_reuse_metadata_with_exact_combined_handle_budget() {
    let fixture = Fixture::new(false);
    let candidate = fixture.collection.logical_volume_candidates()[0].clone();
    let factory = fixture
        .collection
        .logical_volume_factory(&candidate)
        .unwrap();
    evidence_access::storage_pools::clear_mapping_cache();
    let expected_handles = if cfg!(windows) { 4 } else { 2 };
    read_complete(
        factory,
        expected_handles,
        expected_handles,
        80 * 1024 * 1024,
        "e8c4c41f356b5e202206ad532b467954e3fe3b5826de1f19f236c66f60849586",
    );
}

#[cfg(windows)]
#[test]
fn held_physical_file_rechecks_identity_and_denies_writers_until_drop() {
    use source_kernel::source_runtime::{physical_file_observation, HeldPhysicalFile};

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("held.raw");
    std::fs::write(&path, b"before").unwrap();
    let held = HeldPhysicalFile::open(&path).unwrap();
    let (metadata, identity) = physical_file_observation(&path).unwrap();
    for _ in 0..2 {
        let (current, observed) = held.observe().unwrap();
        assert_eq!(current.len(), metadata.len());
        assert_eq!(current.modified().unwrap(), metadata.modified().unwrap());
        assert_eq!(observed, identity);
    }
    assert_eq!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap_err()
            .raw_os_error(),
        Some(32),
    );
    drop(held);
    std::fs::write(&path, b"changed length").unwrap();
    let (after, _) = physical_file_observation(&path).unwrap();
    assert_ne!(after.len(), metadata.len());
}
