#[path = "support/lvm_mapping_cold_snapshot_identity.rs"]
mod cold_snapshot_identity;
#[path = "support/lvm_mapping_prepared_pressure.rs"]
mod prepared_pressure;

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{atomic::AtomicBool, Mutex},
};

use domain::{structure::ByteRange, DataSourceKind};
use evidence_access::datasource_service::normalize_lvm_uuid_for_match;
use evidence_access::datasource_service::ImageCollectionPlan;
use evidence_access::datasource_service::LvmDiscoverySource;
use evidence_access::storage_pools::discover_volumes_from_collection;
use evidence_access::storage_pools::mapping_discovery_count;
use evidence_access::storage_pools::open_lvm_volume_reader;
use evidence_access::storage_pools::plan_lvm_range;
use evidence_access::storage_pools::LvmPlanError;
use evidence_access::storage_pools::LvmRangePlanError;
use evidence_access::storage_pools::LvmVolumePlan;
use fs_lvm::read_plan::NativeLvReadTarget;
use sha2::{Digest, Sha256};

const KERNEL_LV_SHA256: &str = "e8c4c41f356b5e202206ad532b467954e3fe3b5826de1f19f236c66f60849586";
static NATIVE_BUDGET: Mutex<()> = Mutex::new(());

struct NativeFixture {
    plan: LvmVolumePlan,
    _workspace: tempfile::TempDir,
}

fn native_fixture() -> NativeFixture {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-lvm-mapping-source-identity");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    let mut sources = Vec::new();
    for index in 0..2 {
        let path = workspace.path().join(format!("pv-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(fixture.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        sources.push(LvmDiscoverySource::new(path, DataSourceKind::Raw));
    }
    let cancel = AtomicBool::new(false);
    let collection = ImageCollectionPlan::prepare(&sources, &cancel).unwrap();
    let mut plans = discover_volumes_from_collection(&collection, &cancel).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = plans.pop().unwrap();
    assert_eq!(plan.logical_size, 80 * 1024 * 1024);
    assert_eq!(plan.sources.len(), 2);
    assert_ne!(
        normalize_lvm_uuid_for_match(&plan.sources[0].pv_uuid),
        normalize_lvm_uuid_for_match(&plan.sources[1].pv_uuid)
    );
    NativeFixture {
        plan,
        _workspace: workspace,
    }
}

fn assert_reader_rejected(plan: &LvmVolumePlan) {
    let error = open_lvm_volume_reader(plan, &AtomicBool::new(false))
        .err()
        .expect("inconsistent PV source identity must be rejected");
    let LvmPlanError::Io(error) = error else {
        panic!("expected an I/O identity error, got {error:?}");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

fn assert_plan_rejected(plan: &LvmVolumePlan) {
    let error = plan_lvm_range(
        plan,
        ByteRange::new(0, plan.logical_size).unwrap(),
        &AtomicBool::new(false),
    )
    .err()
    .expect("range plans must reject inconsistent PV source identity");
    let LvmRangePlanError::Plan(LvmPlanError::Io(error)) = error else {
        panic!("expected an I/O identity error, got {error:?}");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

fn hash_reader(reader: &mut dyn Read) -> (u64, String) {
    let mut total = 0u64;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = reader.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        total += count as u64;
        digest.update(&buffer[..count]);
    }
    (total, hex::encode(digest.finalize()))
}

#[test]
fn swapped_native_pv_declarations_are_rejected_by_readers_and_range_plans() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = native_fixture();
    let mut changed = fixture.plan.clone();
    let first_uuid = changed.sources[0].pv_uuid.clone();
    changed.sources[0].pv_uuid = changed.sources[1].pv_uuid.clone();
    changed.sources[1].pv_uuid = first_uuid;
    let discoveries = mapping_discovery_count();
    assert_reader_rejected(&changed);
    assert_plan_rejected(&changed);
    assert_eq!(mapping_discovery_count(), discoveries);
}

#[test]
fn empty_normalized_uuid_and_invalid_native_label_offsets_are_rejected() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = native_fixture();
    let discoveries = mapping_discovery_count();
    let mut empty = fixture.plan.clone();
    empty.sources[0].pv_uuid.clear();
    assert!(matches!(
        open_lvm_volume_reader(&empty, &AtomicBool::new(false)),
        Err(LvmPlanError::InvalidContentIdentity)
    ));
    assert!(matches!(
        plan_lvm_range(
            &empty,
            ByteRange::new(0, empty.logical_size).unwrap(),
            &AtomicBool::new(false)
        ),
        Err(LvmRangePlanError::Plan(
            LvmPlanError::InvalidContentIdentity
        ))
    ));
    for declaration in [" ", "---"] {
        let mut changed = fixture.plan.clone();
        changed.sources[0].pv_uuid = declaration.into();
        assert_reader_rejected(&changed);
        assert_plan_rejected(&changed);
    }
    for offset in [u64::MAX, fixture.plan.sources[0].content.logical_size()] {
        let mut changed = fixture.plan.clone();
        changed.sources[0].offset = offset;
        assert_reader_rejected(&changed);
        assert_plan_rejected(&changed);
    }
    assert_eq!(mapping_discovery_count(), discoveries);
}

#[test]
fn cached_reopen_rejects_changed_pv_with_preserved_size_and_mtime() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = native_fixture();
    let cancel = AtomicBool::new(false);
    drop(open_lvm_volume_reader(&fixture.plan, &cancel).unwrap());
    let discoveries = mapping_discovery_count();
    let target = &fixture.plan.sources[0].source_path;
    let replacement = &fixture.plan.sources[1].source_path;
    let before = std::fs::metadata(target).unwrap();
    assert_eq!(before.len(), std::fs::metadata(replacement).unwrap().len());
    let mut changed = File::options().write(true).open(target).unwrap();
    assert_eq!(
        std::io::copy(&mut File::open(replacement).unwrap(), &mut changed).unwrap(),
        before.len()
    );
    changed.sync_all().unwrap();
    changed
        .set_times(std::fs::FileTimes::new().set_modified(before.modified().unwrap()))
        .unwrap();
    drop(changed);
    let after = std::fs::metadata(target).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
    assert_reader_rejected(&fixture.plan);
    assert_plan_rejected(&fixture.plan);
    assert_eq!(mapping_discovery_count(), discoveries);
}

#[test]
fn native_initial_discovery_and_cache_reopen_preserve_the_complete_kernel_byte_oracle() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = native_fixture();
    let mut plan = fixture.plan.clone();
    for source in &mut plan.sources {
        let original = &source.pv_uuid;
        source.pv_uuid = if original.contains('-') {
            original.replace('-', "")
        } else {
            assert_eq!(original.len(), 32);
            format!(
                "{}-{}-{}-{}-{}-{}-{}",
                &original[..6],
                &original[6..10],
                &original[10..14],
                &original[14..18],
                &original[18..22],
                &original[22..26],
                &original[26..],
            )
        };
    }
    let discoveries = mapping_discovery_count();
    let cancel = AtomicBool::new(false);
    for _ in 0..2 {
        let mut reader = open_lvm_volume_reader(&plan, &cancel).unwrap();
        let (length, digest) = hash_reader(&mut *reader);
        assert_eq!(length, plan.logical_size);
        assert_eq!(digest, KERNEL_LV_SHA256);
        assert_eq!(mapping_discovery_count(), discoveries + 1);
    }
    let mapping = plan_lvm_range(
        &plan,
        ByteRange::new(0, plan.logical_size).unwrap(),
        &cancel,
    )
    .unwrap();
    assert_eq!(mapping.native.spans.len(), 2);
    let mut digest = Sha256::new();
    let mut position = 0;
    for span in &mapping.native.spans {
        assert_eq!(span.logical_range.start, position);
        let NativeLvReadTarget::PhysicalVolume {
            pv_uuid,
            source_range,
            ..
        } = &span.target
        else {
            panic!("native linear LV must retain its physical source");
        };
        let mut sources = plan.sources.iter().filter(|source| {
            normalize_lvm_uuid_for_match(&source.pv_uuid) == normalize_lvm_uuid_for_match(pv_uuid)
        });
        let source = sources.next().unwrap();
        assert!(sources.next().is_none());
        let mut reader = File::open(&source.source_path).unwrap();
        let actual = fs_lvm::parse_pv_label(&mut reader, source.offset).unwrap();
        assert_eq!(
            normalize_lvm_uuid_for_match(&actual.pv_uuid),
            normalize_lvm_uuid_for_match(pv_uuid)
        );
        reader.seek(SeekFrom::Start(source_range.start)).unwrap();
        let mut selected = reader.take(source_range.length);
        let read = std::io::copy(&mut selected, &mut DigestWriter(&mut digest)).unwrap();
        assert_eq!(read, span.logical_range.length);
        position += read;
    }
    assert_eq!(position, plan.logical_size);
    assert_eq!(hex::encode(digest.finalize()), KERNEL_LV_SHA256);
    assert_eq!(mapping_discovery_count(), discoveries + 1);
}

struct DigestWriter<'a>(&'a mut Sha256);

impl std::io::Write for DigestWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
