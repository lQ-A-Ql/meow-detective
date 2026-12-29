use crate::digest_service::{DigestServiceError, DigestTarget};
use domain::evidence_task::{DigestAlgorithm, DigestScope, EvidenceDigest};
use domain::{CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseWriteSession;
use std::path::Path;

fn calculate_evidence_digest(
    case_conn: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    scope: DigestScope,
    algorithm: DigestAlgorithm,
    target: DigestTarget<'_>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    crate::digest_service::calculate_with_scope(
        case_conn,
        case_root,
        case_id,
        scope,
        algorithm,
        target,
        crate::digest_service::DigestExecution {
            cancelled: &cancelled,
            progress: &|_, _| {},
        },
        None,
    )
}

#[path = "digest_service/captured.rs"]
mod captured;

fn case_with_source(kind: DataSourceKind, path: &str) -> (CaseWriteSession, CaseId) {
    let connection = persistence_sqlite::CaseWriteSession::open_in_memory().expect("connection");
    connection.run_migrations().expect("migrations");
    let case_id = CaseId("digest-case".to_string());
    CaseRepo::new(&connection)
        .create(&CaseMeta {
            id: case_id.clone(),
            name: "Digest test".to_string(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .expect("case");
    let source = DataSource {
        id: DataSourceId("source-1".to_string()),
        name: "source-1".to_string(),
        kind,
        source_path: path.into(),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&connection)
        .insert_with_storage(
            &case_id,
            &source,
            &persistence_source::control::source_storage("source-1", Some("windows"), None),
        )
        .expect("source");
    (connection, case_id)
}

#[test]
fn missing_logical_disk_digest_does_not_inspect_evidence() {
    let (connection, case_id) = case_with_source(DataSourceKind::Raw, "unavailable.raw");
    assert_eq!(
        crate::digest_service::current_logical_disk_sha256(
            &connection,
            Path::new("."),
            &case_id,
            "source-1",
        )
        .unwrap(),
        None
    );
    assert!(matches!(
        crate::digest_service::current_logical_disk_sha256(
            &connection,
            Path::new("."),
            &case_id,
            "missing",
        ),
        Err(DigestServiceError::NotFound)
    ));
}

#[test]
fn unsupported_partition_scope_fails_closed() {
    let mut connection = CaseWriteSession::open_in_memory().expect("connection");
    let result = calculate_evidence_digest(
        &mut connection,
        Path::new("."),
        &CaseId("case".into()),
        DigestScope::Partition,
        DigestAlgorithm::Sha256,
        DigestTarget {
            data_source_id: Some("source"),
            file_id: None,
            partition_index: Some(0),
        },
    );
    assert!(matches!(
        result,
        Err(DigestServiceError::NotFound
            | DigestServiceError::Unsupported
            | DigestServiceError::Database(_))
    ));
}

#[test]
fn logical_disk_scope_rejects_unreadable_e01() {
    let (mut connection, case_id) = case_with_source(DataSourceKind::E01, "sample.E01");
    let result = calculate_evidence_digest(
        &mut connection,
        Path::new("."),
        &case_id,
        DigestScope::LogicalDisk,
        DigestAlgorithm::Sha256,
        DigestTarget {
            data_source_id: Some("source-1"),
            file_id: None,
            partition_index: None,
        },
    );
    assert!(matches!(result, Err(DigestServiceError::Hash(_))));
}

#[test]
fn logical_disk_scope_uses_physical_reader_for_local_disk() {
    let (mut connection, case_id) =
        case_with_source(DataSourceKind::LocalDisk, r"\\.\PhysicalDrive9999");
    let result = calculate_evidence_digest(
        &mut connection,
        Path::new("."),
        &case_id,
        DigestScope::LogicalDisk,
        DigestAlgorithm::Sha256,
        DigestTarget {
            data_source_id: Some("source-1"),
            file_id: None,
            partition_index: None,
        },
    );
    assert!(matches!(
        result,
        Err(DigestServiceError::Hash(
            crate::hash_service::EvidenceHashError::Io { .. }
        ))
    ));
}

#[test]
fn logical_disk_scope_hashes_the_virtual_bytes_of_raw_images() {
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-digest-service");
    std::fs::create_dir_all(&scratch).unwrap();
    let directory = tempfile::tempdir_in(scratch).expect("directory");
    let path = directory.path().join("disk.raw");
    std::fs::write(&path, b"logical disk bytes").expect("image");
    let (mut connection, case_id) = case_with_source(DataSourceKind::Raw, path.to_str().unwrap());
    let snapshot =
        crate::source_runtime::snapshot::SourceSnapshot::capture(std::slice::from_ref(&path))
            .unwrap();
    persistence_sqlite::repositories::SourceRevisionRepo::new(&connection)
        .bind(
            &case_id.0,
            "source-1",
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId("raw-digest-acquisition".into()),
                18,
                Some(snapshot.metadata_identity()),
            ),
            false,
        )
        .unwrap();
    let result = calculate_evidence_digest(
        &mut connection,
        Path::new("."),
        &case_id,
        DigestScope::LogicalDisk,
        DigestAlgorithm::Sha256,
        DigestTarget {
            data_source_id: Some("source-1"),
            file_id: None,
            partition_index: None,
        },
    )
    .expect("raw logical digest");
    assert_eq!(
        result.value,
        infrastructure::hashing::digest_bytes(
            b"logical disk bytes",
            infrastructure::hashing::HashAlgorithm::Sha256
        )
    );
    assert_eq!(result.byte_length, 18);
}

#[test]
fn explicit_e01_digests_keep_container_and_logical_scopes_without_rebinding_bootstrap_revision() {
    use domain::structure::{AcquisitionId, SourceRevisionContent};
    use persistence_sqlite::repositories::CapturedEvidenceDigest;
    use persistence_sqlite::repositories::EvidenceDigestRepo;
    use persistence_sqlite::repositories::EvidenceLineageRepo;
    use persistence_sqlite::repositories::SourceRevisionRepo;

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let (mut connection, case) = case_with_source(DataSourceKind::E01, path.to_str().unwrap());
    let snapshot =
        crate::source_runtime::snapshot::SourceSnapshot::capture(std::slice::from_ref(&path))
            .unwrap();
    let content = SourceRevisionContent::observed(
        AcquisitionId("explicit-digest-acquisition".into()),
        4096,
        Some(snapshot.metadata_identity()),
    );
    let reference = SourceRevisionRepo::new(&connection)
        .bind(&case.0, "source-1", &content, false)
        .unwrap();
    let mut results = Vec::new();
    for scope in [DigestScope::ContainerSet, DigestScope::LogicalDisk] {
        results.push(
            calculate_evidence_digest(
                &mut connection,
                Path::new("."),
                &case,
                scope,
                DigestAlgorithm::Sha256,
                DigestTarget {
                    data_source_id: Some("source-1"),
                    file_id: None,
                    partition_index: None,
                },
            )
            .unwrap(),
        );
    }
    let stored = EvidenceDigestRepo::new(&connection)
        .list(&case.0, "source-1", None, None)
        .unwrap();
    assert_eq!(stored.len(), 2);
    for (scope, result) in ["ContainerSet", "LogicalDisk"].into_iter().zip(&results) {
        let record = stored.iter().find(|record| record.scope == scope).unwrap();
        assert_eq!(record.value, result.value);
        assert_eq!(record.byte_length, result.byte_length);
        assert_eq!(record.status, "completed");
        let captured = CapturedEvidenceDigest {
            capture: domain::structure::SourceCaptureRef::new(
                reference.clone(),
                content.acquisition_id.clone(),
            )
            .unwrap(),
            digest: record.clone(),
        };
        let assertion = captured.assertion().unwrap();
        let immutable = EvidenceLineageRepo::new(&connection)
            .version(&case.0, assertion.identity().version_id())
            .unwrap()
            .unwrap();
        assert_eq!(immutable.version, assertion);
        assert_eq!(
            serde_json::from_value::<CapturedEvidenceDigest>(
                immutable.version.definition().payload.clone()
            )
            .unwrap(),
            captured
        );
    }
    assert_eq!(
        results[0].byte_length,
        std::fs::metadata(&path).unwrap().len()
    );
    assert_eq!(results[1].byte_length, 4096);
    assert_ne!(results[0].value, results[1].value);
    assert_eq!(
        crate::digest_service::current_logical_disk_sha256(
            &connection,
            Path::new("."),
            &case,
            "source-1",
        )
        .unwrap(),
        Some(results[1].value.clone())
    );
    assert_eq!(
        SourceRevisionRepo::new(&connection)
            .current(&case.0, "source-1")
            .unwrap(),
        (reference, content)
    );
}
