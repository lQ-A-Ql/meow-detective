use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use crate::tests::sql_support::SqlTestAccess;
use crate::{
    analysis_results::{
        read_analysis_result, write_analysis_result, AnalysisResultError, AnalysisResultRef,
        AnalysisResultScope, RecordedResultReader,
    },
    control::{source_db_path, source_storage},
    repositories::datasource_repo::DataSourceRepo as SourceDataSourceRepo,
    store::{
        read_source_generation_manifest, seal_source_generation_with_control,
        source_generation_manifest_digest, PersistMode, SourceStore,
    },
    test_fixtures::{
        clone_verified_generation_with_control, encode_key, DatabaseConfig, KeyPart, KeyspaceName,
        VersionedEnvelope, SOURCE_GENERATION_MANIFEST_FILE, SOURCE_GENERATION_SEAL_FILE,
    },
    SourceWriteSession,
};
use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, SnapshotAnalysisReceipt, SourceRevisionContent, SourceRevisionRef,
        StructureAttemptRef,
    },
    CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseWriteSession;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

struct Fixture {
    connection: CaseWriteSession,
    case: CaseId,
    // SQLite must close before the temporary directory is removed on Windows.
    root: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("meow-snapshot-results-")
            .tempdir()
            .unwrap();
        let connection = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
        connection.run_migrations().unwrap();
        let case = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&connection)
            .create(&CaseMeta {
                id: case.clone(),
                name: "Snapshot analysis result storage".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .unwrap();
        Self {
            connection,
            case,
            root,
        }
    }

    fn source(&self, id: &str) -> SourceRevisionRef {
        let bytes = format!("native source bytes for {id}");
        let path = self.root.path().join(format!("{id}.raw"));
        std::fs::write(&path, bytes.as_bytes()).unwrap();
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind: DataSourceKind::Raw,
            source_path: path,
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = source_storage(id, None, None);
        storage.import_state = "ready_metadata".into();
        DataSourceRepo::new(&self.connection)
            .insert_with_storage(&self.case, &source, &storage)
            .unwrap();
        let control = SourceWriteSession::open_or_create(self.root.path(), &source.id).unwrap();
        SourceDataSourceRepo::new(&control)
            .upsert_source_local_metadata(&self.case, &source)
            .unwrap();
        let reference = SourceRevisionRepo::new(&self.connection)
            .bind(
                &self.case.0,
                id,
                &SourceRevisionContent::captured(
                    AcquisitionId(format!("acquisition:{id}")),
                    bytes.len() as u64,
                    None,
                    sha256(bytes.as_bytes()),
                ),
                true,
            )
            .unwrap();
        let store = crate::runtime::open_store_for_write(&control)
            .unwrap()
            .unwrap();
        store
            .write_envelope(
                KeyspaceName::Meta,
                b"snapshot-analysis-input".to_vec(),
                &VersionedEnvelope::new(
                    "snapshot_analysis_input",
                    1,
                    id,
                    id,
                    reference.revision,
                    bytes.into_bytes(),
                ),
                PersistMode::SyncAll,
            )
            .unwrap();
        seal_source_generation_with_control(
            &store,
            id,
            "input-attempt",
            &sha256(id.as_bytes()),
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        reference
    }

    fn receipt(
        &self,
        source: &SourceRevisionRef,
        output: &Value,
        attempt: &str,
    ) -> SnapshotAnalysisReceipt {
        let control = SourceWriteSession::open_or_create(
            self.root.path(),
            &DataSourceId(source.source_id.clone()),
        )
        .unwrap();
        let store = crate::runtime::require_source_store_for_write(&control).unwrap();
        let manifest = read_source_generation_manifest(&store, &source.source_id).unwrap();
        SnapshotAnalysisReceipt::new(
            source.clone(),
            SourceRevisionRepo::new(&self.connection)
                .dependency_revisions(source)
                .unwrap(),
            "target-native-metadata".into(),
            BTreeSet::from(["metadata-capability@1".into()]),
            json!({
                "immutable": manifest.immutable_data_digest,
            })
            .to_string(),
            sha256(source.source_id.as_bytes()),
            sha256(&serde_json::to_vec(output).unwrap()),
            StructureAttemptRef {
                attempt_id: attempt.into(),
                owner: "analysis-owner".into(),
            },
            "native-metadata-analysis".into(),
            "snapshot-analysis-v1".into(),
        )
        .unwrap()
    }

    fn directory(&self, receipt: &SnapshotAnalysisReceipt) -> PathBuf {
        source_db_path(
            self.root.path(),
            &DataSourceId(receipt.source_revision.source_id.clone()),
        )
        .parent()
        .unwrap()
        .join("analysis-results")
        .join(receipt.attempt.publication_store_id().unwrap())
    }
}

#[test]
fn result_round_trip_uses_source_owned_immutable_records() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"objects": 7, "sequence": u64::MAX, "namespaces": ["metadata"]});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let source_path = source_db_path(fixture.root.path(), &DataSourceId(source.source_id.clone()));
    let input_directory = source_path.parent().unwrap().join("source.fjall");
    let input_manifest = source_generation_manifest_digest(&input_directory).unwrap();
    let reference = write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    assert_eq!(reference.source_id, source.source_id);
    assert_eq!(reference.receipt_id, receipt.id);
    assert_eq!(reference.output_sha256, receipt.output_sha256);
    assert_eq!(
        reference.generation_name,
        format!("analysis-results/{}", receipt.id)
    );
    assert_eq!(
        reference.manifest_blake3,
        blake3::hash(
            &stored_manifest(
                &writable_result_store(&fixture.directory(&receipt)),
                &receipt
            )
            .payload
        )
        .to_hex()
        .as_str()
    );
    let saved = read_analysis_result(fixture.root.path(), &source, &receipt.id).unwrap();
    assert_eq!(saved.reference, reference);
    assert_eq!(saved.receipt, receipt);
    assert_eq!(saved.output, output);
    assert_eq!(saved.output["sequence"].as_u64(), Some(u64::MAX));
    assert_eq!(
        source_generation_manifest_digest(input_directory).unwrap(),
        input_manifest
    );
}

#[test]
fn manifest_digest_binds_actual_envelope_payload_bytes() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let store = writable_result_store(&fixture.directory(&receipt));
    let envelope = stored_envelope(&store, &receipt);
    let manifest: Value =
        serde_json::from_slice(&stored_manifest(&store, &receipt).payload).unwrap();
    assert_eq!(envelope.record_kind, "snapshot_analysis_result");
    assert_eq!(envelope.record_id, receipt.id);
    assert_eq!(envelope.source_id, source.source_id);
    assert_eq!(envelope.revision, source.revision);
    assert_eq!(
        manifest["sourceRevision"],
        serde_json::to_value(&source).unwrap()
    );
    assert_eq!(manifest["receiptId"], receipt.id);
    assert_eq!(
        manifest["payloadBlake3"],
        blake3::hash(&envelope.payload).to_string()
    );
    let payload: Value = serde_json::from_slice(&envelope.payload).unwrap();
    assert_eq!(payload["receipt"], serde_json::to_value(&receipt).unwrap());
    assert_eq!(payload["output"], output);
    assert_eq!(receipt.output_sha256, sha256(br#"{"count":2}"#));
}

#[test]
fn repeated_write_reuses_identical_immutable_records() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let first = write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let directory = fixture.directory(&receipt);
    let store = writable_result_store(&directory);
    let manifest_before = stored_manifest(&store, &receipt);
    let result_before = stored_envelope(&store, &receipt);
    let second = write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    assert_eq!(first, second);
    assert_eq!(stored_manifest(&store, &receipt), manifest_before);
    assert_eq!(stored_envelope(&store, &receipt), result_before);
    assert!(read_analysis_result(fixture.root.path(), &source, &receipt.id).is_ok());
}

#[test]
fn changed_output_is_rejected_before_creating_or_overwriting_a_directory() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let wrong = json!({"count": 3});
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &receipt, &wrong),
        Err(AnalysisResultError::OutputDigestMismatch)
    ));
    assert!(!fixture.directory(&receipt).exists());
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    assert!(write_analysis_result(fixture.root.path(), &receipt, &wrong).is_err());
    assert_eq!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id)
            .unwrap()
            .output,
        output
    );
}

#[test]
fn separate_attempts_produce_independent_stores_for_one_source() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let first = fixture.receipt(&source, &output, "analysis-a");
    let second = fixture.receipt(&source, &output, "analysis-b");
    assert_ne!(first.id, second.id);
    let first_reference = write_analysis_result(fixture.root.path(), &first, &output).unwrap();
    let second_reference = write_analysis_result(fixture.root.path(), &second, &output).unwrap();
    assert_ne!(
        first_reference.generation_name,
        second_reference.generation_name
    );
    assert_eq!(
        read_analysis_result(fixture.root.path(), &source, &first.id)
            .unwrap()
            .reference,
        first_reference
    );
    assert_eq!(
        read_analysis_result(fixture.root.path(), &source, &second.id)
            .unwrap()
            .reference,
        second_reference
    );
    let first_store = fixture.directory(&first);
    assert_ne!(first_store, fixture.directory(&second));
    let reader = RecordedResultReader::open(
        fixture.root.path(),
        &source,
        &first.id,
        AnalysisResultScope::PublishedGeneration,
    )
    .unwrap();
    assert!(matches!(
        reader.read(&second.id),
        Err(AnalysisResultError::AttemptMismatch)
    ));
    assert_eq!(reader.read(&first.id).unwrap().reference, first_reference);
    drop(reader);
    let closed = crate::runtime::close_source_store_at_path(&first_store)
        .unwrap()
        .unwrap();
    drop(closed);
    let version = first_store.join("version");
    std::fs::write(&version, b"damaged previous attempt").unwrap();
    assert!(read_analysis_result(fixture.root.path(), &source, &first.id).is_err());
    assert_eq!(
        read_analysis_result(fixture.root.path(), &source, &second.id)
            .unwrap()
            .reference,
        second_reference
    );
    assert_eq!(std::fs::read(version).unwrap(), b"damaged previous attempt");
}

#[test]
fn source_and_case_boundaries_are_checked_before_any_result_write() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let mut foreign_source = source.clone();
    foreign_source.case_id = "another-case".into();
    let foreign = rebuild_receipt(&receipt, foreign_source.clone(), vec![foreign_source]);
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &foreign, &output),
        Err(AnalysisResultError::SourceOwnerMismatch)
    ));
    assert!(!fixture.directory(&foreign).exists());
    let another = Fixture::new();
    another.source("source-a");
    assert!(write_analysis_result(another.root.path(), &receipt, &output).is_err());
}

#[test]
fn source_local_control_owner_must_match_the_registered_source() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let control = SourceWriteSession::open_or_create(
        fixture.root.path(),
        &DataSourceId(source.source_id.clone()),
    )
    .unwrap();
    control
        .execute(
            "UPDATE source_meta SET value='different-source' WHERE key='data_source_id'",
            [],
        )
        .unwrap();
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &receipt, &output),
        Err(AnalysisResultError::SourceOwnerMismatch)
    ));
    assert!(!fixture.directory(&receipt).exists());
}

#[test]
fn existing_receipt_cannot_be_read_under_another_source() {
    let fixture = Fixture::new();
    let first = fixture.source("source-a");
    let second = fixture.source("source-b");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&first, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    assert!(read_analysis_result(fixture.root.path(), &second, &receipt.id).is_err());
    let wrong_directory =
        source_db_path(fixture.root.path(), &DataSourceId(second.source_id.clone()))
            .parent()
            .unwrap()
            .join("analysis-results");
    assert!(!wrong_directory.exists());
}

#[test]
fn stale_source_revisions_reject_writes_and_preserve_published_reads() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let reader = RecordedResultReader::open(
        fixture.root.path(),
        &source,
        &receipt.id,
        AnalysisResultScope::PublishedGeneration,
    )
    .unwrap();
    assert_eq!(reader.read(&receipt.id).unwrap().output, output);
    let next = SourceRevisionRepo::new(&fixture.connection)
        .bind(
            &fixture.case.0,
            &source.source_id,
            &SourceRevisionContent::captured(
                AcquisitionId("replacement-acquisition".into()),
                20,
                None,
                sha256(b"replacement content"),
            ),
            true,
        )
        .unwrap();
    assert_ne!(source.revision, next.revision);
    assert_eq!(reader.read(&receipt.id).unwrap().output, output);
    assert!(write_analysis_result(fixture.root.path(), &receipt, &output).is_err());
    assert_eq!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id)
            .unwrap()
            .output,
        output
    );
    assert!(fixture.directory(&receipt).is_dir());
}

#[test]
fn result_requires_the_complete_current_dependency_set() {
    let fixture = Fixture::new();
    let parent = fixture.source("parent-a");
    let source = fixture.source("source-a");
    SourceRevisionRepo::new(&fixture.connection)
        .bind_inputs(
            &fixture.case.0,
            &source.source_id,
            std::slice::from_ref(&parent),
        )
        .unwrap();
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    assert_eq!(receipt.dependency_revisions.len(), 2);
    let incomplete = rebuild_receipt(&receipt, source.clone(), vec![source.clone()]);
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &incomplete, &output),
        Err(AnalysisResultError::DependencyMismatch)
    ));
    assert!(!fixture.directory(&incomplete).exists());
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let loaded = read_analysis_result(fixture.root.path(), &source, &receipt.id).unwrap();
    assert_eq!(
        loaded.receipt.dependency_revisions,
        receipt.dependency_revisions
    );
}

#[test]
fn receipt_path_validation_rejects_traversal_alternate_prefixes_and_nonhex_names() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let digest = "a".repeat(64);
    for id in [
        "../outside".to_string(),
        format!("snapshot-analysis-receipt-v1-{digest}"),
        format!("snapshot-analysis-receipt-v2-../../outside-{digest}"),
        format!("snapshot-analysis-receipt-v2-{}-{digest}", "A".repeat(64)),
        format!("snapshot-analysis-receipt-v2-{digest}-{}", "g".repeat(64)),
        format!("snapshot-analysis-receipt-v2-{digest}"),
        format!("snapshot-analysis-receipt-v2-{digest}-{digest}:stream"),
        format!("snapshot-analysis-receipt-v2-{digest}-{}", "a".repeat(63)),
    ] {
        assert!(matches!(
            read_analysis_result(fixture.root.path(), &source, &id),
            Err(AnalysisResultError::InvalidReceiptId)
        ));
    }
}

#[test]
fn unrelated_page_records_are_preserved_when_writing_a_result() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let directory = fixture.directory(&receipt);
    std::fs::create_dir_all(&directory).unwrap();
    {
        let store = writable_result_store(&directory);
        store
            .write_raw(
                KeyspaceName::Meta,
                b"incomplete".to_vec(),
                b"present".to_vec(),
                PersistMode::SyncAll,
            )
            .unwrap();
    }
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    assert!(!directory.join(SOURCE_GENERATION_MANIFEST_FILE).exists());
    assert!(!directory.join(SOURCE_GENERATION_SEAL_FILE).exists());
    let store = writable_result_store(&directory);
    assert_eq!(
        store
            .read_raw(
                &store.database().read_snapshot(),
                KeyspaceName::Meta,
                b"incomplete"
            )
            .unwrap(),
        Some(b"present".to_vec())
    );
}

#[test]
fn sealed_page_reader_retains_the_prepared_store_and_source_lease() {
    use crate::analysis_results::{AnalysisResultScope, SourcePageStorage};

    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let receipt = fixture.receipt(&source, &json!({}), "page-attempt");
    let pages = SourcePageStorage::open(
        fixture.root.path(),
        &source,
        AnalysisResultScope::PublishedGeneration,
        &receipt.attempt,
    )
    .unwrap();
    let record = VersionedEnvelope::new(
        "prepared-page",
        1,
        "page-a",
        &source.source_id,
        source.revision,
        b"actual sealed page".to_vec(),
    );
    pages
        .store()
        .unwrap()
        .write_envelope(
            KeyspaceName::Meta,
            b"page-a".to_vec(),
            &record,
            PersistMode::SyncAll,
        )
        .unwrap();
    let snapshot = pages.store().unwrap().snapshot();
    let directory = pages.store().unwrap().source_root().to_owned();
    let reader = pages.into_read_only().unwrap();
    assert_eq!(
        reader
            .store()
            .unwrap()
            .read_envelope(&snapshot, KeyspaceName::Meta, b"page-a")
            .unwrap(),
        Some(record)
    );
    assert!(crate::runtime::close_source_store_at_path(&directory)
        .unwrap()
        .is_none());
    drop(snapshot);
    drop(reader);
    assert!(crate::runtime::close_source_store_at_path(&directory)
        .unwrap()
        .is_some());
}

#[test]
fn owned_result_pages_reuse_the_database_and_reject_revoked_source_access() {
    use crate::analysis_results::{AnalysisResultScope, SourcePageStorage};

    let fixture = Fixture::new();
    let source = fixture.source("owned-pages");
    let output = json!({"count": 2, "names": ["first", "second"]});
    let receipt = fixture.receipt(&source, &output, "owned-page-attempt");
    let pages = SourcePageStorage::open(
        fixture.root.path(),
        &source,
        AnalysisResultScope::PublishedGeneration,
        &receipt.attempt,
    )
    .unwrap();
    let path = pages.store().unwrap().source_root().to_owned();
    crate::instrumentation::enable();
    crate::instrumentation::reset();
    let reference = pages.write_result(&receipt, &output).unwrap();
    let saved = pages.read_result(&receipt.id).unwrap();
    let reader = pages.into_read_only().unwrap();
    let reopened = reader.read_result(&receipt.id).unwrap();
    let counters = crate::instrumentation::snapshot();
    crate::instrumentation::disable();
    assert_eq!(counters.database_opens, 0);
    assert_eq!(saved, reopened);
    assert_eq!(saved.reference, reference);
    assert_eq!(saved.output, output);
    assert!(crate::runtime::close_source_store_at_path(&path)
        .unwrap()
        .is_none());
    domain::structure::revoke_source_generation(&source.case_id, &source.source_id);
    assert!(matches!(
        reader.read_result(&receipt.id),
        Err(AnalysisResultError::SourceChanged)
    ));
    drop(reader);
    assert!(crate::runtime::close_source_store_at_path(&path)
        .unwrap()
        .is_some());
}

#[test]
fn concurrent_identical_results_reuse_one_immutable_record() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let expected = write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let root = fixture.root.path();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| write_analysis_result(root, &receipt, &output));
        let second = scope.spawn(|| write_analysis_result(root, &receipt, &output));
        assert_eq!(first.join().unwrap().unwrap(), expected);
        assert_eq!(second.join().unwrap().unwrap(), expected);
    });
}

#[test]
fn result_and_manifest_are_written_in_one_transaction() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let directory = fixture.directory(&receipt);
    let store = writable_result_store(&directory);
    store
        .write_envelope(
            KeyspaceName::Meta,
            result_key(&receipt),
            &VersionedEnvelope::new(
                "snapshot_analysis_result",
                1,
                &receipt.id,
                &source.source_id,
                source.revision,
                b"incomplete result".to_vec(),
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &receipt, &output),
        Err(AnalysisResultError::ContentConflict)
    ));
    assert!(store
        .read_envelope(
            &store.database().read_snapshot(),
            KeyspaceName::Meta,
            &manifest_key(&receipt),
        )
        .unwrap()
        .is_none());
}

#[test]
fn conflicting_manifest_preserves_the_existing_result_pair() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let store = writable_result_store(&fixture.directory(&receipt));
    let result = stored_envelope(&store, &receipt);
    let manifest = with_payload(stored_manifest(&store, &receipt), b"{}".to_vec());
    store
        .write_envelope(
            KeyspaceName::Meta,
            manifest_key(&receipt),
            &manifest,
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &receipt, &output),
        Err(AnalysisResultError::ContentConflict)
    ));
    assert_eq!(stored_envelope(&store, &receipt), result);
    assert_eq!(stored_manifest(&store, &receipt), manifest);
}

#[test]
fn missing_result_manifest_is_rejected_and_reads_preserve_the_store() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    assert!(read_analysis_result(fixture.root.path(), &source, &receipt.id).is_err());
    assert!(!fixture.directory(&receipt).exists());
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let store = writable_result_store(&fixture.directory(&receipt));
    store
        .database()
        .write_batch(
            &[crate::test_fixtures::WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: manifest_key(&receipt),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(matches!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id),
        Err(AnalysisResultError::ManifestMismatch)
    ));
    assert!(write_analysis_result(fixture.root.path(), &receipt, &output).is_err());
    assert!(store
        .read_envelope(
            &store.database().read_snapshot(),
            KeyspaceName::Meta,
            &manifest_key(&receipt),
        )
        .unwrap()
        .is_none());
}

#[test]
fn valid_envelope_with_changed_output_is_rejected_by_its_receipt_digest() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    {
        let store = writable_result_store(&fixture.directory(&receipt));
        let mut envelope = stored_envelope(&store, &receipt);
        let mut payload: Value = serde_json::from_slice(&envelope.payload).unwrap();
        payload["output"]["count"] = json!(3);
        envelope = with_payload(envelope, serde_json::to_vec(&payload).unwrap());
        store
            .write_envelope(
                KeyspaceName::Meta,
                result_key(&receipt),
                &envelope,
                PersistMode::SyncAll,
            )
            .unwrap();
    }
    assert!(matches!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id),
        Err(AnalysisResultError::OutputDigestMismatch)
    ));
    assert!(write_analysis_result(fixture.root.path(), &receipt, &output).is_err());
}

#[test]
fn manifest_payload_digest_detects_semantically_equal_json_with_different_bytes() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    {
        let store = writable_result_store(&fixture.directory(&receipt));
        let envelope = stored_envelope(&store, &receipt);
        let mut payload = envelope.payload.clone();
        payload.push(b'\n');
        let changed = with_payload(envelope, payload);
        store
            .write_envelope(
                KeyspaceName::Meta,
                result_key(&receipt),
                &changed,
                PersistMode::SyncAll,
            )
            .unwrap();
    }
    assert!(matches!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id),
        Err(AnalysisResultError::ManifestMismatch)
    ));
}

#[test]
fn envelope_owner_and_identity_are_verified_separately_from_payload() {
    for field in ["source", "record", "schema", "revision", "kind"] {
        let fixture = Fixture::new();
        let source = fixture.source("source-a");
        let output = json!({"count": 2});
        let receipt = fixture.receipt(&source, &output, "analysis-a");
        write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
        {
            let store = writable_result_store(&fixture.directory(&receipt));
            let mut envelope = stored_envelope(&store, &receipt);
            match field {
                "source" => envelope.source_id = "different-source".into(),
                "record" => envelope.record_id = "different-record".into(),
                "schema" => envelope.schema_version = 1,
                "revision" => envelope.revision += 1,
                "kind" => envelope.record_kind = "different-kind".into(),
                _ => unreachable!(),
            }
            store
                .write_envelope(
                    KeyspaceName::Meta,
                    result_key(&receipt),
                    &envelope,
                    PersistMode::SyncAll,
                )
                .unwrap();
        }
        assert!(matches!(
            read_analysis_result(fixture.root.path(), &source, &receipt.id),
            Err(AnalysisResultError::EnvelopeMismatch)
        ));
    }
}

#[test]
fn malformed_manifest_and_receipt_identity_are_rejected() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let store = writable_result_store(&fixture.directory(&receipt));
    let manifest = with_payload(stored_manifest(&store, &receipt), b"{}".to_vec());
    store
        .write_envelope(
            KeyspaceName::Meta,
            manifest_key(&receipt),
            &manifest,
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(read_analysis_result(fixture.root.path(), &source, &receipt.id).is_err());
    let mut invalid = receipt;
    invalid.id = format!(
        "snapshot-analysis-receipt-v2-{}-{}",
        "a".repeat(64),
        "b".repeat(64)
    );
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &invalid, &output),
        Err(AnalysisResultError::Receipt(_))
    ));
}

#[test]
fn pure_result_references_round_trip_without_handles_or_extra_fields() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let reference = write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let encoded = serde_json::to_string(&reference).unwrap();
    assert_eq!(
        serde_json::from_str::<AnalysisResultRef>(&encoded).unwrap(),
        reference
    );
    let mut value = serde_json::to_value(reference).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 5);
    value["unknownField"] = json!(true);
    assert!(serde_json::from_value::<AnalysisResultRef>(value).is_err());
}

#[test]
fn returned_results_release_the_real_source_connection_pin() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let reference = write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let result = read_analysis_result(fixture.root.path(), &source, &receipt.id).unwrap();
    let source_directory =
        source_db_path(fixture.root.path(), &DataSourceId(source.source_id.clone()))
            .parent()
            .unwrap()
            .to_path_buf();
    let guard = crate::control::connections::try_begin_generation_gc(&source_directory).unwrap();
    assert!(guard.is_some());
    assert_eq!(reference, result.reference);
}

#[test]
fn receipt_generation_identity_must_match_the_current_real_input_manifest() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let control = SourceWriteSession::open_or_create(
        fixture.root.path(),
        &DataSourceId(source.source_id.clone()),
    )
    .unwrap();
    let next_name = "source.fjall.build.analysis-next";
    let next = source_db_path(fixture.root.path(), &DataSourceId(source.source_id.clone()))
        .parent()
        .unwrap()
        .join(next_name);
    let store = writable_result_store(&next);
    store
        .write_envelope(
            KeyspaceName::CatalogRecords,
            b"updated-input".to_vec(),
            &VersionedEnvelope::new(
                "snapshot_analysis_input",
                1,
                "updated-input",
                &source.source_id,
                source.revision,
                b"updated immutable metadata generation".to_vec(),
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    seal_source_generation_with_control(
        &store,
        &source.source_id,
        "input-generation-next",
        &sha256(b"updated immutable metadata generation"),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    crate::control::generation::bind_generation(&control, next_name).unwrap();
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &receipt, &output),
        Err(AnalysisResultError::GenerationMismatch)
    ));
    assert_eq!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id)
            .unwrap()
            .output,
        output
    );
    let original = source_db_path(fixture.root.path(), &DataSourceId(source.source_id.clone()))
        .with_file_name("source.fjall");
    let guard = crate::runtime::close_source_store_at_path(&original)
        .unwrap()
        .unwrap();
    std::fs::remove_dir_all(original).unwrap();
    drop(guard);
    assert!(matches!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id),
        Err(AnalysisResultError::GenerationRetired),
    ));
}

#[test]
fn retained_analysis_report_keeps_plain_values_after_source_deletion() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"objects": 7, "sequence": u64::MAX});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let retained = read_analysis_result(fixture.root.path(), &source, &receipt.id).unwrap();
    let report = serde_json::to_vec(&retained).unwrap();
    let source_directory =
        source_db_path(fixture.root.path(), &DataSourceId(source.source_id.clone()))
            .parent()
            .unwrap()
            .to_path_buf();
    std::fs::remove_dir_all(source_directory).unwrap();
    let retained: Value = serde_json::from_slice(&report).unwrap();
    assert_eq!(retained["output"], output);
    assert_eq!(retained["receipt"]["id"], json!(&receipt.id));
}

#[test]
fn same_content_result_generation_update_keeps_the_analysis_generation_identity_valid() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let control = SourceWriteSession::open_or_create(
        fixture.root.path(),
        &DataSourceId(source.source_id.clone()),
    )
    .unwrap();
    let current = crate::runtime::require_source_store_for_write(&control).unwrap();
    let next_name = "source.fjall.build.analysis-same-content";
    let next = source_db_path(fixture.root.path(), &DataSourceId(source.source_id.clone()))
        .parent()
        .unwrap()
        .join(next_name);
    let (next_store, verified) = clone_verified_generation_with_control(
        &current,
        &current.database().read_snapshot(),
        &source.source_id,
        &next,
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    verified
        .seal(
            &next_store,
            "analysis-same-content",
            &AtomicBool::new(false),
        )
        .unwrap();
    drop(next_store);
    crate::control::generation::bind_generation(&control, next_name).unwrap();
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    assert_eq!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id)
            .unwrap()
            .receipt,
        receipt
    );
}

#[test]
fn mathematically_valid_receipt_with_an_unbound_generation_cannot_create_a_result() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let mut changed = receipt.clone();
    changed.generation_identity = "unbound-generation".into();
    let changed = rebuild_receipt(
        &changed,
        changed.source_revision.clone(),
        changed.dependency_revisions.clone(),
    );
    changed.validate().unwrap();
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &changed, &output),
        Err(AnalysisResultError::GenerationMismatch)
    ));
    assert!(!fixture.directory(&changed).exists());
}

#[test]
fn readonly_result_open_does_not_create_missing_runtime_artifact_directories() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    write_analysis_result(fixture.root.path(), &receipt, &output).unwrap();
    let objects = fixture.directory(&receipt).join("artifacts/objects");
    assert!(objects.is_dir());
    std::fs::remove_dir(&objects).unwrap();
    assert!(matches!(
        read_analysis_result(fixture.root.path(), &source, &receipt.id),
        Err(AnalysisResultError::Runtime(
            crate::runtime::StorageRuntimeError::Artifacts(_)
        ))
    ));
    assert!(!objects.exists());
}

#[test]
fn missing_source_manifest_refuses_results_before_creating_result_directories() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let input = source_db_path(fixture.root.path(), &DataSourceId(source.source_id.clone()))
        .parent()
        .unwrap()
        .join("source.fjall");
    std::fs::remove_file(input.join(SOURCE_GENERATION_SEAL_FILE)).unwrap();
    assert!(write_analysis_result(fixture.root.path(), &receipt, &output).is_err());
    assert!(!fixture.directory(&receipt).exists());
}

#[test]
fn a_file_cannot_be_used_as_the_analysis_result_parent_directory() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let directory = fixture.directory(&receipt);
    let parent = directory.parent().unwrap();
    std::fs::write(parent, b"existing file must be preserved").unwrap();
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &receipt, &output),
        Err(AnalysisResultError::UnsafePath)
    ));
    assert_eq!(
        std::fs::read(parent).unwrap(),
        b"existing file must be preserved"
    );
}

#[cfg(unix)]
#[test]
fn analysis_result_parent_links_cannot_redirect_writes_to_another_source() {
    let fixture = Fixture::new();
    let source = fixture.source("source-a");
    let other = fixture.source("source-b");
    let output = json!({"count": 2});
    let receipt = fixture.receipt(&source, &output, "analysis-a");
    let directory = fixture.directory(&receipt);
    let other_directory =
        source_db_path(fixture.root.path(), &DataSourceId(other.source_id.clone()))
            .parent()
            .unwrap()
            .to_path_buf();
    std::os::unix::fs::symlink(&other_directory, directory.parent().unwrap()).unwrap();
    assert!(matches!(
        write_analysis_result(fixture.root.path(), &receipt, &output),
        Err(AnalysisResultError::UnsafePath)
    ));
    assert!(!other_directory.join(&receipt.id).exists());
}

fn result_key(receipt: &SnapshotAnalysisReceipt) -> Vec<u8> {
    encode_key(
        "snapshot_analysis_result",
        &[KeyPart::Text(receipt.id.clone())],
    )
    .unwrap()
}

fn writable_result_store(path: &Path) -> SourceStore {
    crate::runtime::ReadWriteStorageRuntime::open(path)
        .unwrap()
        .source()
        .source_store()
        .clone()
}

fn manifest_key(receipt: &SnapshotAnalysisReceipt) -> Vec<u8> {
    encode_key(
        "snapshot_analysis_result_manifest",
        &[KeyPart::Text(receipt.id.clone())],
    )
    .unwrap()
}

fn stored_manifest(store: &SourceStore, receipt: &SnapshotAnalysisReceipt) -> VersionedEnvelope {
    store
        .read_envelope(
            &store.database().read_snapshot(),
            KeyspaceName::Meta,
            &manifest_key(receipt),
        )
        .unwrap()
        .unwrap()
}

fn stored_envelope(store: &SourceStore, receipt: &SnapshotAnalysisReceipt) -> VersionedEnvelope {
    store
        .read_envelope(
            &store.database().read_snapshot(),
            KeyspaceName::Meta,
            &result_key(receipt),
        )
        .unwrap()
        .unwrap()
}

fn with_payload(envelope: VersionedEnvelope, payload: Vec<u8>) -> VersionedEnvelope {
    VersionedEnvelope::new(
        envelope.record_kind,
        envelope.schema_version,
        envelope.record_id,
        envelope.source_id,
        envelope.revision,
        payload,
    )
}

fn rebuild_receipt(
    receipt: &SnapshotAnalysisReceipt,
    source: SourceRevisionRef,
    dependencies: Vec<SourceRevisionRef>,
) -> SnapshotAnalysisReceipt {
    SnapshotAnalysisReceipt::new(
        source,
        dependencies,
        receipt.target_id.clone(),
        receipt.input_capability_ids.clone(),
        receipt.generation_identity.clone(),
        receipt.scope_fingerprint.clone(),
        receipt.output_sha256.clone(),
        receipt.attempt.clone(),
        receipt.verifier_id.clone(),
        receipt.policy_version.clone(),
    )
    .unwrap()
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
