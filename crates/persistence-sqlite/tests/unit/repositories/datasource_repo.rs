use super::*;
use crate::session::{read_conn, write_conn};
use domain::DataSourceProvenance;

#[test]
fn source_queries_reject_invalid_stored_fields() {
    for update in [
        "kind='invalid'",
        "provenance_warnings='invalid-json'",
        "evidence_size=-1",
        "hash_status='invalid'",
        "provenance_status='invalid'",
        "imported_at='invalid'",
    ] {
        let connection = setup_db();
        let repository = DataSourceRepo::new(&connection);
        let source = make_ds("invalid-source", "Invalid source");
        let case_id = CaseId("case-1".into());
        repository
            .insert_with_storage(&case_id, &source, &storage(&source.id.0))
            .unwrap();
        write_conn(&connection)
            .execute(
                &format!("UPDATE data_sources SET {update} WHERE id='invalid-source'"),
                [],
            )
            .unwrap();
        assert!(repository.find_by_case(&case_id).is_err(), "{update}");
        assert!(
            repository.find_by_case_with_storage(&case_id).is_err(),
            "{update}"
        );
        assert!(
            repository
                .find_by_id_with_storage(&case_id, &source.id)
                .is_err(),
            "{update}"
        );
        assert!(
            repository.find_by_id(&case_id, &source.id).is_err(),
            "{update}"
        );
        if update.starts_with("kind") {
            assert!(repository.source_kind(&source.id).is_err());
        }
        if update.starts_with("evidence_size") {
            assert!(repository.source_evidence_size(&source.id).is_err());
        }
    }
}

#[test]
fn registrations_keep_case_order_and_do_not_decode_unrelated_sources_on_point_reads() {
    let connection = setup_db();
    let repository = DataSourceRepo::new(&connection);
    let case_id = CaseId("case-1".into());
    let first = make_ds("source-a", "Alpha");
    let mut second = make_ds("source-b", "Beta");
    second.imported_at = first.imported_at;
    let mut expected = storage(&first.id.0);
    expected.profile = Some("metadata".into());
    expected.last_error = Some("incomplete".into());
    repository
        .insert_with_storage(&case_id, &second, &storage(&second.id.0))
        .unwrap();
    repository
        .insert_with_storage(&case_id, &first, &expected)
        .unwrap();
    let rows = repository.find_by_case_with_storage(&case_id).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0.id, first.id);
    assert_eq!(rows[0].1, expected);
    assert_eq!(rows[1].0.id, second.id);
    assert!(repository
        .find_by_id_with_storage(&CaseId("other".into()), &first.id)
        .unwrap()
        .is_none());
    write_conn(&connection)
        .execute(
            "UPDATE data_sources SET provenance_warnings='invalid' WHERE id=?1",
            params![second.id.0],
        )
        .unwrap();
    assert!(repository.find_by_case_with_storage(&case_id).is_err());
    let row = repository
        .find_by_id_with_storage(&case_id, &first.id)
        .unwrap()
        .unwrap();
    assert_eq!(row.0.id, first.id);
    assert_eq!(row.1, expected);
}

#[test]
fn source_kind_queries_preserve_every_supported_kind() {
    let connection = setup_db();
    let repository = DataSourceRepo::new(&connection);
    let source = make_ds("supported-source", "Supported source");
    let case_id = CaseId("case-1".into());
    repository
        .insert_with_storage(&case_id, &source, &storage(&source.id.0))
        .unwrap();
    for kind in [
        DataSourceKind::Raw,
        DataSourceKind::E01,
        DataSourceKind::LocalDisk,
        DataSourceKind::LogicalDirectory,
        DataSourceKind::LogicalArchive,
        DataSourceKind::AndroidSparse,
        DataSourceKind::CephRbd,
        DataSourceKind::CephFs,
        DataSourceKind::MdRaid,
        DataSourceKind::LvmLogicalVolume,
        DataSourceKind::BtrfsPool,
        DataSourceKind::NestedRange,
    ] {
        write_conn(&connection)
            .execute(
                "UPDATE data_sources SET kind=?1 WHERE id=?2",
                params![kind.to_string(), source.id.0],
            )
            .unwrap();
        assert_eq!(repository.source_kind(&source.id).unwrap(), kind);
        assert_eq!(
            repository
                .find_by_id(&case_id, &source.id)
                .unwrap()
                .unwrap()
                .kind,
            kind
        );
    }
}

#[test]
fn lookup_by_id_is_case_scoped_and_uses_the_list_projection() {
    let conn = setup_db();
    let case = CaseId("case-1".into());
    let source = DataSource {
        id: DataSourceId("source-lookup".into()),
        name: "Source lookup".into(),
        kind: DataSourceKind::Raw,
        source_path: "evidence.raw".into(),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let repo = DataSourceRepo::new(&conn);
    repo.insert_with_storage(&case, &source, &storage(&source.id.0))
        .unwrap();
    let listed = repo.find_by_case(&case).unwrap();
    let found = repo.find_by_id(&case, &source.id).unwrap().unwrap();
    assert_eq!(found.id, listed[0].id);
    assert_eq!(found.name, listed[0].name);
    assert_eq!(found.kind, listed[0].kind);
    assert_eq!(found.source_path, listed[0].source_path);
    assert!(repo
        .find_by_id(&CaseId("other-case".into()), &source.id)
        .unwrap()
        .is_none());
    assert!(repo
        .find_by_id(&case, &DataSourceId("missing".into()))
        .unwrap()
        .is_none());
}

#[test]
fn insert_rejects_a_data_source_id_that_could_escape_storage_root() {
    let conn = setup_db();
    let source = domain::DataSource {
        id: domain::DataSourceId("../outside".to_string()),
        name: "Unsafe".to_string(),
        kind: domain::DataSourceKind::Raw,
        source_path: std::path::PathBuf::from("D:/outside.raw"),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let error = DataSourceRepo::new(&conn)
        .insert_with_storage(
            &domain::CaseId("case-1".to_string()),
            &source,
            &storage(&source.id.0),
        )
        .expect_err("unsafe source id must be rejected before SQL insertion");
    assert!(error.to_string().contains("case-managed directory"));
}

fn setup_db() -> crate::CaseWriteSession {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    write_conn(&conn)
        .execute_batch(
            "CREATE TABLE cases (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            number TEXT,
            examiner TEXT,
            notes TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE data_sources (
            id TEXT PRIMARY KEY NOT NULL,
            case_id TEXT NOT NULL REFERENCES cases(id),
            name TEXT NOT NULL,
            kind TEXT NOT NULL,
            source_path TEXT NOT NULL,
            imported_at TEXT NOT NULL DEFAULT (datetime('now')),
            source_hash_sha256 TEXT,
            hash_status TEXT DEFAULT 'unknown',
            canonical_source_path TEXT,
            evidence_size INTEGER,
            reader_kind TEXT,
            provenance_status TEXT DEFAULT 'unknown',
            provenance_warnings TEXT DEFAULT '[]',
            storage_model TEXT NOT NULL DEFAULT 'source_db',
            source_db_rel_path TEXT,
            index_rel_path TEXT,
            staging_rel_path TEXT,
            platform TEXT NOT NULL DEFAULT 'unknown',
            profile TEXT,
            import_state TEXT NOT NULL DEFAULT 'pending',
            schema_version TEXT,
            last_error TEXT
        );
        CREATE TABLE file_entries (
            id TEXT PRIMARY KEY NOT NULL,
            parent_id TEXT,
            data_source_id TEXT NOT NULL,
            path TEXT NOT NULL,
            name TEXT NOT NULL,
            entry_type TEXT NOT NULL,
            size INTEGER,
            ext TEXT,
            deleted INTEGER NOT NULL DEFAULT 0,
            created_at TEXT,
            modified_at TEXT,
            accessed_at TEXT,
            changed_at TEXT,
            hash_sha256 TEXT
        );
        CREATE TABLE artifacts (
            id TEXT PRIMARY KEY NOT NULL,
            case_id TEXT NOT NULL DEFAULT '',
            data_source_id TEXT NOT NULL DEFAULT '',
            artifact_type TEXT NOT NULL,
            source_object_id TEXT,
            title TEXT NOT NULL,
            summary TEXT NOT NULL DEFAULT '',
            attrs TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE timeline_events (
            id TEXT PRIMARY KEY NOT NULL,
            case_id TEXT NOT NULL DEFAULT '',
            source_object_id TEXT NOT NULL,
            event_type TEXT NOT NULL,
            ts TEXT NOT NULL,
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            attrs TEXT NOT NULL DEFAULT '{}'
        );
        ",
        )
        .unwrap();
    write_conn(&conn).execute(
        "INSERT INTO cases (id, name, created_at, updated_at) VALUES (?1, ?2, datetime('now'), datetime('now'))",
        params!["case-1", "Test Case"],
    ).unwrap();
    conn
}

fn storage(id: &str) -> DataSourceStorage {
    let canonical = persistence_source::control::source_storage(id, None, None);
    DataSourceStorage {
        storage_model: canonical.storage_model,
        source_db_rel_path: canonical.source_db_rel_path,
        index_rel_path: canonical.index_rel_path,
        staging_rel_path: canonical.staging_rel_path,
        platform: canonical.platform,
        profile: canonical.profile,
        import_state: canonical.import_state,
        schema_version: canonical.schema_version,
        last_error: canonical.last_error,
    }
}

fn make_ds(id: &str, name: &str) -> DataSource {
    DataSource {
        id: DataSourceId(id.to_string()),
        name: name.to_string(),
        kind: DataSourceKind::Raw,
        source_path: std::path::PathBuf::from("/evidence/image.E01"),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    }
}

#[test]
fn insert_then_find_by_case_returns_it() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let ds = make_ds("ds-1", "Disk Image");
    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();
    let results = repo.find_by_case(&CaseId("case-1".to_string())).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "Disk Image");
    assert_eq!(results[0].kind, DataSourceKind::Raw);
}

#[test]
fn ceph_rbd_kind_round_trips_without_raw_downgrade() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let mut ds = make_ds("ds-ceph-rbd", "Derived VM disk");
    ds.kind = DataSourceKind::CephRbd;

    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();

    let stored = repo
        .find_by_case(&CaseId("case-1".to_string()))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(stored.kind, DataSourceKind::CephRbd);
    assert_eq!(
        repo.source_kind(&DataSourceId("ds-ceph-rbd".to_string()))
            .unwrap(),
        DataSourceKind::CephRbd
    );
    let raw_kind: String = read_conn(&conn)
        .query_row(
            "SELECT kind FROM data_sources WHERE id = 'ds-ceph-rbd'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(raw_kind, "ceph_rbd");
}

#[test]
fn local_disk_kind_round_trips_without_raw_downgrade() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let mut ds = make_ds("ds-local-disk", "Physical disk");
    ds.kind = DataSourceKind::LocalDisk;
    ds.source_path = std::path::PathBuf::from(r"\\.\PhysicalDrive0");

    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();

    let stored = repo
        .find_by_case(&CaseId("case-1".to_string()))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(stored.kind, DataSourceKind::LocalDisk);
    assert_eq!(stored.source_path, ds.source_path);
    assert_eq!(
        repo.source_kind(&DataSourceId("ds-local-disk".to_string()))
            .unwrap(),
        DataSourceKind::LocalDisk
    );
}

#[test]
fn logical_archive_kind_round_trips_without_raw_downgrade() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let mut ds = make_ds("ds-logical-archive", "Collected archive");
    ds.kind = DataSourceKind::LogicalArchive;
    ds.source_path = std::path::PathBuf::from("D:/evidence/collection.tar.gz");

    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();

    let stored = repo
        .find_by_case(&CaseId("case-1".to_string()))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(stored.kind, DataSourceKind::LogicalArchive);
    assert_eq!(stored.source_path, ds.source_path);
    assert_eq!(
        repo.source_kind(&DataSourceId("ds-logical-archive".to_string()))
            .unwrap(),
        DataSourceKind::LogicalArchive
    );
    let raw_kind: String = read_conn(&conn)
        .query_row(
            "SELECT kind FROM data_sources WHERE id = 'ds-logical-archive'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(raw_kind, "logical_archive");
}

#[test]
fn android_sparse_kind_round_trips_without_raw_downgrade() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let mut ds = make_ds("ds-android-sparse", "Android system image");
    ds.kind = DataSourceKind::AndroidSparse;
    ds.source_path = std::path::PathBuf::from("D:/evidence/system.img");

    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();

    let stored = repo
        .find_by_case(&CaseId("case-1".to_string()))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(stored.kind, DataSourceKind::AndroidSparse);
    assert_eq!(stored.source_path, ds.source_path);
    assert_eq!(
        repo.source_kind(&DataSourceId("ds-android-sparse".to_string()))
            .unwrap(),
        DataSourceKind::AndroidSparse
    );
    let raw_kind: String = read_conn(&conn)
        .query_row(
            "SELECT kind FROM data_sources WHERE id = 'ds-android-sparse'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(raw_kind, "android_sparse");
}

#[test]
fn insert_then_find_by_case_round_trips_provenance() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let mut ds = make_ds("ds-1", "Disk Image");
    ds.provenance = DataSourceProvenance {
        source_hash_sha256: Some("a".repeat(64)),
        hash_status: DataSourceHashStatus::Hashed,
        canonical_source_path: Some(std::path::PathBuf::from("/canonical/image.E01")),
        evidence_size: Some(42_000),
        reader_kind: Some("raw-image".to_string()),
        provenance_status: DataSourceProvenanceStatus::Recorded,
        warnings: vec![
            "sparse image metadata".to_string(),
            "hash verified".to_string(),
        ],
    };
    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();
    let results = repo.find_by_case(&CaseId("case-1".to_string())).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].provenance, ds.provenance);
}

#[test]
fn mount_source_identity_queries_round_trip_registered_evidence() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let mut ds = make_ds("ds-mount", "Mount source");
    ds.kind = DataSourceKind::E01;
    ds.source_path = std::path::PathBuf::from("D:/evidence/sample.E01");
    ds.provenance.source_hash_sha256 = Some("a".repeat(64));
    ds.provenance.evidence_size = Some(42_000);
    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();

    assert_eq!(repo.source_path(&ds.id).unwrap(), "D:/evidence/sample.E01");
    assert_eq!(
        repo.source_fingerprint(&ds.id).unwrap(),
        ds.provenance.source_hash_sha256
    );
    assert_eq!(repo.source_kind(&ds.id).unwrap(), DataSourceKind::E01);
    assert_eq!(repo.source_evidence_size(&ds.id).unwrap(), Some(42_000));
}

#[test]
fn update_source_hash_changes_digest_and_status() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let ds = make_ds("ds-hash", "Hash me");
    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();

    repo.update_source_hash(
        &DataSourceId("ds-hash".to_string()),
        Some(&"b".repeat(64)),
        DataSourceHashStatus::Hashed,
    )
    .unwrap();
    let stored = repo.find_by_case(&CaseId("case-1".to_string())).unwrap();
    assert_eq!(
        stored[0].provenance.source_hash_sha256,
        Some("b".repeat(64))
    );
    assert_eq!(
        stored[0].provenance.hash_status,
        DataSourceHashStatus::Hashed
    );
}

#[test]
fn legacy_null_provenance_loads_safe_defaults() {
    let conn = setup_db();
    write_conn(&conn)
        .execute(
            "INSERT INTO data_sources (
            id, case_id, name, kind, source_path, imported_at, source_hash_sha256,
            hash_status, canonical_source_path, evidence_size, reader_kind,
            provenance_status, provenance_warnings
        ) VALUES (
            'legacy-ds', 'case-1', 'Legacy', 'raw', '/legacy.raw',
            '2026-01-01T00:00:00Z', NULL, NULL, NULL, NULL, NULL, NULL, NULL
        )",
            [],
        )
        .unwrap();
    let results = DataSourceRepo::new(&conn)
        .find_by_case(&CaseId("case-1".to_string()))
        .unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].provenance, DataSourceProvenance::unknown());
}

#[test]
fn rename_changes_the_name() {
    let conn = setup_db();
    let repo = DataSourceRepo::new(&conn);
    let ds = make_ds("ds-1", "Old Name");
    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();
    repo.rename(&DataSourceId("ds-1".to_string()), "New Name")
        .unwrap();
    let results = repo.find_by_case(&CaseId("case-1".to_string())).unwrap();
    assert_eq!(results[0].name, "New Name");
}

#[test]
fn delete_cascade_with_audit_uses_the_outer_transaction() {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    write_conn(&conn)
        .execute(
            "INSERT INTO cases(id, name) VALUES('case-1', 'Deletion')",
            [],
        )
        .unwrap();

    let repo = DataSourceRepo::new(&conn);
    let ds = make_ds("ds-1", "Disk Image");
    repo.insert_with_storage(&CaseId("case-1".to_string()), &ds, &storage(&ds.id.0))
        .unwrap();
    repo.delete_cascade_with_audit(&DataSourceId("ds-1".to_string()), "{}")
        .unwrap();

    let remaining: i64 = read_conn(&conn)
        .query_row(
            "SELECT COUNT(*) FROM data_sources WHERE id = 'ds-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0);
    assert_eq!(
        crate::repositories::audit_repo::AuditRepo::new(&conn)
            .count(Some("case-1"))
            .unwrap(),
        1
    );
    let verification = crate::repositories::ledger_repo::LedgerRepo::new(&conn)
        .verify(Some("case-1"))
        .unwrap();
    assert!(verification.valid, "verification failed: {verification:?}");
    assert_eq!(verification.entry_count, 1);
}
