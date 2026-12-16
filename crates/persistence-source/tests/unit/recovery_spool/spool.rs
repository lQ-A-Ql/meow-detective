use domain::DataSourceId;
use tempfile::TempDir;

use super::super::{
    RecoverySpoolError, RocksdbRecoverySpool, SpoolPointInput, SpoolProvenance, SpoolRangeInput,
    SpoolSourceKind, MAX_POINT_MUTATIONS, MAX_RANGE_TOMBSTONES, MAX_RAW_BYTES,
    MAX_RESIDENT_RANGE_BYTES,
};

fn provenance(source_kind: SpoolSourceKind, file_number: u64) -> SpoolProvenance {
    SpoolProvenance {
        source_kind,
        file_number,
        level: (source_kind == SpoolSourceKind::Sst).then_some(2),
        physical_offset: 4096,
        primary_ordinal: 3,
        secondary_ordinal: 4,
    }
}

#[test]
fn stores_sorted_point_groups_and_ranges_inside_case_staging() {
    let case = TempDir::new().expect("case root");
    let data_source_id = DataSourceId("source-a".to_string());
    let mut spool =
        RocksdbRecoverySpool::create(case.path(), &data_source_id).expect("create spool");
    let path = spool.path.clone();
    assert!(path.starts_with(case.path().join("staging/source-a")));

    spool
        .insert_point(SpoolPointInput {
            column_family_id: 1,
            user_key: b"key-b",
            sequence: 5,
            value_type: 1,
            value: b"five",
            provenance: provenance(SpoolSourceKind::Sst, 10),
        })
        .expect("insert point");
    spool
        .insert_point(SpoolPointInput {
            column_family_id: 1,
            user_key: b"key-a",
            sequence: 7,
            value_type: 2,
            value: b"seven",
            provenance: provenance(SpoolSourceKind::Wal, 11),
        })
        .expect("insert newer point");
    spool
        .insert_point(SpoolPointInput {
            column_family_id: 1,
            user_key: b"key-a",
            sequence: 6,
            value_type: 1,
            value: b"six",
            provenance: provenance(SpoolSourceKind::Sst, 12),
        })
        .expect("insert older point");
    spool
        .insert_range(SpoolRangeInput {
            column_family_id: 1,
            start_key: b"key-a",
            end_key: b"key-z",
            sequence: 4,
            provenance: provenance(SpoolSourceKind::Wal, 13),
        })
        .expect("insert range");
    spool.seal().expect("seal spool");

    let mut groups = Vec::new();
    spool
        .visit_point_groups(|group| {
            groups.push(
                group
                    .iter()
                    .map(|point| (point.user_key.clone(), point.sequence))
                    .collect::<Vec<_>>(),
            );
            Ok::<(), RecoverySpoolError>(())
        })
        .expect("visit groups");
    assert_eq!(
        groups,
        vec![
            vec![(b"key-a".to_vec(), 7), (b"key-a".to_vec(), 6)],
            vec![(b"key-b".to_vec(), 5)],
        ]
    );
    let ranges = spool.load_ranges().expect("load ranges");
    assert_eq!(ranges.len(), 1);
    assert_eq!(spool.point_count(), 3);
    assert_eq!(spool.range_count(), 1);
    assert_eq!(spool.merge_count(), 1);
    assert_eq!(spool.raw_bytes(), 37);

    drop(spool);
    assert!(!path.exists(), "temporary raw KV spool must be deleted");
}

#[test]
fn rejects_duplicate_sequences_and_discards_unsealed_output() {
    let case = TempDir::new().expect("case root");
    let data_source_id = DataSourceId("source-b".to_string());
    let mut spool =
        RocksdbRecoverySpool::create(case.path(), &data_source_id).expect("create spool");
    let path = spool.path.clone();
    for value_type in [1, 2] {
        let result = spool.insert_point(SpoolPointInput {
            column_family_id: 0,
            user_key: b"same",
            sequence: 9,
            value_type,
            value: b"value",
            provenance: provenance(SpoolSourceKind::Sst, u64::from(value_type) + 1),
        });
        if value_type == 1 {
            result.expect("first point");
        } else {
            assert!(result.is_err(), "same sequence must be ambiguous");
        }
    }
    drop(spool);
    assert!(!path.exists(), "failed spool must be deleted");
}

#[test]
fn preserves_empty_range_tombstones_as_legal_no_ops() {
    let case = TempDir::new().expect("case root");
    let data_source_id = DataSourceId("source-empty-range".to_string());
    let mut spool =
        RocksdbRecoverySpool::create(case.path(), &data_source_id).expect("create spool");
    spool
        .insert_range(SpoolRangeInput {
            column_family_id: 1,
            start_key: b"same",
            end_key: b"same",
            sequence: 12,
            provenance: provenance(SpoolSourceKind::Wal, 20),
        })
        .expect("insert empty range tombstone");
    spool.seal().expect("seal spool");

    let ranges = spool.load_ranges().expect("load ranges");
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].start_key, ranges[0].end_key);
}

#[test]
fn rejects_ranges_that_exceed_the_resident_byte_budget() {
    let case = TempDir::new().expect("case root");
    let data_source_id = DataSourceId("source-range-budget".to_string());
    let mut spool =
        RocksdbRecoverySpool::create(case.path(), &data_source_id).expect("create spool");
    spool.range_bytes = MAX_RESIDENT_RANGE_BYTES;

    let error = spool
        .insert_range(SpoolRangeInput {
            column_family_id: 1,
            start_key: b"a",
            end_key: b"b",
            sequence: 12,
            provenance: provenance(SpoolSourceKind::Sst, 20),
        })
        .expect_err("resident range-byte budget must be enforced before insertion");

    assert!(error.to_string().contains("resident range-byte limit"));
    assert_eq!(spool.range_count(), 0);
    assert_eq!(spool.raw_bytes(), 0);
}

#[test]
fn rejects_reads_before_sealing_and_mutations_after_sealing() {
    let case = TempDir::new().expect("case root");
    let mut spool = RocksdbRecoverySpool::create(case.path(), &DataSourceId("sealed".into()))
        .expect("create spool");
    assert!(spool.reader().is_err());
    assert!(spool.load_ranges().is_err());
    assert!(spool.point_column_family_ids().is_err());
    assert!(spool
        .visit_point_groups(|_| Ok::<(), RecoverySpoolError>(()))
        .is_err());
    spool.seal().expect("seal spool");
    assert!(spool.seal().is_err());
    assert!(spool.insert_point(point_input(0, b"key", 1)).is_err());
    assert!(spool.insert_range(range_input(1)).is_err());
    assert_eq!(spool.point_count(), 0);
    assert_eq!(spool.range_count(), 0);
    assert_eq!(spool.raw_bytes(), 0);
    assert!(spool.reader().is_ok());
}

#[test]
fn rejects_point_range_and_raw_byte_limits_before_writing() {
    let case = TempDir::new().expect("case root");
    let mut spool = RocksdbRecoverySpool::create(case.path(), &DataSourceId("limits".into()))
        .expect("create spool");
    spool.point_count = MAX_POINT_MUTATIONS;
    assert!(matches!(
        spool.insert_point(point_input(0, b"key", 1)),
        Err(RecoverySpoolError::Unsupported(_))
    ));
    spool.point_count = 0;
    spool.range_count = MAX_RANGE_TOMBSTONES;
    assert!(matches!(
        spool.insert_range(range_input(1)),
        Err(RecoverySpoolError::Unsupported(_))
    ));
    spool.range_count = 0;
    spool.raw_bytes = MAX_RAW_BYTES;
    assert!(matches!(
        spool.insert_point(point_input(0, b"key", 1)),
        Err(RecoverySpoolError::Unsupported(_))
    ));
    assert!(matches!(
        spool.insert_range(range_input(1)),
        Err(RecoverySpoolError::Unsupported(_))
    ));
    assert_eq!(spool.point_count(), 0);
    assert_eq!(spool.range_count(), 0);
    assert_eq!(spool.raw_bytes(), MAX_RAW_BYTES);
    spool.seal().expect("seal empty spool");
    assert!(spool.point_column_family_ids().unwrap().is_empty());
    assert!(spool.load_ranges().unwrap().is_empty());
}

#[test]
fn keeps_sequence_constraints_range_identity_and_counters() {
    let case = TempDir::new().expect("case root");
    let mut spool = RocksdbRecoverySpool::create(case.path(), &DataSourceId("schema".into()))
        .expect("create spool");
    let largest_sequence = (1_u64 << 56) - 1;
    spool
        .insert_point(point_input(0, b"key", largest_sequence))
        .unwrap();
    assert!(spool
        .insert_point(point_input(0, b"key", largest_sequence + 1))
        .is_err());
    let mut unsupported = point_input(0, b"other", 1);
    unsupported.value_type = 3;
    assert!(matches!(
        spool.insert_point(unsupported),
        Err(RecoverySpoolError::Unsupported(_))
    ));
    let mut invalid_provenance = point_input(0, b"other", 1);
    invalid_provenance.provenance.file_number = 0;
    assert!(spool.insert_point(invalid_provenance).is_err());
    spool.insert_range(range_input(largest_sequence)).unwrap();
    assert!(spool.insert_range(range_input(largest_sequence)).is_err());
    assert!(spool
        .insert_range(range_input(largest_sequence + 1))
        .is_err());
    let mut inverted = range_input(1);
    inverted.start_key = b"z";
    assert!(spool.insert_range(inverted).is_err());
    assert_eq!(spool.point_count(), 1);
    assert_eq!(spool.range_count(), 1);
    assert_eq!(spool.raw_bytes(), 10);
}

#[test]
fn scoped_parallel_readers_keep_column_order_and_provenance() {
    let case = TempDir::new().expect("case root");
    let mut spool = RocksdbRecoverySpool::create(case.path(), &DataSourceId("parallel".into()))
        .expect("create spool");
    for (column, key, sequence) in [
        (2, &b"\xff"[..], 4),
        (1, &b"z"[..], 3),
        (1, &b"a\0"[..], 1),
        (1, &b"a\0"[..], 2),
        (2, &b""[..], 5),
    ] {
        spool
            .insert_point(point_input(column, key, sequence))
            .unwrap();
    }
    spool.seal().unwrap();
    assert_eq!(spool.point_column_family_ids().unwrap(), vec![1, 2]);
    let reader = spool.reader().unwrap();
    let results = std::thread::scope(|scope| {
        let handles = [1, 2, 3].map(|column| {
            scope.spawn(move || {
                let mut points = Vec::new();
                reader
                    .visit_point_rows_for_column(column, |point| {
                        assert_eq!(point.column_family_id, column);
                        assert_eq!(point.provenance, provenance(SpoolSourceKind::Sst, 20));
                        assert_eq!(point.value, b"value");
                        points.push((point.user_key.to_vec(), point.sequence));
                        Ok::<(), RecoverySpoolError>(())
                    })
                    .unwrap();
                points
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert_eq!(
        results[0],
        vec![
            (b"a\0".to_vec(), 2),
            (b"a\0".to_vec(), 1),
            (b"z".to_vec(), 3)
        ]
    );
    assert_eq!(results[1], vec![(Vec::new(), 5), (vec![0xff], 4)]);
    assert!(results[2].is_empty());
}

#[test]
fn preserves_typed_visitor_errors_and_stops_visiting() {
    #[derive(Debug, PartialEq, Eq)]
    enum VisitError {
        Storage,
        Stop,
    }
    impl From<RecoverySpoolError> for VisitError {
        fn from(_: RecoverySpoolError) -> Self {
            Self::Storage
        }
    }
    let case = TempDir::new().expect("case root");
    let mut spool = RocksdbRecoverySpool::create(case.path(), &DataSourceId("visitor".into()))
        .expect("create spool");
    spool.insert_point(point_input(0, b"a", 2)).unwrap();
    spool.insert_point(point_input(0, b"b", 1)).unwrap();
    spool.seal().unwrap();
    let mut groups = 0;
    let error = spool.visit_point_groups(|_| {
        groups += 1;
        Err(VisitError::Stop)
    });
    assert_eq!(error, Err(VisitError::Stop));
    assert_eq!(groups, 1);
    let mut rows = 0;
    let error = spool.reader().unwrap().visit_point_rows_for_column(0, |_| {
        rows += 1;
        Err(VisitError::Stop)
    });
    assert_eq!(error, Err(VisitError::Stop));
    assert_eq!(rows, 1);
}

#[test]
fn validates_stored_point_rows_through_both_read_paths() {
    for update in [
        "UPDATE point_mutations SET value_type = 3",
        "UPDATE point_mutations SET source_kind = 4",
        "UPDATE point_mutations SET file_number = 0",
        "UPDATE point_mutations SET user_key = 'text'",
        "UPDATE point_mutations SET value = 'text'",
    ] {
        let case = TempDir::new().expect("case root");
        let mut spool = RocksdbRecoverySpool::create(case.path(), &DataSourceId("corrupt".into()))
            .expect("create spool");
        spool.insert_point(point_input(0, b"a", 1)).unwrap();
        spool
            .connection
            .execute_batch("PRAGMA ignore_check_constraints=ON")
            .unwrap();
        spool.connection.execute_batch(update).unwrap();
        spool.seal().unwrap();
        assert!(
            spool
                .visit_point_groups(|_| Ok::<(), RecoverySpoolError>(()))
                .is_err(),
            "{update}"
        );
        assert!(
            spool
                .reader()
                .unwrap()
                .visit_point_rows_for_column(0, |_| Ok::<(), RecoverySpoolError>(()))
                .is_err(),
            "{update}"
        );
    }
}

#[test]
fn validates_stored_range_rows() {
    for update in [
        "UPDATE range_tombstones SET source_kind = 4",
        "UPDATE range_tombstones SET file_number = 0",
        "UPDATE range_tombstones SET start_key = x'7a'",
    ] {
        let case = TempDir::new().expect("case root");
        let mut spool = RocksdbRecoverySpool::create(case.path(), &DataSourceId("corrupt".into()))
            .expect("create spool");
        spool.insert_range(range_input(1)).unwrap();
        spool
            .connection
            .execute_batch("PRAGMA ignore_check_constraints=ON")
            .unwrap();
        spool.connection.execute_batch(update).unwrap();
        spool.seal().unwrap();
        assert!(spool.load_ranges().is_err(), "{update}");
    }
}

#[test]
fn rejects_invalid_source_ids_before_creating_staging_directories() {
    let case = TempDir::new().expect("case root");
    assert!(matches!(
        RocksdbRecoverySpool::create(case.path(), &DataSourceId("../escape".into())),
        Err(RecoverySpoolError::Database(_))
    ));
    assert!(!case.path().join("staging").exists());
}

fn point_input(column_family_id: u32, user_key: &[u8], sequence: u64) -> SpoolPointInput<'_> {
    SpoolPointInput {
        column_family_id,
        user_key,
        sequence,
        value_type: 1,
        value: b"value",
        provenance: provenance(SpoolSourceKind::Sst, 20),
    }
}

fn range_input(sequence: u64) -> SpoolRangeInput<'static> {
    SpoolRangeInput {
        column_family_id: 1,
        start_key: b"a",
        end_key: b"b",
        sequence,
        provenance: provenance(SpoolSourceKind::Sst, 20),
    }
}
