use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use domain::DataSourceKind;
use evidence_access::datasource_service::{ImageCollectionPlan, LvmDiscoverySource};
use source_kernel::resources::global_pool;
use source_kernel::resources::Resources;
use source_kernel::resources::MIB;

#[test]
fn native_collection_lvm_reuses_prepared_sources_under_import_memory_pressure() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let scratch = root.join("../../target/test-workspaces");
    std::fs::create_dir_all(&scratch).unwrap();
    let workspace = tempfile::tempdir_in(scratch).unwrap();
    let fixture = root.join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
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
    let plan = Arc::new(ImageCollectionPlan::prepare(&sources, &cancel).unwrap());
    let candidate = plan.logical_volume_candidates()[0].clone();
    let identity = candidate.lvm_identity.as_ref().unwrap();
    let expected = {
        let mut reader = plan
            .open_verified_lvm_reader(identity, None, &cancel)
            .unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        bytes
    };
    assert!(!expected.is_empty());
    let occupied = global_pool().snapshot().0.bytes;
    let reservation = global_pool()
        .try_acquire(
            Resources {
                bytes: global_pool().limits().bytes - occupied - 64 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let mut direct = plan
        .open_verified_lvm_reader(identity, None, &cancel)
        .unwrap();
    let factory = plan.logical_volume_factory(&candidate).unwrap();
    let mut first = factory.open_reader_with_cancel(&cancel).unwrap();
    let mut second = factory.open_reader_with_cancel(&cancel).unwrap();
    drop(factory);
    drop(plan);
    for reader in [&mut direct, &mut first, &mut second] {
        reader.seek(SeekFrom::Start(0)).unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, expected);
    }
    drop(reservation);
}
