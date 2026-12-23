use super::*;
use crate::cluster_service::kubernetes_analysis::node_from_analysis_output;
use domain::{
    structure::{
        AcquisitionId, SnapshotAnalysisReceipt, SourceRevisionContent, StructureAttemptRef,
    },
    CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_source::analysis_results::{write_analysis_result, AnalysisResultRef};
use persistence_sqlite::repositories::{CaseRepo, DataSourceRepo, SourceRevisionRepo};
use serde_json::json;

struct PageFixture {
    _root: tempfile::TempDir,
    case_root: std::path::PathBuf,
    revision: SourceRevisionRef,
}

impl PageFixture {
    fn new(id: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let case_root = root.path().to_path_buf();
        let case_conn =
            persistence_sqlite::CaseWriteSession::open_or_create(&case_root.join("app.db"))
                .unwrap();
        case_conn.run_migrations().unwrap();
        let case_id = CaseId("case-k8s-pages".into());
        CaseRepo::new(&case_conn)
            .create(&CaseMeta {
                id: case_id.clone(),
                name: "pages".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            })
            .unwrap();
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: case_root.join(id),
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = persistence_source::control::source_storage(id, Some("linux"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&case_conn)
            .insert_with_storage(&case_id, &source, &storage)
            .unwrap();
        let source_conn =
            persistence_source::control::open_source_db(&case_root, &source.id).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&source_conn)
            .upsert_source_local_metadata(&case_id, &source)
            .unwrap();
        let store = persistence_source::runtime::open_store_for_write(&source_conn)
            .unwrap()
            .unwrap();
        let digest = "a".repeat(64);
        let revision = SourceRevisionRepo::new(&case_conn)
            .bind(
                &case_id.0,
                id,
                &SourceRevisionContent::observed(
                    AcquisitionId::new(format!("acq-{id}")).unwrap(),
                    64,
                    Some(digest.clone()),
                ),
                true,
            )
            .unwrap();
        persistence_source::store::replace_source_generation(&store, id, "import", &digest)
            .unwrap();
        let key = persistence_source::test_fixtures::encode_key(
            "projection",
            &[persistence_source::test_fixtures::KeyPart::Text(id.into())],
        )
        .unwrap();
        store
            .write_envelope(
                persistence_source::test_fixtures::KeyspaceName::Meta,
                key,
                &persistence_source::test_fixtures::VersionedEnvelope::new(
                    "source_projection_complete",
                    1,
                    format!("projection:{id}"),
                    id,
                    1,
                    id.as_bytes().to_vec(),
                ),
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
        drop(store);
        drop(source_conn);
        Self {
            _root: root,
            case_root,
            revision,
        }
    }

    fn write_page(
        &self,
        attempt_id: &str,
        owner_id: &str,
        payload: &Value,
    ) -> (SnapshotAnalysisReceipt, AnalysisResultRef) {
        let attempt = StructureAttemptRef {
            attempt_id: attempt_id.into(),
            owner: owner_id.into(),
        };
        let target = domain::structure::canonical_identity(
            "test-page-target-v1",
            &(&self.revision, &attempt, payload),
        )
        .unwrap();
        let proof = source_kernel::source_runtime::SnapshotAnalysisSession::acquire(
            &self.case_root,
            &self.revision,
            target,
            [String::from("cap:k8s")].into_iter().collect(),
            attempt,
            "kubernetes-artifact-summaries/1".into(),
            "analysis-pages/1".into(),
        )
        .unwrap()
        .seal(payload)
        .unwrap();
        let receipt = proof.receipt().clone();
        let reference = write_analysis_result(&self.case_root, &receipt, payload).unwrap();
        (receipt, reference)
    }
}

#[test]
fn rejects_count_mismatch_status_conflict_and_foreign_attempt_while_root_valid() {
    let fixture = PageFixture::new("k8s-pages-check");
    let page_payload = json!({
        "index": 0,
        "previous": null,
        "records": [{
            "sourceId": "k8s-pages-check",
            "fileId": "f1",
            "path": "etc/kubernetes/manifests/a.yaml",
            "kind": "static_pod_manifest",
            "size": 10,
            "status": "parsed"
        }]
    });
    let (root_receipt, page_ref) = fixture.write_page("att-root", "own-root", &page_payload);
    let mismatched_count = json!({
        "inventory": { "artifactCount": 2 },
        "artifactPages": {
            "pageCount": 1,
            "recordCount": 1,
            "lastPage": page_ref,
            "pageRows": 10,
            "pageBytes": 4096
        }
    });
    assert!(read_artifact_summaries(
        &fixture.case_root,
        &fixture.revision,
        &root_receipt,
        &mismatched_count
    )
    .is_err());

    let (foreign_receipt, foreign_ref) =
        fixture.write_page("att-foreign", "own-foreign", &page_payload);
    assert_ne!(foreign_receipt.attempt, root_receipt.attempt);
    let foreign_output = json!({
        "inventory": { "artifactCount": 1 },
        "artifactPages": {
            "pageCount": 1,
            "recordCount": 1,
            "lastPage": foreign_ref,
            "pageRows": 10,
            "pageBytes": 4096
        }
    });
    assert!(read_artifact_summaries(
        &fixture.case_root,
        &fixture.revision,
        &root_receipt,
        &foreign_output
    )
    .is_err());

    let valid_output = json!({
        "status": "parsed",
        "inventory": { "artifactCount": 1 },
        "artifactPages": {
            "pageCount": 1,
            "recordCount": 1,
            "lastPage": page_ref,
            "pageRows": 10,
            "pageBytes": 4096
        }
    });
    let bad_status_records = [json!({
        "sourceId": "k8s-pages-check",
        "fileId": "f1",
        "path": "etc/kubernetes/manifests/a.yaml",
        "kind": "static_pod_manifest",
        "size": 10,
        "status": "partial"
    })];
    assert!(node_from_analysis_output(
        &DataSourceId("k8s-pages-check".into()),
        "k8s-pages-check".into(),
        &valid_output,
        &bad_status_records,
    )
    .is_err());

    // Valid root + matching page loads cleanly.
    let loaded = read_artifact_summaries(
        &fixture.case_root,
        &fixture.revision,
        &root_receipt,
        &valid_output,
    )
    .unwrap();
    assert!(matches!(loaded, ArtifactSummariesRead::Loaded(ref rows) if rows.len() == 1));
    // schemaVersion >= 2 or missing schemaVersion without artifactPages must fail closed.
    let v2_missing_pages = json!({
        "schemaVersion": 2,
        "inventory": { "artifactCount": 1 },
        "artifacts": [{ "sourceId": "k8s-pages-check" }]
    });
    assert!(read_artifact_summaries(
        &fixture.case_root,
        &fixture.revision,
        &root_receipt,
        &v2_missing_pages,
    )
    .is_err());
    let unversioned_missing_pages = json!({
        "inventory": { "artifactCount": 1 },
        "artifacts": [{ "sourceId": "k8s-pages-check" }]
    });
    assert!(read_artifact_summaries(
        &fixture.case_root,
        &fixture.revision,
        &root_receipt,
        &unversioned_missing_pages,
    )
    .is_err());
    // Explicit legacy schemaVersion == 1 may still read inline artifacts with matching count.
    let v1_inline = json!({
        "schemaVersion": 1,
        "inventory": { "artifactCount": 1 },
        "artifacts": [{ "sourceId": "k8s-pages-check" }]
    });
    let legacy = read_artifact_summaries(
        &fixture.case_root,
        &fixture.revision,
        &root_receipt,
        &v1_inline,
    )
    .unwrap();
    assert!(matches!(legacy, ArtifactSummariesRead::Loaded(ref rows) if rows.len() == 1));
    // Re-checking a valid root returns false (never treated as retired/changed).
    assert!(
        !root_is_changed_or_retired(&fixture.case_root, &fixture.revision, &root_receipt.id)
            .unwrap()
    );

    // Retire the generation by advancing the source to a new generation while deleting the old
    // generation dir; re-reading now confirms GenerationRetired -> Stale fallback.
    let source_id = DataSourceId("k8s-pages-check".into());
    let source_conn =
        persistence_source::control::open_source_db(&fixture.case_root, &source_id).unwrap();
    let store = persistence_source::runtime::open_store_for_write(&source_conn)
        .unwrap()
        .unwrap();
    let old_gen_dir =
        persistence_source::control::bound_source_generation_root(&source_conn, &source_id)
            .unwrap();
    persistence_source::store::replace_source_generation(
        &store,
        &source_id.0,
        "import",
        &"b".repeat(64),
    )
    .unwrap();
    drop(store);
    drop(source_conn);
    std::fs::remove_dir_all(&old_gen_dir).unwrap();
    assert!(matches!(
        read_artifact_summaries(
            &fixture.case_root,
            &fixture.revision,
            &root_receipt,
            &valid_output,
        )
        .unwrap(),
        ArtifactSummariesRead::Stale
    ));
}
