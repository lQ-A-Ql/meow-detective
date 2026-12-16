use super::*;
use crate::session::write_conn;
use domain::{
    CaseId, DataSource, DataSourceId, DataSourceKind, ForensicFingerprint, ForensicMetadata,
    ForensicObjectType,
};
use std::path::PathBuf;

fn fingerprint(object_id: &str) -> ForensicFingerprint {
    ForensicFingerprint::new(
        ForensicMetadata {
            object_id: object_id.to_string(),
            case_id: Some("case-1".to_string()),
            source_id: Some("source-1".to_string()),
            object_type: ForensicObjectType::FileEntry,
            parent_object_id: None,
            source_locator: Some("root/evidence.bin".to_string()),
            byte_length: Some(12),
            parser_id: Some("ntfs".to_string()),
            parser_version: Some("1".to_string()),
        },
        Some(&"A".repeat(64)),
    )
}

#[test]
fn fingerprint_query_rejects_corrupt_creation_time() {
    let connection = crate::CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    let repository = ForensicFingerprintRepo::new(&connection);
    repository.upsert(&fingerprint("invalid-date")).unwrap();
    write_conn(&connection)
        .execute(
            "UPDATE forensic_fingerprints SET created_at='invalid-date'",
            [],
        )
        .unwrap();
    assert!(repository
        .find(
            ForensicObjectType::FileEntry,
            Some("source-1"),
            "invalid-date"
        )
        .is_err());
}

#[test]
fn upsert_round_trips_and_replaces_same_object() {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    let repo = ForensicFingerprintRepo::new(&conn);
    let first = fingerprint("file-1");
    repo.upsert(&first).unwrap();

    let mut changed = fingerprint("file-1");
    changed.source_locator = Some("root/renamed.bin".to_string());
    changed.metadata_sha256 = changed.metadata().metadata_sha256();
    repo.upsert(&changed).unwrap();

    let stored = repo
        .find(ForensicObjectType::FileEntry, Some("source-1"), "file-1")
        .unwrap()
        .unwrap();
    assert_eq!(stored.source_locator.as_deref(), Some("root/renamed.bin"));
    assert_eq!(repo.list_by_source("source-1").unwrap().len(), 1);
}

#[test]
fn invalid_content_digest_is_rejected_before_persistence() {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    let repo = ForensicFingerprintRepo::new(&conn);
    let mut value = fingerprint("file-2");
    value.content_sha256 = Some("not-a-sha256".to_string());
    assert!(repo.upsert(&value).is_err());
}

#[test]
fn data_source_hash_completion_updates_the_registered_fingerprint() {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    write_conn(&conn)
        .execute(
            "INSERT INTO cases (id, name, created_at, updated_at)
         VALUES ('case-1', 'Test case', datetime('now'), datetime('now'))",
            [],
        )
        .unwrap();
    let source = DataSource {
        id: DataSourceId("source-1".to_string()),
        name: "image.E01".to_string(),
        kind: DataSourceKind::E01,
        source_path: PathBuf::from("image.E01"),
        imported_at: chrono::Utc::now(),
        provenance: Default::default(),
    };
    let source_storage = persistence_source::control::source_storage(&source.id.0, None, None);
    let storage = crate::repositories::datasource_repo::DataSourceStorage {
        storage_model: source_storage.storage_model,
        source_db_rel_path: source_storage.source_db_rel_path,
        index_rel_path: source_storage.index_rel_path,
        staging_rel_path: source_storage.staging_rel_path,
        platform: source_storage.platform,
        profile: source_storage.profile,
        import_state: source_storage.import_state,
        schema_version: source_storage.schema_version,
        last_error: source_storage.last_error,
    };
    crate::repositories::datasource_repo::DataSourceRepo::new(&conn)
        .insert_with_storage(&CaseId("case-1".to_string()), &source, &storage)
        .unwrap();

    crate::repositories::datasource_repo::DataSourceRepo::new(&conn)
        .update_source_hash(
            &source.id,
            Some(&"A".repeat(64)),
            domain::DataSourceHashStatus::Hashed,
        )
        .unwrap();

    let stored = ForensicFingerprintRepo::new(&conn)
        .find(ForensicObjectType::DataSource, Some("source-1"), "source-1")
        .unwrap()
        .unwrap();
    assert_eq!(stored.content_sha256, Some("a".repeat(64)));
}
