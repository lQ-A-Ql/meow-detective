use persistence_sqlite::{
    repositories::{
        CephRbdLineageAggregate, CephRbdLineageRecord, CephRbdLineageRepo, CephRbdReplicaRecord,
    },
    test_fixtures::{self as ceph_rbd_lineage, insert_case},
    CaseReadAccess, CaseWriteSession, DbError,
};

const DERIVED_SOURCE_ID: &str = "derived-vm-100";
const CEPH_SCOPE_ID: &str = "scope:ceph:pve-cluster";

fn setup_case_db() -> CaseWriteSession {
    let conn = CaseWriteSession::open_in_memory().expect("open case database");
    conn.run_migrations().expect("run case migrations");
    insert_case(&conn, "case-1", "PVE Case").expect("insert case");
    ceph_rbd_lineage::seed_rbd_lineage(&conn, DERIVED_SOURCE_ID, CEPH_SCOPE_ID)
        .expect("seed RBD lineage parents");
    conn
}

fn aggregate() -> CephRbdLineageAggregate {
    CephRbdLineageAggregate {
        lineage: CephRbdLineageRecord {
            derived_data_source_id: DERIVED_SOURCE_ID.to_string(),
            parent_ceph_scope_id: CEPH_SCOPE_ID.to_string(),
            parent_storage_object_id: "storage:rbd:derived-vm-100".to_string(),
            image_name: "vm-100-disk-0".to_string(),
            image_id: "16ecc87af5c9".to_string(),
            object_prefix: "rbd_data.16ecc87af5c9".to_string(),
            image_size: 60 * 1024 * 1024 * 1024,
            object_order: 22,
            features: 0x3d,
            stripe_unit: 0,
            stripe_count: 0,
            data_pool_id: 2,
            scope_identity: "pgmeta:2".to_string(),
            operation_features: 0,
            has_parent: false,
            snapshot_id: None,
            encrypted: false,
            expected_replica_count: 3,
            replica_policy_fingerprint: "a".repeat(64),
        },
        replicas: (0..3)
            .map(|ordinal| CephRbdReplicaRecord {
                ordinal,
                source_data_source_id: format!("source-osd-{ordinal}"),
                inventory_id: format!("inventory-osd-{ordinal}"),
                osd_id: ordinal,
            })
            .collect(),
    }
}

#[test]
fn migration_and_lineage_round_trip_replace_and_delete() {
    let conn = setup_case_db();
    let repo = CephRbdLineageRepo::new(&conn);
    let original = aggregate();
    repo.insert_aggregate(&original).expect("insert lineage");
    assert_eq!(
        repo.find_by_data_source(DERIVED_SOURCE_ID)
            .expect("find lineage"),
        Some(original)
    );

    let mut replacement = aggregate();
    replacement.lineage.snapshot_id = Some(u64::MAX - 1);
    replacement.lineage.encrypted = true;
    repo.replace_aggregate(&replacement)
        .expect("replace lineage");
    assert!(
        persistence_sqlite::repositories::StorageObjectRepo::new(&conn)
            .find(&replacement.lineage.parent_storage_object_id)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        repo.find_by_data_source(DERIVED_SOURCE_ID)
            .expect("find replacement"),
        Some(replacement)
    );

    assert!(repo.delete(DERIVED_SOURCE_ID).expect("delete lineage"));
    assert!(!repo
        .delete(DERIVED_SOURCE_ID)
        .expect("delete missing lineage"));
    assert!(repo
        .find_by_data_source(DERIVED_SOURCE_ID)
        .expect("find deleted lineage")
        .is_none());
}

#[test]
fn replacing_the_parent_keeps_the_previous_storage_object() {
    let conn = setup_case_db();
    let repo = CephRbdLineageRepo::new(&conn);
    let mut replacement = aggregate();
    repo.insert_aggregate(&replacement).unwrap();
    ceph_rbd_lineage::insert_replacement_rbd_parent(&conn).unwrap();
    let previous = replacement.lineage.parent_storage_object_id.clone();
    replacement.lineage.parent_storage_object_id = "replacement-object".into();
    repo.replace_aggregate(&replacement).unwrap();
    let objects = persistence_sqlite::repositories::StorageObjectRepo::new(&conn);
    assert!(objects.find(&previous).unwrap().is_some());
    assert!(objects.find("replacement-object").unwrap().is_some());
    assert_eq!(
        repo.find_by_data_source(DERIVED_SOURCE_ID).unwrap(),
        Some(replacement)
    );
}

#[test]
fn lineage_read_shares_outer_transaction_without_committing_changes() {
    let mut conn = setup_case_db();
    let original = aggregate();
    CephRbdLineageRepo::new(&conn)
        .insert_aggregate(&original)
        .expect("insert lineage");
    let rollback = conn.with_immediate_tx::<(), DbError>(|transaction| {
        ceph_rbd_lineage::set_pending_rbd_image_name(transaction, DERIVED_SOURCE_ID, "updated-vm")
            .expect("update lineage in publication");
        let mut expected = original.clone();
        expected.lineage.image_name = "updated-vm".into();
        let repo = CephRbdLineageRepo::new(&*transaction);
        assert_eq!(
            repo.find_by_data_source(DERIVED_SOURCE_ID)
                .expect("read current pending lineage"),
            Some(expected)
        );
        assert_eq!(
            repo.find_by_data_source("absent-source")
                .expect("read absent lineage"),
            None
        );
        assert!(!transaction.is_autocommit());
        Err(DbError::System("discard publication".into()))
    });
    assert!(matches!(rollback, Err(DbError::System(message)) if message == "discard publication"));
    assert_eq!(
        CephRbdLineageRepo::new(&conn)
            .find_by_data_source(DERIVED_SOURCE_ID)
            .expect("read original lineage"),
        Some(original)
    );
}

#[test]
fn invalid_lineage_read_preserves_outer_transaction_and_original_replicas() {
    let mut conn = setup_case_db();
    CephRbdLineageRepo::new(&conn)
        .insert_aggregate(&aggregate())
        .expect("insert lineage");
    let rollback = conn.with_immediate_tx::<(), DbError>(|transaction| {
        ceph_rbd_lineage::remove_pending_rbd_replica(transaction, DERIVED_SOURCE_ID, 2)
            .expect("remove required replica in publication");
        assert!(CephRbdLineageRepo::new(&*transaction)
            .find_by_data_source(DERIVED_SOURCE_ID)
            .is_err());
        assert!(!transaction.is_autocommit());
        Err(DbError::System("discard invalid publication".into()))
    });
    assert!(
        matches!(rollback, Err(DbError::System(message)) if message == "discard invalid publication")
    );
    assert_eq!(
        CephRbdLineageRepo::new(&conn)
            .find_by_data_source(DERIVED_SOURCE_ID)
            .expect("read preserved replicas"),
        Some(aggregate())
    );
}

#[test]
fn invalid_identifiers_ordinals_duplicates_and_counts_are_rejected() {
    let conn = setup_case_db();
    let repo = CephRbdLineageRepo::new(&conn);

    let mut missing = aggregate();
    missing.lineage.image_id.clear();
    assert!(repo.insert_aggregate(&missing).is_err());

    let mut unbound = aggregate();
    unbound.lineage.replica_policy_fingerprint.clear();
    assert!(repo.insert_aggregate(&unbound).is_err());

    let mut non_contiguous = aggregate();
    non_contiguous.replicas[1].ordinal = 2;
    assert!(repo.insert_aggregate(&non_contiguous).is_err());

    for mutate in [
        |value: &mut CephRbdLineageAggregate| {
            value.replicas[1].source_data_source_id =
                value.replicas[0].source_data_source_id.clone();
        },
        |value: &mut CephRbdLineageAggregate| {
            value.replicas[1].inventory_id = value.replicas[0].inventory_id.clone();
        },
        |value: &mut CephRbdLineageAggregate| {
            value.replicas[1].osd_id = value.replicas[0].osd_id;
        },
    ] {
        let mut duplicate = aggregate();
        mutate(&mut duplicate);
        assert!(repo.insert_aggregate(&duplicate).is_err());
    }

    let mut incomplete = aggregate();
    incomplete.replicas.pop();
    assert!(repo.insert_aggregate(&incomplete).is_err());
    assert!(repo
        .find_by_data_source(DERIVED_SOURCE_ID)
        .expect("find absent lineage")
        .is_none());
}

#[test]
fn lineage_foreign_keys_reject_missing_derived_cluster_and_replica_sources() {
    let conn = setup_case_db();
    let repo = CephRbdLineageRepo::new(&conn);

    let mut missing_derived = aggregate();
    missing_derived.lineage.derived_data_source_id = "missing-derived".to_string();
    assert!(repo.insert_aggregate(&missing_derived).is_err());

    let mut missing_cluster = aggregate();
    missing_cluster.lineage.parent_ceph_scope_id = "missing-ceph-scope".to_string();
    assert!(repo.insert_aggregate(&missing_cluster).is_err());

    let original = aggregate();
    repo.insert_aggregate(&original)
        .expect("insert valid lineage");
    let mut missing_replica = aggregate();
    missing_replica.replicas[2].source_data_source_id = "missing-source".to_string();
    assert!(repo.replace_aggregate(&missing_replica).is_err());

    assert_eq!(
        repo.find_by_data_source(DERIVED_SOURCE_ID)
            .expect("find preserved lineage"),
        Some(original)
    );
}
