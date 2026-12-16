use super::*;
use persistence_source::staging::{
    MftFact, NtfsStagingRepo as Repo, StagingReadAccess, StagingSession, StagingWriteAccess,
};

fn setup(map: &HashMap<u64, (Option<u64>, String, bool)>) -> StagingSession {
    let stage = fixtures::in_memory().unwrap();
    Repo::begin(&stage, "source", 4).unwrap();
    let mut writer = stage.mft_writer().unwrap();
    for (id, (parent, name, dir)) in map {
        writer
            .insert(&MftFact {
                record_number: *id,
                parent_record: *parent,
                sequence_number: 7,
                name,
                is_directory: *dir,
                size: None,
                extension: None,
                deleted: false,
                hidden: false,
                system: false,
                read_only: false,
                archive: false,
                encrypted: false,
                created: None,
                modified: None,
                accessed: None,
                changed: None,
            })
            .unwrap();
    }
    drop(writer);
    stage
}

#[test]
fn parent_identity_rejects_reused_files_and_directory_sequences() {
    let stage = fixtures::in_memory().unwrap();
    let mut records = vec![
        fake_mft_record(5, 5, ".", true),
        fake_mft_record(36, 5, "thumbcache_idx.db", false),
        fake_deleted_mft_record(107154, 36, "Prefetch", true),
        fake_deleted_mft_record(131753, 107154, "TABTIP.pf", false),
        fake_mft_record(42, 5, "Users", true),
        fake_deleted_mft_record(43, 42, "NTUSER.DAT", false),
    ];
    records[1].sequence_number = 3;
    records[2].parent_sequence_number = 1;
    records[2].sequence_number = 2;
    records[3].parent_sequence_number = 1;
    records[4].sequence_number = 7;
    records[5].parent_sequence_number = 6;
    let mut catalog = stage_mft_records_for_test(&stage, &records, "source", 4);
    catalog
        .update_staging_paths(&stage, "source", 4, &AtomicBool::new(false), None)
        .unwrap();
    let paths = fixtures::ntfs_paths(&stage).unwrap();
    let path = |id| {
        &paths
            .iter()
            .find(|row| row.record_number == id)
            .unwrap()
            .path
    };
    assert_eq!(path(107154), "/$DeletedOrphans/107154-Prefetch");
    assert_eq!(path(131753), "/$DeletedOrphans/107154-Prefetch/TABTIP.pf");
    assert_eq!(path(43), "/$DeletedOrphans/43-NTUSER.DAT");
    Repo::tree_shape(&stage).unwrap();
}
#[test]
fn narrow_paths_keep_facts_and_exact_root_orphan_deleted_cycle_values() {
    let map = HashMap::from([
        (5, (None, "\\".into(), true)),
        (42, (Some(5), "Windows".into(), true)),
        (43, (Some(42), "a.txt".into(), false)),
        (100, (Some(999), "stray.txt".into(), false)),
        (101, (Some(999), "gone.txt".into(), false)),
        (200, (Some(201), "cycleA".into(), true)),
        (201, (Some(200), "cycleB".into(), true)),
    ]);
    let stage = setup(&map);
    fixtures::ntfs::reject_fact_path_updates(&stage).unwrap();
    let stats = update_mft_staging_paths_via_sqlite(
        &stage,
        "source",
        4,
        &map,
        &HashSet::from([101]),
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    assert_eq!(stats.updated_main_rows, 0);
    assert_eq!(stats.materialized_rows, 7);
    let actual: Vec<(u64, String, Option<u64>, u8)> = fixtures::ntfs_paths(&stage)
        .unwrap()
        .into_iter()
        .map(|row| (row.record_number, row.path, row.parent_record, row.status))
        .collect();
    assert_eq!(
        actual,
        vec![
            (5, "".into(), None, 0),
            (42, "Windows".into(), Some(5), 1),
            (43, "Windows/a.txt".into(), Some(42), 1),
            (100, "/$Unresolved/100-stray.txt".into(), Some(5), 3),
            (101, "/$DeletedOrphans/101-gone.txt".into(), Some(5), 2),
            (200, "/$Unresolved/201-cycleB/cycleA".into(), Some(201), 3),
            (201, "/$Unresolved/201-cycleB".into(), Some(200), 3)
        ]
    );
    assert_eq!(
        fixtures::ntfs_records(&stage)
            .unwrap()
            .into_iter()
            .find(|record| record.record_number == 100)
            .unwrap()
            .parent_record,
        Some(999)
    );
    assert!(validate_mft_staging_shape(&stage, "source", 4).is_err()); // cycles must not become Ready
}
#[test]
fn cancellation_during_narrow_insert_restores_the_previous_projection_and_marker() {
    let map = HashMap::from([
        (5, (None, "\\".into(), true)),
        (16, (Some(5), "a".into(), false)),
        (17, (Some(5), "b".into(), false)),
    ]);
    let stage = setup(&map);
    update_mft_staging_paths_via_sqlite(
        &stage,
        "source",
        4,
        &map,
        &HashSet::new(),
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    Repo::tree_shape(&stage).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    fixtures::ntfs::cancel_on_path_insert(&stage, 16, cancel.clone()).unwrap();
    assert!(matches!(
        update_mft_staging_paths_via_sqlite(
            &stage,
            "source",
            4,
            &map,
            &HashSet::new(),
            &cancel,
            None
        ),
        Err(ParallelEnumError::Cancelled)
    ));
    assert!(stage.is_autocommit());
    Repo::validate_paths(&stage).unwrap();
    assert_eq!(Repo::tree_shape(&stage).unwrap(), (3, 1, 0, 3));
    let file = fixtures::file(&stage, "mft:4:17").unwrap().unwrap();
    assert_eq!(file.name, "b");
}
#[test]
fn very_deep_ancestor_chain_is_bounded_and_never_publishes_partial_paths() {
    let mut map = HashMap::from([(5, (None, "\\".into(), true))]);
    for id in 100..70_100 {
        map.insert(
            id,
            (
                Some(if id == 70_099 { 5 } else { id + 1 }),
                "x".into(),
                true,
            ),
        );
    }
    let stage = setup(&map);
    let result = update_mft_staging_paths_via_sqlite(
        &stage,
        "source",
        4,
        &map,
        &HashSet::new(),
        &AtomicBool::new(false),
        None,
    );
    assert!(matches!(
        result,
        Err(ParallelEnumError::MftResourceLimit(_))
    ));
    assert_eq!(fixtures::ntfs_paths(&stage).unwrap().len(), 0);
    assert!(Repo::validate_paths(&stage).is_err());
}

#[test]
fn long_leaf_paths_stream_without_a_second_catalog_sized_path_cache() {
    let mut map = HashMap::from([(5, (None, "\\".into(), true))]);
    let long_name = "数据".repeat(100);
    for id in 100..2100 {
        map.insert(id, (Some(5), format!("{long_name}-{id}"), false));
    }
    let stage = setup(&map);
    let stats = update_mft_staging_paths_via_sqlite(
        &stage,
        "source",
        4,
        &map,
        &HashSet::new(),
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    assert_eq!(stats.materialized_rows, 2001);
    assert_eq!(stats.cached_parent_paths, 1);
    assert_eq!(stats.cached_parent_bytes, 0);
    let last = fixtures::ntfs_paths(&stage)
        .unwrap()
        .into_iter()
        .find(|row| row.record_number == 2099)
        .unwrap()
        .path;
    assert_eq!(last, format!("{long_name}-2099"));
    Repo::validate_paths(&stage).unwrap();
}
