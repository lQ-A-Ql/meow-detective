use std::{
    fs::File,
    io::{Read, Seek},
    path::PathBuf,
};

use domain::structure::ByteRange;
use evidence_core::RawImageReader;
use fs_lvm::{read_plan::NativeLvReadTarget, LvmPool};
use sha2::{Digest, Sha256};

use super::*;
use crate::{
    datasource_service::LvmDiscoverySource,
    lvm::{
        plan::{segment_digest, LVM_ADAPTER_VERSION, LVM_POLICY_VERSION},
        LvmVolumePlan, LvmVolumeSourcePlan,
    },
    source_runtime::{content::capture, snapshot::SourceSnapshot},
};

#[test]
fn thin_range_plan_continues_with_the_admitted_metadata_device() {
    let workspace = tempfile::tempdir().unwrap();
    let compressed = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/thin/pv.raw.gz");
    let path = workspace.path().join("thin.raw");
    std::io::copy(
        &mut flate2::read::GzDecoder::new(File::open(compressed).unwrap()),
        &mut File::create(&path).unwrap(),
    )
    .unwrap();
    let kind = domain::DataSourceKind::Raw;
    let pool = LvmPool::discover(
        vec![Box::new(RawImageReader::open(&path).unwrap())],
        vec![0],
    )
    .unwrap();
    let index = pool
        .list_volumes()
        .iter()
        .position(|volume| volume.name == "thin")
        .unwrap();
    let volume = &pool.volume_group().logical_volumes[index];
    let canonical = path.canonicalize().unwrap();
    let content = capture(&canonical, &kind, &AtomicBool::new(false)).unwrap();
    let plan = LvmVolumePlan {
        schema_version: LvmVolumePlan::schema_version(),
        vg_uuid: pool.volume_group().id.clone(),
        vg_name: pool.volume_group().name.clone(),
        vg_seqno: pool.volume_group().seqno,
        vg_extent_size_sectors: pool.volume_group().extent_size,
        lv_uuid: volume.uuid.clone(),
        lv_name: volume.name.clone(),
        logical_size: volume.size_bytes,
        segment_sha256: segment_digest(pool.volume_group(), volume).unwrap(),
        sources: vec![LvmVolumeSourcePlan {
            source_path: canonical.to_string_lossy().into_owned(),
            source_kind: kind,
            pv_uuid: pool.volume_group().physical_volumes[0].uuid.clone(),
            offset: 0,
            content: content.into(),
        }],
        source_snapshot: SourceSnapshot::capture_images(&[LvmDiscoverySource::new(
            canonical,
            domain::DataSourceKind::Raw,
        )])
        .unwrap(),
        adapter_version: LVM_ADAPTER_VERSION.into(),
        policy_version: LVM_POLICY_VERSION.into(),
    };
    let mapping = plan_lvm_range(
        &plan,
        ByteRange::new(0, plan.logical_size).unwrap(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(mapping.native.thin_witness.is_some());
    let mut input = File::open(&plan.sources[0].source_path).unwrap();
    let mut digest = Sha256::new();
    for span in &mapping.native.spans {
        match &span.target {
            NativeLvReadTarget::PhysicalVolume { source_range, .. } => {
                input
                    .seek(std::io::SeekFrom::Start(source_range.start))
                    .unwrap();
                let mut bytes = vec![0; usize::try_from(source_range.length).unwrap()];
                input.read_exact(&mut bytes).unwrap();
                digest.update(bytes);
            }
            NativeLvReadTarget::Zero { .. } => {
                digest.update(vec![0; usize::try_from(span.logical_range.length).unwrap()]);
            }
        }
    }
    assert_eq!(
        hex::encode(digest.finalize()),
        "102d72659401e467c573ae25c7bc268b617345e16f7b9d23e5fb513f707d82a8"
    );
}
