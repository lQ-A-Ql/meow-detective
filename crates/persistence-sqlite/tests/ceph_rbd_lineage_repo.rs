use persistence_sqlite::{
    open_in_memory,
    repositories::ceph_rbd_lineage_repo::{
        CephRbdLineageAggregate, CephRbdLineageRecord, CephRbdLineageRepo, CephRbdReplicaRecord,
    },
    runner,
};
use rusqlite::Connection;

const DERIVED_SOURCE_ID: &str = "derived-vm-100";
const CEPH_SCOPE_ID: &str = "scope:ceph:pve-cluster";

fn setup_case_db() -> Connection {
    let conn = open_in_memory().expect("open case database");
    runner::run_all(&conn).expect("run case migrations");
    conn.execute(
        "INSERT INTO cases (id, name) VALUES ('case-1', 'PVE Case')",
        [],
    )
    .expect("insert case");
    conn.execute(
        "INSERT INTO linux_topology_scopes (
            id, case_id, scope_kind, name, status, evidence_completeness
         ) VALUES (?1, 'case-1', 'ceph', 'Ceph', 'ready', 'complete')",
        [CEPH_SCOPE_ID],
    )
    .expect("insert cluster");
    for source_id in [
        DERIVED_SOURCE_ID,
        "source-osd-0",
        "source-osd-1",
        "source-osd-2",
    ] {
        let is_derived = source_id == DERIVED_SOURCE_ID;
        conn.execute(
            "INSERT INTO data_sources (
                id, case_id, name, kind, source_path, platform, import_state
             ) VALUES (?1, 'case-1', ?1, ?2, '', 'linux', 'ready')",
            rusqlite::params![source_id, if is_derived { "ceph_rbd" } else { "e01" },],
        )
        .expect("insert data source");
    }
    for (index, source_id) in ["source-osd-0", "source-osd-1", "source-osd-2"]
        .into_iter()
        .enumerate()
    {
        conn.execute(
            "INSERT INTO linux_topology_memberships (
                scope_id, data_source_id, role, member_index, confidence, provenance_json
             ) VALUES (?1, ?2, 'storage_node', ?3, 'proven', '{}')",
            rusqlite::params![CEPH_SCOPE_ID, source_id, index as i64],
        )
        .expect("insert Ceph scope membership");
    }
    conn.execute(
        "INSERT INTO storage_objects (id, case_id, object_kind, name, identity_state, status)
         VALUES ('storage:rbd:derived-vm-100', 'case-1', 'ceph_rbd', 'vm-100-disk-0', 'candidate', 'ready')",
        [],
    ).expect("insert RBD storage object");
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
        persistence_sqlite::repositories::storage_object_repo::StorageObjectRepo::new(&conn)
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
fn replacing_the_parent_retires_only_the_unreferenced_object() {
    let conn = setup_case_db();
    let repo = CephRbdLineageRepo::new(&conn);
    let mut replacement = aggregate();
    repo.insert_aggregate(&replacement).unwrap();
    conn.execute(
        "INSERT INTO storage_objects(id,case_id,object_kind,name,identity_state,status)
        VALUES('replacement-object','case-1','ceph_rbd','replacement','candidate','ready')",
        [],
    )
    .unwrap();
    let previous = replacement.lineage.parent_storage_object_id.clone();
    replacement.lineage.parent_storage_object_id = "replacement-object".into();
    repo.replace_aggregate(&replacement).unwrap();
    let objects =
        persistence_sqlite::repositories::storage_object_repo::StorageObjectRepo::new(&conn);
    assert!(objects.find(&previous).unwrap().is_none());
    assert!(objects.find("replacement-object").unwrap().is_some());
    assert_eq!(
        repo.find_by_data_source(DERIVED_SOURCE_ID).unwrap(),
        Some(replacement)
    );
}

#[test]
fn lineage_read_shares_outer_transaction_without_committing_changes() {
    let conn = setup_case_db();
    let original = aggregate();
    CephRbdLineageRepo::new(&conn)
        .insert_aggregate(&original)
        .expect("insert lineage");
    let transaction = conn.unchecked_transaction().expect("start publication");
    transaction
        .execute(
            "UPDATE ceph_rbd_derived_lineage SET image_name = 'updated-vm'
             WHERE derived_data_source_id = ?1",
            [DERIVED_SOURCE_ID],
        )
        .expect("update lineage in publication");
    let mut expected = original.clone();
    expected.lineage.image_name = "updated-vm".into();
    let repo = CephRbdLineageRepo::new(&transaction);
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
    transaction.rollback().expect("discard publication");
    assert_eq!(
        CephRbdLineageRepo::new(&conn)
            .find_by_data_source(DERIVED_SOURCE_ID)
            .expect("read original lineage"),
        Some(original)
    );
}

#[test]
fn invalid_lineage_read_preserves_outer_transaction_and_original_replicas() {
    let conn = setup_case_db();
    CephRbdLineageRepo::new(&conn)
        .insert_aggregate(&aggregate())
        .expect("insert lineage");
    let transaction = conn.unchecked_transaction().expect("start publication");
    transaction
        .execute(
            "DELETE FROM ceph_rbd_derived_replicas
             WHERE derived_data_source_id = ?1 AND ordinal = 2",
            [DERIVED_SOURCE_ID],
        )
        .expect("remove required replica in publication");
    assert!(CephRbdLineageRepo::new(&transaction)
        .find_by_data_source(DERIVED_SOURCE_ID)
        .is_err());
    assert!(!transaction.is_autocommit());
    transaction.rollback().expect("discard invalid publication");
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
