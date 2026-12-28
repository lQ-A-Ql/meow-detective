use artifact_storage::ArtifactStore;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::CaseWriteSession;
use source_kernel::storage::create_reference;
use source_kernel::storage::read_object;
use source_kernel::storage::release_reference;
use source_kernel::storage::write_file;
use source_kernel::storage::write_object;
use source_kernel::storage::ArtifactReferenceRequest;
use source_kernel::storage::ArtifactStorageServiceError;
use tempfile::tempdir;

fn database() -> CaseWriteSession {
    let connection = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(&connection, "case-1", "Case").unwrap();
    connection
}

#[test]
fn writes_registers_references_reads_and_releases() {
    let connection = database();
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let object = write_object(
        &connection,
        &store,
        "case-1",
        b"artifact bytes",
        "application/octet-stream",
    )
    .unwrap();
    let state = StorageControlRepo::new(&connection)
        .find_artifact_by_id("case-1", &object.object_id)
        .unwrap()
        .unwrap()
        .write_state;
    assert_eq!(state, "ready");
    let reference = create_reference(
        &connection,
        &store,
        ArtifactReferenceRequest {
            case_id: "case-1",
            object_id: &object.object_id,
            source_id: None,
            owner_kind: "report",
            owner_id: "report-1",
            role: "attachment",
        },
    )
    .unwrap();
    let duplicate = create_reference(
        &connection,
        &store,
        ArtifactReferenceRequest {
            case_id: "case-1",
            object_id: &object.object_id,
            source_id: None,
            owner_kind: "report",
            owner_id: "report-1",
            role: "attachment",
        },
    )
    .unwrap();
    assert_eq!(duplicate.reference_id, reference.reference_id);
    assert_eq!(
        read_object(&connection, &store, "case-1", &object.object_id).unwrap(),
        b"artifact bytes"
    );
    release_reference(&connection, "case-1", &reference.reference_id).unwrap();
    let released = persistence_sqlite::test_fixtures::released_artifact_reference_at(
        &connection,
        &reference.reference_id,
    )
    .unwrap();
    assert!(released.is_some());
}

#[test]
fn reads_reject_non_ready_objects_and_references() {
    let connection = database();
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let object = write_object(&connection, &store, "case-1", b"pending", "text/plain").unwrap();
    StorageControlRepo::new(&connection)
        .update_artifact_state(&object.object_id, "quarantined")
        .unwrap();
    assert!(matches!(
        read_object(&connection, &store, "case-1", &object.object_id),
        Err(ArtifactStorageServiceError::ObjectNotReady { .. }),
    ));
    assert!(matches!(
        create_reference(
            &connection,
            &store,
            ArtifactReferenceRequest {
                case_id: "case-1",
                object_id: &object.object_id,
                source_id: None,
                owner_kind: "note",
                owner_id: "note-1",
                role: "attachment",
            },
        ),
        Err(ArtifactStorageServiceError::ObjectNotReady { .. }),
    ));
}

#[test]
fn corrupted_ready_object_is_rejected_before_read_or_reference_reuse() {
    let connection = database();
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let object = write_object(&connection, &store, "case-1", b"immutable", "text/plain").unwrap();
    create_reference(
        &connection,
        &store,
        ArtifactReferenceRequest {
            case_id: "case-1",
            object_id: &object.object_id,
            source_id: None,
            owner_kind: "report",
            owner_id: "r1",
            role: "file",
        },
    )
    .unwrap();
    std::fs::write(store.object_path(&object.address), b"tampered").unwrap();
    for result in [
        read_object(&connection, &store, "case-1", &object.object_id).map(|_| ()),
        create_reference(
            &connection,
            &store,
            ArtifactReferenceRequest {
                case_id: "case-1",
                object_id: &object.object_id,
                source_id: None,
                owner_kind: "report",
                owner_id: "r1",
                role: "file",
            },
        )
        .map(|_| ()),
    ] {
        assert!(matches!(
            result,
            Err(ArtifactStorageServiceError::Storage(
                artifact_storage::ArtifactStorageError::DigestMismatch { .. },
            ))
        ));
    }
}

#[test]
fn writes_file_through_content_addressed_service() {
    let connection = database();
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let input = root.path().join("input.bin");
    std::fs::write(&input, b"file bytes").unwrap();
    let object = write_file(
        &connection,
        &store,
        "case-1",
        &input,
        "application/octet-stream",
    )
    .unwrap();
    assert_eq!(
        read_object(&connection, &store, "case-1", &object.object_id).unwrap(),
        b"file bytes"
    );
}
