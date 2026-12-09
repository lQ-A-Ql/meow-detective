#[path = "support/target_control_btrfs.rs"]
mod btrfs_fixture;
#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_run.rs"]
mod runs;
use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

use domain::{
    structure::{NativeReadObservation, NativeVersion, StructureAttemptRef},
    DataSourceId,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, storage_object_repo::StorageObjectRepo,
};
use structure_runtime::structure_runtime::{
    namespace_file_verifier::NamespaceFileVerifier,
    native_read_trace::{NativeTraceOutcome, NativeTraceReader},
};

fn verify_btrfs(profile: &str, members: usize) {
    let started = std::time::Instant::now();
    let case = fixture::Fixture::new();
    let capture = btrfs_fixture::source_profile(&case, profile, members);
    let cancel = AtomicBool::new(false);
    let policy = case.request(vec![capture.clone()]).resource_policy;
    let control = persistence_source::control::open_registered_source_db_read_only(
        &case.connection,
        case.root.path(),
        &DataSourceId(capture.source.source_id.clone()),
    )
    .unwrap();
    let files = persistence_source::repositories::file_repo::FileRepo::new(&control)
        .find_by_data_source(&DataSourceId(capture.source.source_id.clone()))
        .unwrap();
    let file = files
        .into_iter()
        .find(|entry| entry.name == "evidence.bin")
        .unwrap();
    let expected = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/btrfs-pool/oracle.bin"),
    )
    .unwrap();
    let verifier = NamespaceFileVerifier::new(
        &case.connection,
        case.root.path(),
        capture.source.clone(),
        StructureAttemptRef {
            attempt_id: format!("stage-d-{profile}"),
            owner: "native-pool-read".into(),
        },
        &policy,
        &cancel,
    )
    .unwrap();
    let proof = verifier
        .verify(
            &case.connection,
            case.root.path(),
            &file,
            None,
            &policy,
            &cancel,
        )
        .unwrap();
    let receipt = proof.receipt();
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(&expected)
    );
    assert_eq!(receipt.bytes_verified, expected.len() as u64);
    let version = StorageObjectRepo::new(&case.connection)
        .version_for_source(&case.case_id.0, &capture.source.source_id)
        .unwrap()
        .unwrap();
    assert!(
        matches!(&version.native_versions[0], NativeVersion::Btrfs { generation, .. } if *generation > 0)
    );
    let mut trace = NativeTraceReader::open(case.root.path(), receipt)
        .unwrap()
        .unwrap();
    let mut bytes = 0;
    let mut observations = 0;
    let mut content_reads = 0;
    let mut raw_readers = std::collections::BTreeMap::new();
    while let Some(page) = trace.next_page().unwrap() {
        for record in &page.records {
            let plan = trace.plan_for(record).unwrap();
            assert_eq!(
                plan.operations[0]
                    .operation
                    .mapping()
                    .unwrap()
                    .native_versions,
                version.native_versions
            );
            let NativeTraceOutcome::Succeeded { result } = &record.outcome else {
                panic!("native file read failed")
            };
            let range = record.attempt.range;
            assert_eq!(
                result.output_sha256,
                infrastructure::hashing::sha256_bytes(
                    &expected[range.start() as usize..range.end() as usize]
                )
            );
            bytes += result.bytes_read;
            for observation in record.attempt.native_reads.as_ref().unwrap() {
                let NativeReadObservation::Device {
                    source,
                    native_identity,
                    range,
                    bytes_read,
                    error_kind,
                } = observation
                else {
                    panic!("Btrfs device observation")
                };
                assert!(native_identity.starts_with("btrfs:"));
                assert!(receipt.dependency_revisions.contains(source));
                assert!(error_kind.is_none());
                assert_eq!(*bytes_read, range.length());
                let reader = raw_readers
                    .entry(source.source_id.clone())
                    .or_insert_with(|| {
                        evidence_core::RawImageReader::open(std::path::Path::new(
                            &DataSourceRepo::new(&case.connection)
                                .source_path(&DataSourceId(source.source_id.clone()))
                                .unwrap(),
                        ))
                        .unwrap()
                    });
                reader.seek(SeekFrom::Start(range.start())).unwrap();
                let mut actual = vec![0; *bytes_read as usize];
                reader.read_exact(&mut actual).unwrap();
                if actual.len() >= 64 && expected.windows(64).any(|bytes| bytes == &actual[..64]) {
                    content_reads += 1;
                }
                observations += 1;
            }
        }
    }
    assert_eq!(bytes, expected.len() as u64);
    assert!(
        observations > members,
        "native bootstrap and content must use actual device reads"
    );
    assert!(
        content_reads > 0,
        "observed device ranges must contain the native file oracle"
    );
    assert!(!file.id.0.is_empty());
    eprintln!(
        "stage-d Btrfs profile={profile} native_reads={observations} elapsed_ms={}",
        started.elapsed().as_millis()
    );
}

#[test]
fn btrfs_single_file_receipt_preserves_native_reads_and_fixed_version() {
    verify_btrfs("single", 2);
}
#[test]
fn btrfs_raid0_file_receipt_preserves_native_reads_and_fixed_version() {
    verify_btrfs("raid0", 2);
}
#[test]
fn btrfs_raid1_file_receipt_preserves_native_reads_and_fixed_version() {
    verify_btrfs("raid1", 2);
}
#[test]
fn btrfs_raid10_file_receipt_preserves_native_reads_and_fixed_version() {
    verify_btrfs("raid10", 4);
}

#[test]
fn btrfs_file_runtime_retains_authenticated_native_reads_in_its_file_receipt() {
    use domain::structure::{
        NamespaceOrdering, NamespaceQuery, StructureGoal, StructureSubmission, TargetSelector,
        TargetStatus,
    };
    use structure_runtime::structure_runtime::{
        native_catalog::{published_source_seed, register_native_catalog},
        run, source_scope_id, ExecutableRegistry, RuntimeStart,
    };
    let case = fixture::Fixture::new();
    let capture = btrfs_fixture::source(&case);
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let query = NamespaceQuery {
        filters: Default::default(),
        fields: std::collections::BTreeSet::from([
            source_kernel::source_runtime::namespace_snapshot::FILE_NAMESPACE_PROJECTION.into(),
        ]),
        ordering: NamespaceOrdering::Native {
            ordering_id:
                source_kernel::source_runtime::namespace_snapshot::FILE_NAMESPACE_ORDERING_ID.into(),
        },
        page_size: 8,
        cursor: None,
    };
    let snapshot = source_kernel::source_runtime::namespace_snapshot::FileNamespaceSnapshot::open(
        case.root.path(),
        capture.source.clone(),
        query,
        None,
        1024 * 1024,
    )
    .unwrap();
    let snapshot_id = snapshot.snapshot_id().to_owned();
    drop(snapshot);
    let control = persistence_source::control::open_registered_source_db_read_only(
        &case.connection,
        case.root.path(),
        &DataSourceId(capture.source.source_id.clone()),
    )
    .unwrap();
    let file = persistence_source::repositories::file_repo::FileRepo::new(&control)
        .find_by_data_source(&DataSourceId(capture.source.source_id.clone()))
        .unwrap()
        .into_iter()
        .find(|file| file.name == "evidence.bin")
        .unwrap();
    let mut request = case.request(vec![capture.clone()]);
    request.goals = std::collections::BTreeSet::from([StructureGoal::RangeRead]);
    request.resource_policy.page_rows = 8;
    request.resource_policy.readers = 8;
    let seed = published_source_seed(
        &case.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets = vec![TargetSelector::File {
        view_id: domain::structure::canonical_identity("native-source-view-v1", &capture).unwrap(),
        namespace_snapshot: snapshot_id,
        file_entry_id: file.id.clone(),
        stream: None,
        range: None,
    }];
    let owner = runs::running(
        &case.connection,
        &request,
        "btrfs-file-native",
        "btrfs-file-native-attempt",
        "btrfs-file-native-owner",
    );
    let mut registry = ExecutableRegistry::new(32).unwrap();
    register_native_catalog(&mut registry, vec![], None, None).unwrap();
    let report = run(
        RuntimeStart {
            connection: &case.connection,
            case_root: case.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(
        report.failed_activity_count, 0,
        "{:?} {:?}",
        report.target_results, report.unavailable_activities
    );
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let mut receipts = 0;
    for result in report.native_results.values() {
        let structure_runtime::structure_runtime::NativeActivityResult::Namespace(result) = result
        else {
            continue;
        };
        let mut pages = result.pages(case.root.path(), &cancel).unwrap();
        while let Some(page) = pages.next_page().unwrap() {
            for receipt in page.file_receipts {
                assert_eq!(receipt.source_revision, capture.source);
                let mut trace = NativeTraceReader::open(case.root.path(), &receipt)
                    .unwrap()
                    .unwrap();
                let mut events = 0;
                while let Some(page) = trace.next_page().unwrap() {
                    events += page.records.len();
                    assert!(page
                        .records
                        .iter()
                        .all(|record| record.attempt.native_reads.is_some()));
                }
                assert!(events >= 2);
                receipts += 1;
            }
        }
        pages.finish().unwrap();
    }
    assert_eq!(receipts, 1);
}
