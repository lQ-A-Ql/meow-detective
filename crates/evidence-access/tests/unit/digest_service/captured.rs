use std::{
    fs::{FileTimes, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::digest::DigestResultsRequest;
use domain::structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent};
use persistence_sqlite::repositories::{
    evidence_digest_repo::{CapturedEvidenceDigest, EvidenceDigestRepo},
    evidence_lineage_repo::EvidenceLineageRepo,
    source_revision_repo::SourceRevisionRepo,
};

use super::*;

struct Fixture {
    connection: Connection,
    root: tempfile::TempDir,
    path: PathBuf,
    case: CaseId,
    capture: SourceCaptureRef,
}

impl Fixture {
    fn new() -> Self {
        let scratch =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-captured-digests");
        std::fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let path = root.path().join("source.raw");
        std::fs::write(&path, b"original bytes!!").unwrap();
        let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
        let case = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&connection)
            .create(&CaseMeta {
                id: case.clone(),
                name: "Captured digest".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            })
            .unwrap();
        DataSourceRepo::new(&connection)
            .insert_with_storage(
                &case,
                &DataSource {
                    id: DataSourceId("source-1".into()),
                    name: "source".into(),
                    kind: DataSourceKind::Raw,
                    source_path: path.clone(),
                    imported_at: chrono::Utc::now(),
                    provenance: DataSourceProvenance::unknown(),
                },
                &DataSourceStorage::source_db("source-1", Some("linux"), None),
            )
            .unwrap();
        let snapshot =
            crate::source_runtime::snapshot::SourceSnapshot::capture(std::slice::from_ref(&path))
                .unwrap();
        let content = SourceRevisionContent::observed(
            AcquisitionId("original-acquisition".into()),
            16,
            Some(snapshot.metadata_identity()),
        );
        let source = SourceRevisionRepo::new(&connection)
            .bind(&case.0, "source-1", &content, false)
            .unwrap();
        let capture = SourceCaptureRef::new(source, content.acquisition_id).unwrap();
        Self {
            connection,
            root,
            path,
            case,
            capture,
        }
    }

    fn calculate(&self, scope: DigestScope) -> Result<EvidenceDigest, DigestServiceError> {
        calculate_evidence_digest(
            &self.connection,
            self.root.path(),
            &self.case,
            scope,
            DigestAlgorithm::Sha256,
            DigestTarget {
                data_source_id: Some("source-1"),
                file_id: None,
                partition_index: None,
            },
        )
    }

    fn records(&self) -> Vec<CapturedEvidenceDigest> {
        EvidenceDigestRepo::new(&self.connection)
            .list(&self.case.0, "source-1", None, None)
            .unwrap()
            .into_iter()
            .map(|digest| CapturedEvidenceDigest {
                capture: self.capture.clone(),
                digest,
            })
            .collect()
    }

    fn assert_no_results(&self) {
        assert!(self.records().is_empty());
        let assertions: u64 = self
            .connection
            .query_row(
                "SELECT COUNT(*) FROM provenance_assertion_versions",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(assertions, 0);
    }
}

#[test]
fn replay_reuses_the_immutable_capture_assertion_and_preserves_observed_revision_content() {
    let fixture = Fixture::new();
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let original = revisions.current(&fixture.case.0, "source-1").unwrap();
    fixture.calculate(DigestScope::LogicalDisk).unwrap();
    let first = fixture.records().remove(0);
    let assertion = first.assertion().unwrap();
    let lineage = EvidenceLineageRepo::new(&fixture.connection);
    let stored = lineage
        .version(&fixture.case.0, assertion.identity().version_id())
        .unwrap()
        .unwrap();
    fixture.calculate(DigestScope::LogicalDisk).unwrap();
    assert_eq!(fixture.records(), vec![first]);
    assert_eq!(
        lineage
            .version(&fixture.case.0, assertion.identity().version_id())
            .unwrap(),
        Some(stored),
    );
    assert_eq!(
        revisions.current(&fixture.case.0, "source-1").unwrap(),
        original
    );
    assert!(original.1.logical_sha256.is_none());
    assert!(original.1.container_sha256.is_none());
}

#[test]
fn digest_history_keeps_the_exact_input_fingerprint_for_each_algorithm() {
    let fixture = Fixture::new();
    for algorithm in [DigestAlgorithm::Md5, DigestAlgorithm::Sha256] {
        calculate_evidence_digest(
            &fixture.connection,
            fixture.root.path(),
            &fixture.case,
            DigestScope::LogicalDisk,
            algorithm,
            DigestTarget {
                data_source_id: Some("source-1"),
                file_id: None,
                partition_index: None,
            },
        )
        .unwrap();
    }
    let records = fixture.records();
    assert_eq!(records.len(), 2);
    let listed = crate::digest_service::results::list(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case,
        DigestResultsRequest {
            data_source_id: "source-1".into(),
            file_ref: None,
            partition_index: None,
        },
    )
    .unwrap();
    assert_eq!(listed.len(), 2);
    for result in listed {
        let record = records
            .iter()
            .find(|record| record.digest.algorithm == result.digest.algorithm.label())
            .unwrap();
        assert_eq!(result.input_fingerprint, record.digest.source_revision);
        assert_eq!(result.input_fingerprint.len(), 64);
        assert_eq!(result.digest.byte_length, 16);
        assert!(!result.stale);
    }
}

#[test]
fn a_new_capture_makes_current_results_stale_without_replacing_the_prior_assertion() {
    let fixture = Fixture::new();
    fixture.calculate(DigestScope::LogicalDisk).unwrap();
    let original = fixture.records().remove(0).assertion().unwrap();
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut content) = revisions.current(&fixture.case.0, "source-1").unwrap();
    content.acquisition_id = AcquisitionId("next-acquisition".into());
    revisions
        .bind(&fixture.case.0, "source-1", &content, true)
        .unwrap();
    assert_eq!(
        crate::digest_service::current_logical_disk_sha256(
            &fixture.connection,
            fixture.root.path(),
            &fixture.case,
            "source-1",
        )
        .unwrap(),
        None
    );
    let listed = crate::digest_service::results::list(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case,
        DigestResultsRequest {
            data_source_id: "source-1".into(),
            file_ref: None,
            partition_index: None,
        },
    )
    .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].stale);
    assert_eq!(
        EvidenceLineageRepo::new(&fixture.connection)
            .version(&fixture.case.0, original.identity().version_id())
            .unwrap()
            .unwrap()
            .version,
        original,
    );
}

#[test]
fn revision_changes_during_explicit_hashing_publish_neither_result_nor_assertion() {
    let fixture = Fixture::new();
    let database = fixture.root.path().join("app.db");
    let case = fixture.case.clone();
    let mut content = SourceRevisionRepo::new(&fixture.connection)
        .current(&case.0, "source-1")
        .unwrap()
        .1;
    content.acquisition_id = AcquisitionId("during-digest-acquisition".into());
    let changed = AtomicBool::new(false);
    let progress = |_: u64, _: u64| {
        if !changed.swap(true, Ordering::AcqRel) {
            let connection = persistence_sqlite::open_existing(&database).unwrap();
            SourceRevisionRepo::new(&connection)
                .bind(&case.0, "source-1", &content, true)
                .unwrap();
        }
    };
    let result = crate::digest_service::calculate_evidence_digest_with_cancel(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case,
        DigestScope::ContainerFile,
        DigestAlgorithm::Sha256,
        DigestTarget {
            data_source_id: Some("source-1"),
            file_id: None,
            partition_index: None,
        },
        crate::digest_service::DigestExecution {
            cancelled: &AtomicBool::new(false),
            progress: &progress,
        },
    );
    assert!(changed.load(Ordering::Acquire));
    assert!(matches!(result, Err(DigestServiceError::EvidenceChanged)));
    fixture.assert_no_results();
}

#[test]
fn changed_metadata_is_listed_as_stale_and_cannot_be_recomputed_against_the_old_capture() {
    let fixture = Fixture::new();
    fixture.calculate(DigestScope::LogicalDisk).unwrap();
    let original = fixture.records().remove(0).assertion().unwrap();
    std::fs::write(&fixture.path, b"changed evidence bytes and length").unwrap();
    let listed = crate::digest_service::results::list(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case,
        DigestResultsRequest {
            data_source_id: "source-1".into(),
            file_ref: None,
            partition_index: None,
        },
    )
    .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].stale);
    assert_eq!(
        crate::digest_service::current_logical_disk_sha256(
            &fixture.connection,
            fixture.root.path(),
            &fixture.case,
            "source-1",
        )
        .unwrap(),
        None
    );
    assert!(matches!(
        fixture.calculate(DigestScope::LogicalDisk),
        Err(DigestServiceError::EvidenceChanged)
    ));
    assert_eq!(fixture.records().remove(0).assertion().unwrap(), original);
}

#[test]
fn preserved_size_and_mtime_rewrites_during_hashing_cannot_publish_capture_provenance() {
    let fixture = Fixture::new();
    let modified = std::fs::metadata(&fixture.path)
        .unwrap()
        .modified()
        .unwrap();
    let changed = AtomicBool::new(false);
    let progress = |_: u64, _: u64| {
        if !changed.swap(true, Ordering::AcqRel) {
            let mut file = OpenOptions::new().write(true).open(&fixture.path).unwrap();
            file.write_all(b"changed bytes!!!").unwrap();
            file.sync_all().unwrap();
            file.set_times(FileTimes::new().set_modified(modified))
                .unwrap();
        }
    };
    let result = crate::digest_service::calculate_evidence_digest_with_cancel(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case,
        DigestScope::ContainerFile,
        DigestAlgorithm::Sha256,
        DigestTarget {
            data_source_id: Some("source-1"),
            file_id: None,
            partition_index: None,
        },
        crate::digest_service::DigestExecution {
            cancelled: &AtomicBool::new(false),
            progress: &progress,
        },
    );
    assert!(changed.load(Ordering::Acquire));
    assert_eq!(std::fs::metadata(&fixture.path).unwrap().len(), 16);
    assert_eq!(
        std::fs::metadata(&fixture.path)
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    assert!(matches!(result, Err(DigestServiceError::EvidenceChanged)));
    fixture.assert_no_results();
}

#[test]
fn failed_projection_write_does_not_leave_an_immutable_capture_assertion() {
    let fixture = Fixture::new();
    fixture
        .connection
        .execute_batch(
            "CREATE TRIGGER reject_digest_projection BEFORE INSERT ON evidence_digests
         BEGIN SELECT RAISE(ABORT, 'digest projection rejected'); END;",
        )
        .unwrap();
    assert!(matches!(
        fixture.calculate(DigestScope::LogicalDisk),
        Err(DigestServiceError::Database(_)),
    ));
    fixture.assert_no_results();
}
