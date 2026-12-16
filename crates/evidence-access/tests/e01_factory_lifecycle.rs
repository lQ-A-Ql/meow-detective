use domain::DataSourceKind;
use source_kernel::resources::clear_e01_reader_cache_for_case;
use source_kernel::resources::global_pool;
use source_kernel::resources::open_e01_reader_cached;
use source_kernel::resources::Resources;
use source_kernel::resources::MIB;
use std::{io::Read, sync::atomic::AtomicBool};

#[test]
fn case_factory_plan_remains_available_after_catalog_owner_releases_its_workspace() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("evidence.E01");
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/segmented");
    for index in 1..=4 {
        let compressed =
            std::fs::File::open(fixtures.join(format!("segmented.E{index:02}.gz"))).unwrap();
        std::io::copy(
            &mut flate2::read::GzDecoder::new(compressed),
            &mut std::fs::File::create(image_e01::segment_path(&path, index)).unwrap(),
        )
        .unwrap();
    }
    let case = uuid::Uuid::new_v4().to_string();
    let factory = evidence_access::source_runtime::factory::open_factory_for_case(
        &path,
        &DataSourceKind::E01,
        &AtomicBool::new(false),
        &case,
    )
    .unwrap();
    drop(factory);
    let workspace = global_pool()
        .bounded_scope(
            Resources {
                bytes: 256 * MIB,
                metadata: 32 * MIB,
                readers: 2,
                handles: 8,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let pool = workspace.pool();
    let routing = pool.enter();
    let mut first = open_e01_reader_cached(&path, &case).unwrap();
    let mut second = open_e01_reader_cached(&path, &case).unwrap();
    let mut bytes = [0; 4096];
    first.read_exact(&mut bytes).unwrap();
    assert!(bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| *byte == (index % 251) as u8));
    second.read_exact(&mut bytes).unwrap();
    assert!(bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| *byte == (index % 251) as u8));
    assert_eq!(pool.snapshot().0.readers, 2);
    clear_e01_reader_cache_for_case(&case);
    drop(first);
    drop(second);
    assert_eq!(pool.snapshot().0, Resources::default());
    drop(routing);
}
