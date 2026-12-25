use std::{
    io::Read,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use evidence_access::storage_pools::write_mdraid_descriptor;
use evidence_access::storage_pools::PreparedMdRaidFilesystem;

#[test]
fn prepared_native_md_filesystems_share_readers_with_only_64_mib_available() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let scratch = root.join("../../target/test-workspaces");
    std::fs::create_dir_all(&scratch).unwrap();
    let workspace = tempfile::tempdir_in(scratch).unwrap();
    let fixture = root.join("../../testdata/fixtures/public-small/mdraid");
    let mut paths = Vec::new();
    for index in 0..2 {
        let path = workspace.path().join(format!("member-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                std::fs::File::open(fixture.join(format!("raid0-ext4/member-{index}.raw.gz")))
                    .unwrap(),
            ),
            &mut std::fs::File::create(&path).unwrap(),
        )
        .unwrap();
        paths.push(path);
    }
    let plans = discover_mdraid_for_test(
        &paths
            .iter()
            .map(|source_path| {
                evidence_access::datasource_service::LvmDiscoverySource::new(
                    source_path,
                    domain::DataSourceKind::Raw.clone(),
                )
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(plans.len(), 1);
    let descriptor = write_mdraid_descriptor(workspace.path(), &plans[0]).unwrap();
    let prepared =
        Arc::new(PreparedMdRaidFilesystem::open(&descriptor, &AtomicBool::new(false)).unwrap());
    let candidate = prepared.probe().candidates[0].clone();
    let mut foreign = candidate.clone();
    foreign.offset += 512;
    assert!(prepared.filesystem(&foreign).is_err());
    let pool = source_kernel::resources::global_pool();
    let occupied = pool.snapshot().0.bytes;
    let permit = pool
        .try_acquire(
            source_kernel::resources::Resources {
                bytes: pool.limits().bytes - occupied - 64 * source_kernel::resources::MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let expected = std::fs::read(fixture.join("oracle.bin")).unwrap();
    std::thread::scope(|scope| {
        let handles = (0..4)
            .map(|_| {
                let prepared = prepared.clone();
                let candidate = candidate.clone();
                let expected = &expected;
                scope.spawn(move || {
                    let filesystem = prepared.filesystem(&candidate).unwrap();
                    let mut file = filesystem.open_file("evidence.bin").unwrap();
                    let mut bytes = Vec::new();
                    file.read_to_end(&mut bytes).unwrap();
                    assert_eq!(bytes, *expected);
                })
            })
            .collect::<Vec<_>>();
        for handle in handles {
            handle.join().unwrap();
        }
    });
    let filesystem = prepared.filesystem(&candidate).unwrap();
    drop(prepared);
    assert_eq!(
        filesystem.read_file_range("evidence.bin", 0, 128).unwrap(),
        expected[..128]
    );
    drop(filesystem);
    drop(permit);
    let prepared = PreparedMdRaidFilesystem::open(&descriptor, &AtomicBool::new(false)).unwrap();
    let candidate = prepared.probe().candidates[0].clone();
    let filesystem = prepared.filesystem(&candidate).unwrap();
    let mut descriptor_bytes = std::fs::read(&descriptor).unwrap();
    descriptor_bytes.push(b'\n');
    std::fs::write(&descriptor, descriptor_bytes).unwrap();
    assert!(prepared.filesystem(&candidate).is_err());
    assert!(filesystem.read_file_range("evidence.bin", 0, 128).is_err());
    let cancelled = AtomicBool::new(true);
    assert!(PreparedMdRaidFilesystem::open(&descriptor, &cancelled).is_err());
}

fn discover_mdraid_for_test(
    sources: &[evidence_access::datasource_service::LvmDiscoverySource],
) -> Result<
    Vec<evidence_access::storage_pools::MdRaidArrayPlan>,
    evidence_access::storage_pools::MdRaidPlanError,
> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let plan = evidence_access::datasource_service::ImageCollectionPlan::prepare(sources, &cancel)?;
    evidence_access::storage_pools::discover_mdraid_from_collection(&plan, &cancel)
}
