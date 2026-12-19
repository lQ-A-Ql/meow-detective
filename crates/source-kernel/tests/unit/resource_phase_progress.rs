use super::*;

fn standard_pool() -> ResourcePool {
    ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        metadata: 1536 * MIB,
        readers: 4,
        handles: 16,
        catalogs: 2,
        ..Default::default()
    })
}

fn open_plan(pool: ResourcePool) -> std::io::Result<image_e01::E01OpenPlan> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    crate::source_runtime::open_e01_plan(
        &path,
        Some(&AtomicBool::new(false)),
        None,
        crate::source_runtime::ResourceRoute::for_pool(pool),
    )
}

fn enumeration_request() -> Resources {
    // Model the retained demand of this test's catalog stage.
    Resources {
        bytes: TEST_CATALOG_DEMAND,
        catalogs: 1,
        ..Default::default()
    }
}

#[test]
fn phase_owned_two_e01_tasks_overlap_enumeration_without_a_whole_job_floor() {
    use std::io::Read;
    let root = standard_pool();
    let first = root.bounded_scope(root.static_limits(), None).unwrap();
    let second = root.bounded_scope(root.static_limits(), None).unwrap();
    let first_plan = open_plan(first.pool()).unwrap();
    let second_plan = open_plan(second.pool()).unwrap();
    let metadata = first_plan.metadata_bytes() + second_plan.metadata_bytes();
    assert_eq!(root.snapshot().0.bytes, metadata);
    let first_stage = first
        .pool()
        .allocation_unit(enumeration_request(), &AtomicBool::new(false))
        .unwrap();
    let second_stage = second
        .pool()
        .allocation_unit(enumeration_request(), &AtomicBool::new(false))
        .unwrap();
    let mut first_reader = first_plan.open_reader().unwrap();
    let mut second_reader = second_plan.open_reader().unwrap();
    assert_eq!(root.snapshot().0.catalogs, 2);
    assert_eq!(root.snapshot().0.readers, 2);
    assert_eq!(
        root.snapshot().0.bytes,
        metadata
            + 2 * TEST_CATALOG_DEMAND
            + first_plan.reader_memory_bound()
            + second_plan.reader_memory_bound()
    );
    assert!(root.snapshot().0.bytes < 1536 * MIB);
    assert!(root.snapshot().1.bytes <= 1536 * MIB);
    let mut bytes = [0; 32];
    first_reader.read_exact(&mut bytes).unwrap();
    second_reader.read_exact(&mut bytes).unwrap();
    drop((
        first_stage,
        second_stage,
        first_reader,
        second_reader,
        first_plan,
        second_plan,
        first,
        second,
    ));
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn phase_owned_task_keeps_stage_backpressure_and_retries_after_real_release() {
    let root = standard_pool();
    let first = root.bounded_scope(root.static_limits(), None).unwrap();
    let second = root.bounded_scope(root.static_limits(), None).unwrap();
    let first_plan = open_plan(first.pool()).unwrap();
    let second_plan = open_plan(second.pool()).unwrap();
    let outside_bytes =
        root.static_limits().bytes - root.snapshot().0.bytes - TEST_CATALOG_DEMAND * 3 / 2;
    let outside = root
        .acquire(
            Resources {
                bytes: outside_bytes,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let first_stage = first
        .pool()
        .allocation_unit(enumeration_request(), &AtomicBool::new(false))
        .unwrap();
    assert!(matches!(
        second
            .pool()
            .allocation_unit(enumeration_request(), &AtomicBool::new(false)),
        Err(ResourceError::Busy)
    ));
    assert_eq!(
        second.pool().snapshot().0.bytes,
        second_plan.metadata_bytes()
    );
    drop(first_stage);
    let second_stage = second
        .pool()
        .allocation_unit(enumeration_request(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(root.snapshot().0.catalogs, 1);
    drop((
        outside,
        second_stage,
        first_plan,
        second_plan,
        first,
        second,
    ));
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn phase_owned_failed_e01_preparation_releases_the_parse_reservation() {
    let root = standard_pool();
    let task = root.bounded_scope(root.static_limits(), None).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("invalid.E01");
    std::fs::write(&path, b"invalid public synthetic E01").unwrap();
    assert!(crate::source_runtime::open_e01_plan(
        &path,
        Some(&AtomicBool::new(false)),
        None,
        crate::source_runtime::ResourceRoute::for_pool(task.pool()),
    )
    .is_err());
    assert_eq!(root.snapshot().0, Resources::default());
    assert!(root.snapshot().1.bytes <= 1536 * MIB);
}
