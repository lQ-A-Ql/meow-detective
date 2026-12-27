use super::*;
use domain::structure::{
    ByteRangeSet, ReadDemand, ReadIntent, ReadPriority, ReadVerification, SourceRevisionRef,
    StructureAttemptRef,
};
use evidence_access::structure_access::{
    verify_registered_access, RegisteredAccessRequest, RegisteredFileSession,
    CEPHFS_FILE_TARGET_PREFIX,
};
use source_kernel::source_runtime::VerificationBatch;

fn file_request(
    source: &SourceRevisionRef,
    attempt: &StructureAttemptRef,
    intent: ReadIntent,
) -> RegisteredAccessRequest {
    RegisteredAccessRequest {
        demand: ReadDemand::new(
            source.clone(),
            format!("{CEPHFS_FILE_TARGET_PREFIX}{FILE_ENTRY_ID}"),
            intent,
            ByteRangeSet::full(FILE_CONTENT.len() as u64).unwrap(),
            ReadPriority::Interactive,
            None,
            false,
            vec!["cephfs-range-test".into()],
            ReadVerification::ContentDigest,
        )
        .unwrap()
        .with_attempt(attempt.clone())
        .unwrap(),
        file_id: Some(domain::FileEntryId(FILE_ENTRY_ID.into())),
    }
}

#[test]
fn generated_parent_catalog_verification_rejects_changed_metadata_before_reuse() {
    use evidence_access::structure_access::RegisteredFileSessionError;
    let mut fixture = fixture_with_parents(|root, name| {
        let path = root.join(format!("{name}.raw"));
        std::fs::write(&path, testing::builders::linux_root_ext4_image()).unwrap();
        (path, DataSourceKind::Raw)
    });
    let source = materialize(&mut fixture, true);
    let (reference, _) = SourceRevisionRepo::new(&fixture.case_conn)
        .current(&fixture.case_id.0, &source.data_source.id.0)
        .unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let session = RegisteredFileSession::open(
        &fixture.case_conn,
        fixture.root.path(),
        reference.clone(),
        &cancel,
    )
    .unwrap();
    let mut file = session
        .file_entry(&domain::FileEntryId(FILE_ENTRY_ID.into()))
        .unwrap();
    let attempt = StructureAttemptRef {
        attempt_id: "catalog-entry".into(),
        owner: "verification".into(),
    };
    let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
    let verify = |entry: &domain::FileEntry| {
        session.verify_catalog_entry(
            &fixture.case_conn,
            fixture.root.path(),
            file_request(&reference, &attempt, ReadIntent::ContentRead),
            &batch,
            entry,
            &cancel,
        )
    };
    let receipt = verify(&file).unwrap();
    assert_eq!(
        receipt.receipt().output_sha256,
        hex::encode(sha2::Sha256::digest(FILE_CONTENT))
    );
    file.path.push_str(".changed");
    assert!(matches!(
        verify(&file),
        Err(RegisteredFileSessionError::EntryChanged)
    ));
}

#[test]
fn cephfs_structure_execution_verifies_actual_file_bytes_and_records_complete_coverage() {
    let mut fixture = fixture();
    let source = materialize(&mut fixture, true);
    let revisions = SourceRevisionRepo::new(&fixture.case_conn);
    let (reference, _) = revisions
        .current(&fixture.case_id.0, &source.data_source.id.0)
        .unwrap();
    let dependencies = revisions.dependency_revisions(&reference).unwrap();
    assert_eq!(dependencies.len(), 4);
    assert!(dependencies.contains(&reference));
    for parent in ["osd-0", "osd-1", "osd-2"] {
        assert!(dependencies.contains(&revisions.current(&fixture.case_id.0, parent).unwrap().0));
    }
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let session = RegisteredFileSession::open(
        &fixture.case_conn,
        fixture.root.path(),
        reference.clone(),
        &cancel,
    )
    .unwrap();
    assert_eq!(session.target_prefix(), CEPHFS_FILE_TARGET_PREFIX);
    let file = session
        .file_entry(&domain::FileEntryId(FILE_ENTRY_ID.into()))
        .unwrap();
    assert_eq!(file.data_source_id, source.data_source.id);
    assert_eq!(file.size, Some(FILE_CONTENT.len() as u64));
    let attempt = StructureAttemptRef {
        attempt_id: "cephfs-verification".into(),
        owner: "range-owner".into(),
    };
    let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
    let expected_sha256 = hex::encode(sha2::Sha256::digest(FILE_CONTENT));
    let proof = session
        .verify(
            &fixture.case_conn,
            fixture.root.path(),
            file_request(&reference, &attempt, ReadIntent::MetadataInspection),
            &batch,
            Some(&expected_sha256),
            false,
            &cancel,
        )
        .unwrap();
    proof.validate().unwrap();
    let receipt = proof.receipt();
    assert_eq!(receipt.source_revision, reference);
    assert_eq!(receipt.bytes_verified, FILE_CONTENT.len() as u64);
    assert_eq!(receipt.output_sha256, expected_sha256);
    assert_eq!(
        receipt.expected_sha256.as_deref(),
        Some(expected_sha256.as_str())
    );
    assert_eq!(receipt.dependency_revisions, dependencies);
    assert_eq!(receipt.attempt, attempt);
    assert!(receipt.ranges.is_full());
    assert_eq!(receipt.ranges.covered_bytes(), FILE_CONTENT.len() as u64);
    let version = persistence_sqlite::repositories::StorageObjectRepo::new(&fixture.case_conn)
        .version_for_source(&fixture.case_id.0, &source.data_source.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.adapter_version, version.adapter_version);
    let repeated = verify_registered_access(
        &fixture.case_conn,
        fixture.root.path(),
        file_request(&reference, &attempt, ReadIntent::MetadataInspection),
        &batch,
        &version.adapter_version,
        Some(&expected_sha256),
        false,
        &cancel,
    )
    .unwrap();
    assert_eq!(repeated.receipt(), proof.receipt());
    assert_eq!(
        batch.stats().unwrap().verified_bytes,
        FILE_CONTENT.len() as u64
    );
    for foreign_attempt in [
        StructureAttemptRef {
            attempt_id: "another-attempt".into(),
            owner: attempt.owner.clone(),
        },
        StructureAttemptRef {
            attempt_id: attempt.attempt_id.clone(),
            owner: "another-owner".into(),
        },
    ] {
        assert!(session
            .verify(
                &fixture.case_conn,
                fixture.root.path(),
                file_request(&reference, &foreign_attempt, ReadIntent::MetadataInspection),
                &batch,
                Some(&expected_sha256),
                false,
                &cancel,
            )
            .is_err());
    }
    proof.validate().unwrap();
    let deep_attempt = StructureAttemptRef {
        attempt_id: "cephfs-deep-verification".into(),
        owner: "range-owner".into(),
    };
    let deep_batch = VerificationBatch::new_deep(Some(deep_attempt.clone())).unwrap();
    let deep = session
        .verify(
            &fixture.case_conn,
            fixture.root.path(),
            file_request(&reference, &deep_attempt, ReadIntent::ContentRead),
            &deep_batch,
            Some(&expected_sha256),
            false,
            &cancel,
        )
        .unwrap();
    deep.validate().unwrap();
    assert_eq!(deep.receipt().output_sha256, expected_sha256);
    assert_eq!(deep.receipt().bytes_verified, FILE_CONTENT.len() as u64);
    assert_eq!(deep.receipt().dependency_revisions, dependencies);
    assert_eq!(deep.receipt().attempt, deep_attempt);
    assert!(deep.receipt().ranges.is_full());
    let ancestor_bytes = dependencies
        .iter()
        .filter(|parent| *parent != &reference)
        .map(|parent| {
            assert!(revisions
                .inputs(&parent.case_id, &parent.source_id)
                .unwrap()
                .is_empty());
            revisions
                .current(&parent.case_id, &parent.source_id)
                .unwrap()
                .1
                .logical_size
        })
        .sum::<u64>();
    assert!(ancestor_bytes > 0);
    assert_eq!(
        deep_batch.stats().unwrap().verified_bytes,
        ancestor_bytes + FILE_CONTENT.len() as u64
    );
}

#[test]
fn cached_cephfs_file_reader_rejects_a_changed_parent_after_its_first_success() {
    let mut fixture = fixture();
    let source = materialize(&mut fixture, true);
    let control = persistence_source::SourceReadSession::open_registered(
        &fixture.case_conn,
        fixture.root.path(),
        &source.data_source.id,
    )
    .unwrap();
    let reference = SourceRevisionRepo::new(&fixture.case_conn)
        .current(&fixture.case_id.0, &source.data_source.id.0)
        .unwrap()
        .0;
    let scope = evidence_access::source_runtime::acquire_catalog_scope(
        &fixture.case_conn,
        fixture.root.path(),
        &reference,
    )
    .unwrap();
    let mut context = evidence_access::file_service::SourceReadContext::new_bound(
        &control,
        &fixture.case_conn,
        fixture.root.path(),
        scope,
    )
    .unwrap();
    let file_id = domain::FileEntryId(FILE_ENTRY_ID.into());
    let reference = SourceRevisionRepo::new(&fixture.case_conn)
        .current(&fixture.case_id.0, &source.data_source.id.0)
        .unwrap()
        .0;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let session = RegisteredFileSession::open(
        &fixture.case_conn,
        fixture.root.path(),
        reference.clone(),
        &cancel,
    )
    .unwrap();
    let attempt = StructureAttemptRef {
        attempt_id: "cephfs-parent-lifecycle".into(),
        owner: "range-owner".into(),
    };
    let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
    let expected = hex::encode(sha2::Sha256::digest(FILE_CONTENT));
    let proof = session
        .verify(
            &fixture.case_conn,
            fixture.root.path(),
            file_request(&reference, &attempt, ReadIntent::ContentRead),
            &batch,
            Some(&expected),
            false,
            &cancel,
        )
        .unwrap();
    proof.validate().unwrap();
    assert_eq!(
        context
            .read_extraction_chunk_by_id(&file_id, 0, 4096)
            .unwrap(),
        FILE_CONTENT
    );
    let revisions = SourceRevisionRepo::new(&fixture.case_conn);
    let (_, mut parent) = revisions.current(&fixture.case_id.0, "osd-0").unwrap();
    parent.metadata_identity = Some("changed-parent".into());
    parent.metadata_identity_status = domain::structure::DigestVerification::Recorded;
    revisions
        .bind(&fixture.case_id.0, "osd-0", &parent, true)
        .unwrap();
    assert!(context
        .read_extraction_chunk_by_id(&file_id, 0, 4096)
        .is_err());
    assert!(proof.validate().is_err());
    assert!(session.file_entry(&file_id).is_err());
    assert!(session
        .verify(
            &fixture.case_conn,
            fixture.root.path(),
            file_request(&reference, &attempt, ReadIntent::ContentRead),
            &batch,
            Some(&expected),
            false,
            &cancel,
        )
        .is_err());
    assert!(RegisteredFileSession::open(
        &fixture.case_conn,
        fixture.root.path(),
        reference,
        &cancel,
    )
    .is_err());
}
