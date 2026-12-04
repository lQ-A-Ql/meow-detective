use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use evidence_core::RawImageReader;
use fs_lvm::{
    read_plan::{
        plan_mapped_volume_read_with_limits, NativeLvRange, NativeLvReadPlan,
        NativeLvReadPlanError, NativeLvReadPlanLimits, NativeLvReadTarget, NativeZeroReason,
    },
    LvmError, LvmPool,
};
use sha2::{Digest, Sha256};

fn plan_mapped_volume_read(
    volume_group: &fs_lvm::metadata::VolumeGroup,
    volume: &fs_lvm::metadata::LvMeta,
    pv_data_offsets: &[(String, u64)],
    requested: NativeLvRange,
) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
    plan_mapped_volume_read_with_limits(
        volume_group,
        volume,
        pv_data_offsets,
        requested,
        NativeLvReadPlanLimits::STANDARD,
    )
}

const THIN_BYTES: u64 = 16 * 1024 * 1024;
const NATIVE_SHA256: &str = "102d72659401e467c573ae25c7bc268b617345e16f7b9d23e5fb513f707d82a8";

fn workspace() -> tempfile::TempDir {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/g05-thin-read-plan-tests");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn fixture(name: &str, root: &Path) -> PathBuf {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/thin")
        .join(format!("{name}.raw.gz"));
    let path = root.join(format!("{name}.raw"));
    std::io::copy(
        &mut flate2::read::GzDecoder::new(File::open(fixture).unwrap()),
        &mut File::create(&path).unwrap(),
    )
    .unwrap();
    path
}

fn pool(path: &Path) -> (LvmPool, usize) {
    let pool =
        LvmPool::discover(vec![Box::new(RawImageReader::open(path).unwrap())], vec![0]).unwrap();
    let index = pool
        .list_volumes()
        .iter()
        .position(|volume| volume.name == "thin")
        .unwrap();
    (pool, index)
}

fn reconstruct(plan: &NativeLvReadPlan, path: &Path) -> Vec<u8> {
    let mut actual = vec![0xa5; usize::try_from(plan.requested.length).unwrap()];
    let mut file = File::open(path).unwrap();
    let mut cursor = plan.requested.start;
    for span in &plan.spans {
        assert_eq!(span.logical_range.start, cursor);
        assert_ne!(span.logical_range.length, 0);
        assert_eq!(span.lv_path[0].lv_uuid, plan.lv_uuid);
        assert_eq!(span.lv_path[0].range, span.logical_range);
        let start = usize::try_from(cursor - plan.requested.start).unwrap();
        let end = start + usize::try_from(span.logical_range.length).unwrap();
        match &span.target {
            NativeLvReadTarget::PhysicalVolume {
                pv_index,
                pv_uuid,
                source_range,
            } => {
                assert_eq!(*pv_index, 0);
                assert!(!pv_uuid.is_empty());
                assert_eq!(source_range.length, span.logical_range.length);
                file.seek(SeekFrom::Start(source_range.start)).unwrap();
                file.read_exact(&mut actual[start..end]).unwrap();
            }
            NativeLvReadTarget::Zero {
                reason: NativeZeroReason::UnmappedThinBlock,
            } => actual[start..end].fill(0),
        }
        cursor = span.logical_range.end().unwrap();
    }
    assert_eq!(cursor, plan.requested.end().unwrap());
    actual
}

#[test]
fn native_thin_plan_reconstructs_the_complete_kernel_oracle_and_reader() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    let plan = pool
        .plan_volume_read(index, NativeLvRange::new(0, THIN_BYTES).unwrap())
        .unwrap();
    let actual = reconstruct(&plan, &path);
    assert_eq!(hex::encode(Sha256::digest(&actual)), NATIVE_SHA256);
    let mut expected = Vec::new();
    pool.open_volume_reader(index)
        .unwrap()
        .read_to_end(&mut expected)
        .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(hex::encode(Sha256::digest(&expected)), NATIVE_SHA256);
    let witness = plan.thin_witness.as_ref().unwrap();
    assert_eq!(witness.transaction_id, 1);
    assert_eq!(witness.device_id, 1);
    assert_eq!(witness.device_transaction_id, 0);
    assert_eq!(witness.mapped_blocks, 9);
    assert_eq!(witness.data_block_size, 65536);
    assert_ne!(witness.mapping_root, 0);
    assert_ne!(witness.details_root, 0);
    assert!(!witness.metadata_spans.is_empty());
    assert!(witness.metadata_spans.iter().all(|span| {
        span.lv_path[0].lv_uuid == witness.metadata_lv_uuid
            && matches!(
                span.target,
                NativeLvReadTarget::PhysicalVolume { pv_index: 0, .. }
            )
    }));
    assert!(plan
        .spans
        .iter()
        .filter(|span| matches!(span.target, NativeLvReadTarget::PhysicalVolume { .. }))
        .all(|span| span.lv_path[1].lv_uuid == witness.data_lv_uuid));
    assert_eq!(plan, pool.plan_volume_read(index, plan.requested).unwrap());
}

#[test]
fn native_unaligned_mapping_hole_and_second_allocation_ranges_match_the_reader() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    let mut reader = pool.open_volume_reader(index).unwrap();
    for requested in [
        NativeLvRange::new(0, 65537).unwrap(),
        NativeLvRange::new(262143, 65539).unwrap(),
        NativeLvRange::new(4 * 1024 * 1024 + 17, 8193).unwrap(),
        NativeLvRange::new(8392703, 262147).unwrap(),
        NativeLvRange::new(THIN_BYTES - 3, 3).unwrap(),
    ] {
        let plan = pool.plan_volume_read(index, requested).unwrap();
        let actual = reconstruct(&plan, &path);
        let mut expected = vec![0; requested.length as usize];
        reader.seek(SeekFrom::Start(requested.start)).unwrap();
        reader.read_exact(&mut expected).unwrap();
        assert_eq!(actual, expected);
    }
}

#[test]
fn native_sparse_holes_require_a_verified_metadata_witness() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    let requested = NativeLvRange::new(4 * 1024 * 1024 + 17, 8193).unwrap();
    let plan = pool.plan_volume_read(index, requested).unwrap();
    assert_eq!(plan.spans.len(), 1);
    assert!(matches!(
        plan.spans[0].target,
        NativeLvReadTarget::Zero {
            reason: NativeZeroReason::UnmappedThinBlock
        },
    ));
    assert!(reconstruct(&plan, &path).iter().all(|byte| *byte == 0));
    assert!(!plan
        .thin_witness
        .as_ref()
        .unwrap()
        .metadata_spans
        .is_empty());
}

#[test]
fn metadata_only_plan_returns_an_exact_dependency_and_continuation() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    let requested = NativeLvRange::new(65533, 8197).unwrap();
    let metadata_only = pool.metadata_plan();
    let error = metadata_only
        .plan_volume_read(index, requested)
        .unwrap_err();
    let NativeLvReadPlanError::MetadataReadRequired { demand } = error else {
        panic!("thin metadata-only planning must declare its native metadata demand");
    };
    assert_eq!(demand.continuation.requested, requested);
    assert_eq!(demand.continuation.volume_index, index);
    assert_eq!(demand.continuation.vg_uuid, pool.volume_group().id);
    assert_eq!(demand.continuation.vg_seqno, pool.volume_group().seqno);
    assert_eq!(demand.continuation.lv_uuid, pool.list_volumes()[index].uuid);
    assert_eq!(demand.expected_transaction_id, 1);
    assert_eq!(demand.device_id, 1);
    assert_eq!(demand.metadata_view.requested.start, 0);
    assert_eq!(demand.metadata_view.requested.length, 4 * 1024 * 1024);
    assert!(demand.metadata_view.thin_witness.is_none());
    assert!(!demand.metadata_view.spans.is_empty());
    assert!(demand
        .metadata_view
        .spans
        .iter()
        .all(|span| matches!(span.target, NativeLvReadTarget::PhysicalVolume { .. })));
    let metadata_bytes = reconstruct(&demand.metadata_view, &path);
    let metadata_path = fixture("metadata", root.path());
    assert_eq!(metadata_bytes, std::fs::read(metadata_path).unwrap());
    let actual = pool.plan_volume_read(index, requested).unwrap();
    assert_eq!(
        actual,
        pool.continue_thin_volume_read(&demand, NativeLvReadPlanLimits::STANDARD)
            .unwrap()
    );
    let mut transaction_changed = (*demand).clone();
    transaction_changed.expected_transaction_id += 1;
    let mut source_changed = (*demand).clone();
    source_changed.metadata_view.spans[0].lv_path[0].lv_uuid = "another-metadata".into();
    let mut version_changed = (*demand).clone();
    version_changed.continuation.vg_seqno += 1;
    for changed in [transaction_changed, source_changed, version_changed] {
        assert!(matches!(
            pool.continue_thin_volume_read(&changed, NativeLvReadPlanLimits::STANDARD),
            Err(NativeLvReadPlanError::ThinContinuationChanged),
        ));
    }
    let witness = actual.thin_witness.unwrap();
    assert_eq!(witness.pool_lv_uuid, demand.pool_lv_uuid);
    assert_eq!(witness.data_lv_uuid, demand.data_lv_uuid);
    assert_eq!(witness.metadata_lv_uuid, demand.metadata_view.lv_uuid);
}

#[test]
fn native_transaction_conflict_cannot_create_data_or_zero_spans() {
    let root = workspace();
    let path = fixture("pv-transaction-conflict", root.path());
    let (pool, index) = pool(&path);
    for requested in [
        NativeLvRange::new(0, 1).unwrap(),
        NativeLvRange::new(4 * 1024 * 1024, 8192).unwrap(),
    ] {
        assert!(matches!(
            pool.plan_volume_read(index, requested),
            Err(NativeLvReadPlanError::Native(
                LvmError::ThinPoolTransactionMismatch {
                    expected: 1,
                    actual: 2
                }
            )),
        ));
    }
}

#[test]
fn thin_snapshot_dependencies_are_refused_before_a_metadata_demand_is_returned() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    for external in [false, true] {
        let mut group = pool.volume_group().clone();
        let dependencies = &mut group.logical_volumes[index].segments[0].dependencies;
        if external {
            dependencies.external_origin = Some("unknown-snapshot-origin".into());
        } else {
            dependencies.origin = Some("unknown-snapshot-origin".into());
        }
        assert!(matches!(
            plan_mapped_volume_read(
                &group,
                &group.logical_volumes[index],
                pool.physical_volume_data_offsets(),
                NativeLvRange::new(0, 1).unwrap(),
            ),
            Err(NativeLvReadPlanError::Unsupported { feature, .. })
                if feature.contains("unknown-snapshot-origin"),
        ));
    }
}

#[test]
fn native_thin_range_validation_precedes_metadata_access() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    for requested in [
        NativeLvRange::new(THIN_BYTES, 1).unwrap(),
        NativeLvRange::new(THIN_BYTES + 1, 0).unwrap(),
    ] {
        assert!(matches!(
            pool.plan_volume_read(index, requested),
            Err(NativeLvReadPlanError::OutOfBounds),
        ));
        assert!(matches!(
            pool.metadata_plan().plan_volume_read(index, requested),
            Err(NativeLvReadPlanError::OutOfBounds),
        ));
    }
    let empty = pool
        .plan_volume_read(index, NativeLvRange::new(THIN_BYTES, 0).unwrap())
        .unwrap();
    assert!(empty.spans.is_empty());
    assert!(empty.thin_witness.is_some());
    assert!(matches!(
        pool.plan_volume_read(
            index,
            NativeLvRange {
                start: u64::MAX,
                length: 1
            }
        ),
        Err(NativeLvReadPlanError::RangeOverflow),
    ));
}

#[test]
fn metadata_reads_and_expanded_chunks_share_bounded_plan_limits() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    let requested = NativeLvRange::new(0, THIN_BYTES).unwrap();
    assert!(matches!(
        pool.plan_volume_read_with_limits(
            index,
            requested,
            NativeLvReadPlanLimits {
                max_visits: 32,
                max_spans: 65536
            }
        ),
        Err(NativeLvReadPlanError::TraversalLimit { required, limit: 32 }) if required > 32
    ));
    assert!(matches!(
        pool.plan_volume_read_with_limits(
            index,
            requested,
            NativeLvReadPlanLimits {
                max_visits: 1048576,
                max_spans: 1
            }
        ),
        Err(NativeLvReadPlanError::SpanLimit {
            required: 2,
            limit: 1
        }),
    ));
    assert!(matches!(
        pool.plan_volume_read_with_limits(
            index,
            requested,
            NativeLvReadPlanLimits {
                max_visits: 0,
                max_spans: 1
            }
        ),
        Err(NativeLvReadPlanError::InvalidLimits),
    ));
}

#[test]
fn native_metadata_checksum_damage_prevents_even_a_hole_plan() {
    let root = workspace();
    let path = fixture("pv", root.path());
    let (pool, index) = pool(&path);
    let requested = NativeLvRange::new(4 * 1024 * 1024 + 17, 8193).unwrap();
    let NativeLvReadPlanError::MetadataReadRequired { demand } = pool
        .metadata_plan()
        .plan_volume_read(index, requested)
        .unwrap_err()
    else {
        panic!("thin metadata dependency must be explicit");
    };
    let superblock = demand
        .metadata_view
        .spans
        .iter()
        .find(|span| span.logical_range.start == 0)
        .unwrap();
    let NativeLvReadTarget::PhysicalVolume { source_range, .. } = superblock.target else {
        panic!("thin metadata must come from native physical bytes");
    };
    let offset = source_range.start + 44;
    let mut file = File::options().read(true).write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    let mut byte = [0];
    file.read_exact(&mut byte).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(&[byte[0] ^ 0x80]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert!(matches!(
        pool.plan_volume_read(index, requested),
        Err(NativeLvReadPlanError::Native(LvmError::ThinChecksum {
            block: 0,
            ..
        })),
    ));
}
