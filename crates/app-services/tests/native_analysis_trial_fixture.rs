#[path = "support/evidence_case.rs"]
mod evidence_case;

use persistence_source::repositories::AnalysisScanRepo;
use persistence_source::repositories::CleanAnalysisCandidateScan;
use persistence_source::repositories::CompleteAnalysisCandidateScan;
use persistence_source::repositories::DiagnosticAnalysisCandidateScan;
use persistence_source::repositories::SourceMetaRepo;
use persistence_source::store::ArtifactRecord;
use persistence_source::store::ArtifactRecordStore;
use persistence_source::store::PersistMode;
use persistence_source::store::TimelineRecord;
use persistence_source::store::TimelineRecordStore;

#[test]
fn extraction_trial_reset_preserves_catalog_and_historical_generation() {
    let fixture = evidence_case::EvidenceCase::new();
    let input = fixture.temp.path().join("evidence");
    std::fs::create_dir_all(&input).unwrap();
    let case = fixture.active.write_session().unwrap();
    let mut source = fixture.building_source(
        &*case,
        "trial",
        &input,
        domain::DataSourceKind::LogicalDirectory,
    );
    evidence_case::entry_with_metadata(
        &source,
        "trial",
        "file",
        "/file.txt",
        12,
        domain::EntryType::File,
        None,
    );
    seed_outputs(&source);
    evidence_case::publish_source(&source, "trial");
    let old_name = source.generation_name().unwrap();
    let old = persistence_source::runtime::require_source_store(&source).unwrap();
    let old_snapshot = old.read_snapshot();
    let old_digest = old
        .generation_manifest("trial")
        .unwrap()
        .immutable_data_digest;
    let revision = AnalysisScanRepo::new(&source).revision().unwrap();
    assert_eq!(
        AnalysisScanRepo::new(&source)
            .list_clean_for_version("v1")
            .unwrap()
            .len(),
        1
    );
    let diagnostics = AnalysisScanRepo::new(&source)
        .list_diagnostics_for_version("v1")
        .unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].warnings, ["fixture candidate read failed"]);
    assert_eq!(diagnostics[0].diagnostic_counts, [0, 0, 1, 0, 0]);
    assert_eq!(
        AnalysisScanRepo::new(&source)
            .list_complete_for_version("v1")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        ArtifactRecordStore::from_read_handle(&old)
            .count(&old_snapshot, Some("trial"))
            .unwrap(),
        1
    );
    assert_eq!(
        TimelineRecordStore::from_read_handle(&old)
            .count_by_time(&old_snapshot, "trial", None, None)
            .unwrap(),
        1
    );

    persistence_source::test_fixtures::reset_analysis_trial(&mut source).unwrap();
    assert_ne!(source.generation_name().unwrap(), old_name);
    let current = persistence_source::runtime::require_source_store(&source).unwrap();
    assert_eq!(
        current
            .generation_manifest("trial")
            .unwrap()
            .immutable_data_digest,
        old_digest
    );
    assert_empty(&source);
    assert!(AnalysisScanRepo::new(&source).revision().unwrap() > revision);
    assert_eq!(
        SourceMetaRepo::new(&source)
            .read("linux.summary.catalog:v1")
            .unwrap()
            .as_deref(),
        Some("preserved-catalog-input")
    );
    assert_eq!(source.source_id().unwrap().as_deref(), Some("trial"));
    assert_eq!(
        ArtifactRecordStore::from_read_handle(&old)
            .count(&old_snapshot, Some("trial"))
            .unwrap(),
        1
    );
    assert_eq!(
        TimelineRecordStore::from_read_handle(&old)
            .count_by_time(&old_snapshot, "trial", None, None)
            .unwrap(),
        1
    );
    let revision = AnalysisScanRepo::new(&source).revision().unwrap();
    persistence_source::test_fixtures::reset_analysis_trial(&mut source).unwrap();
    assert_empty(&source);
    assert!(AnalysisScanRepo::new(&source).revision().unwrap() > revision);
}

fn seed_outputs(source: &persistence_source::SourceWriteSession) {
    let store = persistence_source::runtime::require_source_store_for_write(source).unwrap();
    ArtifactRecordStore::from_source_store((*store).clone())
        .upsert(
            &ArtifactRecord {
                id: "artifact".into(),
                data_source_id: "trial".into(),
                artifact_type: "LinuxSystemConfig".into(),
                source_object_id: Some("file".into()),
                content_sha256: None,
                attrs: serde_json::json!({"extractor_id":"fixture"}),
            },
            PersistMode::SyncAll,
        )
        .unwrap();
    TimelineRecordStore::from_source_store((*store).clone())
        .upsert(
            &TimelineRecord {
                parent_kind: persistence_source::store::TimelineParentKind::File,
                id: "event".into(),
                data_source_id: "trial".into(),
                source_object_id: "file".into(),
                event_type: "Created".into(),
                timestamp: chrono::Utc::now(),
                title: "created".into(),
                description: String::new(),
                parser_id: Some("fixture".into()),
                parser_version: Some("v1".into()),
                confidence: None,
                source_attribution: None,
                attrs: Default::default(),
            },
            PersistMode::SyncAll,
        )
        .unwrap();
    use persistence_source::test_fixtures::encode_key;
    use persistence_source::test_fixtures::KeyPart;
    use persistence_source::test_fixtures::KeyspaceName;
    use persistence_source::test_fixtures::VersionedEnvelope;
    store
        .write_envelope(
            KeyspaceName::Meta,
            encode_key("linux.summary", &[KeyPart::Text("trial".into())]).unwrap(),
            &VersionedEnvelope::new(
                "linux-summary",
                1,
                "summary",
                "trial",
                1,
                b"cached".to_vec(),
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    SourceMetaRepo::new(source)
        .write("linux.summary.catalog:v1", "preserved-catalog-input")
        .unwrap();
    AnalysisScanRepo::new(source)
        .insert_all_checkpoint_batch(
            &[CleanAnalysisCandidateScan {
                source_object_id: "clean".into(),
                capability_key: "LinuxSystemConfig".into(),
                extractor_version: "v1".into(),
                source_size: 1,
                content_identity: "clean".into(),
            }],
            &[DiagnosticAnalysisCandidateScan {
                source_object_id: "diagnostic".into(),
                capability_key: "LinuxSystemConfig".into(),
                extractor_version: "v1".into(),
                source_size: 1,
                content_identity: "diagnostic".into(),
                warnings: vec!["fixture candidate read failed".into()],
                diagnostic_counts: [0, 0, 1, 0, 0],
            }],
            &[CompleteAnalysisCandidateScan {
                source_object_id: "complete".into(),
                capability_key: "LinuxSystemConfig".into(),
                extractor_version: "v1".into(),
                source_size: 1,
                content_identity: "complete".into(),
                artifact_count: 1,
                timeline_event_count: 1,
                output_digest: "a".repeat(64),
                warnings: vec![],
                diagnostic_counts: [0; 5],
            }],
        )
        .unwrap();
}

fn assert_empty(source: &persistence_source::SourceWriteSession) {
    let current = persistence_source::runtime::require_source_store(source).unwrap();
    let snapshot = current.read_snapshot();
    assert_eq!(
        ArtifactRecordStore::from_read_handle(&current)
            .count(&snapshot, Some("trial"))
            .unwrap(),
        0
    );
    assert_eq!(
        TimelineRecordStore::from_read_handle(&current)
            .count_by_time(&snapshot, "trial", None, None)
            .unwrap(),
        0
    );
    assert!(AnalysisScanRepo::new(source)
        .list_clean_for_version("v1")
        .unwrap()
        .is_empty());
    assert!(AnalysisScanRepo::new(source)
        .list_diagnostics_for_version("v1")
        .unwrap()
        .is_empty());
    assert!(AnalysisScanRepo::new(source)
        .list_complete_for_version("v1")
        .unwrap()
        .is_empty());
    use persistence_source::test_fixtures::encode_key;
    use persistence_source::test_fixtures::KeyPart;
    use persistence_source::test_fixtures::KeyspaceName;
    assert!(current
        .read_envelope(
            &snapshot,
            KeyspaceName::Meta,
            &encode_key("linux.summary", &[KeyPart::Text("trial".into())]).unwrap()
        )
        .unwrap()
        .is_none());
}
