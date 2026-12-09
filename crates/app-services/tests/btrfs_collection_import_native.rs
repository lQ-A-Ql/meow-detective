use std::{
    fs::File,
    io::Read,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::case_service;
use domain::structure::{
    ByteRangeSet, ReadDemand, ReadIntent, ReadPriority, ReadVerification, SourceRevisionRef,
    StructureAttemptRef,
};
use evidence_access::file_service;
use evidence_access::structure_access::{
    verify_registered_access, RegisteredAccessRequest, RegisteredFileSession,
    BTRFS_FILE_TARGET_PREFIX,
};
use persistence_source::control as source_db;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, job_repo::JobRepo, source_revision_repo::SourceRevisionRepo,
    storage_object_repo::StorageObjectRepo,
};
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::verification::VerificationBatch;
use source_reconstruction::cluster_service;

#[path = "support/native_member_catalog.rs"]
mod native_member_catalog;
#[path = "support/native_source_processing.rs"]
mod native_source_processing;

fn file_request(
    source: &SourceRevisionRef,
    file: &domain::FileEntry,
    attempt: &StructureAttemptRef,
) -> RegisteredAccessRequest {
    RegisteredAccessRequest {
        demand: ReadDemand::new(
            source.clone(),
            format!("{BTRFS_FILE_TARGET_PREFIX}{}", file.id.0),
            ReadIntent::ContentRead,
            ByteRangeSet::full(file.size.unwrap()).unwrap(),
            ReadPriority::Interactive,
            None,
            false,
            vec!["btrfs-native-acceptance".into()],
            ReadVerification::ContentDigest,
        )
        .unwrap()
        .with_attempt(attempt.clone())
        .unwrap(),
        file_id: Some(file.id.clone()),
    }
}

fn exercise(profile: &str, members: usize) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/btrfs-pool");
    let scratch = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces");
    std::fs::create_dir_all(&scratch).unwrap();
    let workspace = tempfile::tempdir_in(scratch).unwrap();
    let images = workspace.path().join("images");
    std::fs::create_dir(&images).unwrap();
    for index in 0..members {
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(
                    fixtures
                        .join(profile)
                        .join(format!("member-{index}.raw.gz")),
                )
                .unwrap(),
            ),
            &mut File::create(images.join(format!("member-{index}.raw"))).unwrap(),
        )
        .unwrap();
    }
    let import =
        cluster_service::plan_linux_evidence_set_import(&images, Some(profile.into())).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let collection = import.prepare_shared_sources(&cancel).unwrap();
    assert_eq!(collection.btrfs_pools().len(), 1);
    assert_eq!(collection.btrfs_pools()[0].members.len(), members);
    let configs = import
        .member_import_configs_from_plan(collection.clone())
        .unwrap();
    let case = case_service::create_case(workspace.path(), "Btrfs device pool", None).unwrap();
    let connection = case.connection().unwrap();
    cluster_service::register_linux_evidence_set_import(&connection, &case.meta.id, &import)
        .unwrap();
    cluster_service::write_linux_evidence_set_manifest(&case.case_root, &import).unwrap();
    for config in configs.into_iter().rev() {
        let job = JobRepo::new(&connection)
            .create(&case.meta.id.0, "Btrfs physical member")
            .unwrap();
        let (_, catalog) = native_member_catalog::build(
            &connection,
            &case.case_root,
            &case.meta.id,
            config,
            &job,
            &cancel,
        );
        assert_eq!(catalog.counts.failed, 0);
    }
    cluster_service::validate_collection_publication(
        &connection,
        &case.case_root,
        &case.meta.id,
        &import,
        &collection,
        &cancel,
    )
    .unwrap();
    let physical = DataSourceRepo::new(&connection)
        .find_by_case(&case.meta.id)
        .unwrap();
    assert_eq!(physical.len(), members);
    for source in &physical {
        let (reference, _) = SourceRevisionRepo::new(&connection)
            .current(&case.meta.id.0, &source.id.0)
            .unwrap();
        assert!(persistence_sqlite::repositories::structure_observation_repo::StructureObservationRepo::new(&connection)
            .count_published(&reference).unwrap() > 0);
        let source_connection = source_db::open_source_db(&case.case_root, &source.id).unwrap();
        assert!(FileRepo::new(&source_connection)
            .find_by_partition_and_path(&source.id, 0, "evidence.bin")
            .unwrap()
            .is_none());
    }
    let inputs = physical
        .iter()
        .map(|source| {
            SourceRevisionRepo::new(&connection)
                .current(&case.meta.id.0, &source.id.0)
                .unwrap()
                .0
        })
        .collect::<Vec<_>>();
    let source = cluster_service::materialize_btrfs_pool(
        &connection,
        &case.case_root,
        &case.meta.id,
        &collection.btrfs_pools()[0],
        &inputs,
        &cancel,
    )
    .unwrap();
    let source = &source;
    assert_eq!(source.kind, domain::DataSourceKind::BtrfsPool);
    let repeated = cluster_service::materialize_btrfs_pool(
        &connection,
        &case.case_root,
        &case.meta.id,
        &collection.btrfs_pools()[0],
        &inputs,
        &cancel,
    )
    .unwrap();
    assert_eq!(source.id, repeated.id);
    assert_eq!(
        DataSourceRepo::new(&connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .len(),
        members + 1
    );
    let version = StorageObjectRepo::new(&connection)
        .version_for_source(&case.meta.id.0, &source.id.0)
        .unwrap()
        .unwrap();
    assert!(matches!(
        version.native_versions[0],
        domain::structure::NativeVersion::Btrfs { .. }
    ));
    assert_eq!(version.parent_source_revisions.len(), members);
    connection.execute(
        "UPDATE data_source_catalog_publications SET state='prepared', published_at=NULL WHERE data_source_id=?1",
        [&source.id.0]).unwrap();
    connection
        .execute(
            "UPDATE data_source_processing_phases SET state='running', completed_at=NULL,
         lease_expires_at='2000-01-01 00:00:00' WHERE data_source_id=?1 AND phase='catalog'",
            [&source.id.0],
        )
        .unwrap();
    DataSourceRepo::new(&connection)
        .update_import_state(&source.id, "pending", None)
        .unwrap();
    assert_eq!(
        cluster_service::materialize_btrfs_pool(
            &connection,
            &case.case_root,
            &case.meta.id,
            &collection.btrfs_pools()[0],
            &inputs,
            &cancel
        )
        .unwrap()
        .id,
        source.id
    );
    native_source_processing::execute(
        &connection,
        &case.case_root,
        &case.meta.id,
        &source.id,
        &cancel,
    );
    let processing = persistence_sqlite::repositories::processing_phase_repo::DataSourceProcessingPhaseRepo::new(&connection)
        .list_for_data_source(&source.id).unwrap();
    assert_eq!(processing.len(), 1);
    assert!(processing.iter().all(|phase| phase.state
        == persistence_sqlite::repositories::processing_phase_repo::ProcessingPhaseState::Ready));
    let source_connection =
        source_db::open_registered_source_db(&connection, &case.case_root, &source.id).unwrap();
    let file = FileRepo::new(&source_connection)
        .find_by_partition_and_path(&source.id, 0, "evidence.bin")
        .unwrap()
        .unwrap();
    let expected = std::fs::read(fixtures.join("oracle.bin")).unwrap();
    let cache = file_service::FileHeaderReadCache::new(case.meta.id.0.clone());
    assert_eq!(
        cache
            .read_file_header_by_id(&source_connection, &file.id, 257)
            .unwrap(),
        expected[..257]
    );
    let reference = SourceRevisionRepo::new(&connection)
        .current(&case.meta.id.0, &source.id.0)
        .unwrap()
        .0;
    let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
        &connection,
        &case.case_root,
        &reference,
    )
    .unwrap();
    let mut context = file_service::SourceReadContext::new_bound(
        &source_connection,
        &connection,
        &case.case_root,
        scope,
    )
    .unwrap();
    let mut stream = match context.open_file_range_by_id(&file.id).unwrap() {
        file_service::RangeContentReader::Seekable(reader) => reader,
        _ => panic!("Btrfs file should provide bounded seekable content"),
    };
    let mut actual = Vec::new();
    stream.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    {
        let revisions = SourceRevisionRepo::new(&connection);
        let reference = revisions.current(&case.meta.id.0, &source.id.0).unwrap().0;
        let dependencies = revisions.dependency_revisions(&reference).unwrap();
        assert_eq!(dependencies.len(), members + 1);
        assert!(dependencies.contains(&reference));
        for parent in &version.parent_source_revisions {
            assert!(dependencies.contains(parent));
        }
        assert_eq!(
            StorageObjectRepo::new(&connection)
                .version_by_id(&case.meta.id.0, &version.id.0)
                .unwrap()
                .unwrap(),
            version
        );
        let bound_parents = revisions.inputs(&case.meta.id.0, &source.id.0).unwrap();
        assert_eq!(bound_parents.len(), version.parent_source_revisions.len());
        assert!(bound_parents
            .iter()
            .all(|parent| version.parent_source_revisions.contains(parent)));
        let session =
            RegisteredFileSession::open(&connection, &case.case_root, reference.clone(), &cancel)
                .unwrap();
        assert_eq!(session.target_prefix(), BTRFS_FILE_TARGET_PREFIX);
        let attempt = StructureAttemptRef {
            attempt_id: format!("btrfs-{profile}-files"),
            owner: "btrfs-native-acceptance".into(),
        };
        let deep_attempt = StructureAttemptRef {
            attempt_id: format!("btrfs-{profile}-deep"),
            owner: "btrfs-native-acceptance".into(),
        };
        let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
        let deep_batch = VerificationBatch::new_deep(Some(deep_attempt.clone())).unwrap();
        let mut files = Vec::new();
        FileRepo::new(&source_connection)
            .visit_all(Some(&source.id.0), |entry| {
                if entry.is_file() && entry.size.is_some_and(|size| size > 0) {
                    files.push(entry);
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(files.len(), 2);
        let mut proofs = Vec::new();
        let mut deep_proofs = Vec::new();
        let mut verified_file_bytes = 0;
        for entry in &files {
            let oracle = if entry.id == file.id {
                expected.as_slice()
            } else {
                assert_eq!(
                    entry.path.strip_prefix("[P0]/").unwrap_or(&entry.path),
                    "nested/identity.txt"
                );
                b"Btrfs native multi-device evidence\n".as_slice()
            };
            assert_eq!(entry.size, Some(oracle.len() as u64));
            assert_eq!(
                session.file_entry(&entry.id).unwrap().data_source_id,
                source.id
            );
            let expected_sha256 = hex::encode(Sha256::digest(oracle));
            let proof = session
                .verify(
                    &connection,
                    &case.case_root,
                    file_request(&reference, entry, &attempt),
                    &batch,
                    Some(&expected_sha256),
                    false,
                    &cancel,
                )
                .unwrap();
            proof.validate().unwrap();
            assert_eq!(
                proof.receipt().target_fingerprint,
                format!("{BTRFS_FILE_TARGET_PREFIX}{}", entry.id.0)
            );
            assert_eq!(proof.receipt().bytes_verified, oracle.len() as u64);
            assert_eq!(proof.receipt().output_sha256, expected_sha256);
            assert_eq!(proof.receipt().dependency_revisions, dependencies);
            assert_eq!(proof.receipt().attempt, attempt);
            assert!(proof.receipt().ranges.is_full());
            let repeated = verify_registered_access(
                &connection,
                &case.case_root,
                file_request(&reference, entry, &attempt),
                &batch,
                &version.adapter_version,
                Some(&expected_sha256),
                false,
                &cancel,
            )
            .unwrap();
            assert_eq!(repeated.receipt(), proof.receipt());
            let deep = session
                .verify(
                    &connection,
                    &case.case_root,
                    file_request(&reference, entry, &deep_attempt),
                    &deep_batch,
                    Some(&expected_sha256),
                    false,
                    &cancel,
                )
                .unwrap();
            deep.validate().unwrap();
            assert_eq!(deep.receipt().output_sha256, expected_sha256);
            assert_eq!(deep.receipt().bytes_verified, oracle.len() as u64);
            assert_eq!(deep.receipt().dependency_revisions, dependencies);
            assert_eq!(deep.receipt().attempt, deep_attempt);
            assert!(deep.receipt().ranges.is_full());
            verified_file_bytes += oracle.len() as u64;
            proofs.push(proof);
            deep_proofs.push(deep);
        }
        assert_eq!(batch.stats().unwrap().verified_bytes, verified_file_bytes);
        let ancestor_bytes = version
            .parent_source_revisions
            .iter()
            .map(|parent| {
                revisions
                    .current(&parent.case_id, &parent.source_id)
                    .unwrap()
                    .1
                    .logical_size
            })
            .sum::<u64>();
        assert_eq!(ancestor_bytes, members as u64 * 268435456);
        assert_eq!(
            deep_batch.stats().unwrap().verified_bytes,
            ancestor_bytes + verified_file_bytes
        );
        let mut unsupported = collection.btrfs_pools()[0].clone();
        unsupported.identity.profiles = vec!["unknown-profile".into()];
        assert!(matches!(
            evidence_access::btrfs_pool::open_filesystem(&unsupported, &cancel),
            Err(evidence_access::btrfs_pool::BtrfsSourceError::Identity)
        ));
        let plan = &collection.btrfs_pools()[0];
        let inputs = SourceRevisionRepo::new(&connection)
            .inputs(&case.meta.id.0, &source.id.0)
            .unwrap();
        assert!(cluster_service::materialize_btrfs_pool(
            &connection,
            &case.case_root,
            &case.meta.id,
            plan,
            &inputs,
            &AtomicBool::new(true)
        )
        .is_err());
        let mut foreign = inputs.clone();
        foreign[0].case_id = uuid::Uuid::new_v4().to_string();
        assert!(cluster_service::materialize_btrfs_pool(
            &connection,
            &case.case_root,
            &case.meta.id,
            plan,
            &foreign,
            &cancel
        )
        .is_err());
        let original_publication =
        persistence_sqlite::repositories::catalog_publication_repo::CatalogPublicationRepo::new(
            &connection,
        )
        .find(&source.id)
        .unwrap()
        .unwrap();
        connection
        .execute(
            "UPDATE data_source_catalog_publications SET catalog_digest=?1 WHERE data_source_id=?2",
            rusqlite::params!["f".repeat(64), source.id.0],
        )
        .unwrap();
        assert!(cluster_service::materialize_btrfs_pool(
            &connection,
            &case.case_root,
            &case.meta.id,
            plan,
            &inputs,
            &cancel
        )
        .is_err());
        connection
        .execute(
            "UPDATE data_source_catalog_publications SET catalog_digest=?1 WHERE data_source_id=?2",
            rusqlite::params![original_publication.catalog_digest, source.id.0],
        )
        .unwrap();
        assert_eq!(stream.read(&mut []).unwrap(), 0);
        let revisions = SourceRevisionRepo::new(&connection);
        let (_, mut content) = revisions
            .current(&case.meta.id.0, &inputs[0].source_id)
            .unwrap();
        content.metadata_identity = Some(uuid::Uuid::new_v4().to_string());
        revisions
            .bind(&case.meta.id.0, &inputs[0].source_id, &content, true)
            .unwrap();
        assert!(stream.read(&mut []).is_err());
        assert!(cache
            .read_file_header_by_id(&source_connection, &file.id, 16)
            .is_err());
        for proof in proofs.iter().chain(&deep_proofs) {
            assert!(proof.validate().is_err());
        }
        assert!(session.file_entry(&file.id).is_err());
        assert!(session
            .verify(
                &connection,
                &case.case_root,
                file_request(&reference, &file, &attempt),
                &batch,
                Some(&hex::encode(Sha256::digest(&expected))),
                false,
                &cancel,
            )
            .is_err());
        assert!(
            RegisteredFileSession::open(&connection, &case.case_root, reference, &cancel).is_err()
        );
    }
    drop(stream);
    drop(context);
    drop(cache);
    drop(source_connection);
    case_service::delete_data_source_in(&connection, &case.case_root, &source.id.0).unwrap();
    assert_eq!(
        DataSourceRepo::new(&connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .len(),
        members
    );
    assert!(source.source_path.exists());
    for parent in physical {
        assert!(parent.source_path.exists());
    }
}

#[test]
fn native_single_pool_import_publishes_only_its_logical_catalog() {
    exercise("single", 2);
}

#[test]
fn native_raid0_pool_import_publishes_only_its_logical_catalog() {
    exercise("raid0", 2);
}

#[test]
fn native_raid1_pool_import_publishes_only_its_logical_catalog() {
    exercise("raid1", 2);
}

#[test]
fn native_raid10_pool_import_publishes_only_its_logical_catalog() {
    exercise("raid10", 4);
}
