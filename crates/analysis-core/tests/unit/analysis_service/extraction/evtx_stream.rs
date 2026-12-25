use super::*;
use domain::FileEntryId;
use persistence_source::repositories::ArtifactRepo;

struct Source {
    connection: persistence_source::SourceWriteSession,
    _root: tempfile::TempDir,
}

fn source() -> Source {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/evtx-stream-tests");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::tempdir_in(workspace).unwrap();
    let path = root.path().join("case/sources/evtx-source/source.db");
    let connection =
        persistence_source::control::open_source_database(&path, "evtx-source").unwrap();
    let metadata = domain::DataSource {
        id: domain::DataSourceId("evtx-source".into()),
        name: "EVTX".into(),
        kind: domain::DataSourceKind::LogicalDirectory,
        source_path: "evidence".into(),
        imported_at: chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    persistence_source::repositories::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&domain::CaseId("case".into()), &metadata)
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&connection)
        .unwrap()
        .unwrap();
    persistence_source::store::replace_source_generation(
        &store,
        "evtx-source",
        "fixture",
        &"a".repeat(64),
    )
    .unwrap();
    let key = persistence_source::test_fixtures::encode_key(
        "projection",
        &[persistence_source::test_fixtures::KeyPart::Text(
            "evtx-source".into(),
        )],
    )
    .unwrap();
    let marker = persistence_source::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        "projection:evtx-source",
        "evtx-source",
        1,
        b"evtx-source".to_vec(),
    );
    store
        .write_envelope(
            persistence_source::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    drop(store);
    Source {
        connection,
        _root: root,
    }
}

fn candidate() -> EvidenceCandidate {
    let size = std::fs::metadata(testing::fixtures::tiny_system_evtx())
        .unwrap()
        .len();
    EvidenceCandidate {
        file_id: FileEntryId("evtx-input".into()),
        data_source_id: "evtx-source".into(),
        partition_index: Some(0),
        path: "Windows/System32/winevt/Logs/System.evtx".into(),
        size,
        catalog_confirms_empty: false,
        encrypted: false,
        content_identity: "public-evtx-fixture".into(),
        companions: Vec::new(),
        evidence_kind: "event_log".into(),
        parser: "evtx.structured".into(),
        category: "EventLogs".into(),
        modified_at: None,
    }
}

#[test]
fn file_backed_evtx_stream_keeps_outputs_staged_until_publication() {
    let fixture = source();
    let cancel = AtomicBool::new(false);
    let generation = crate::analysis_service::extraction::native_output::begin_streaming(
        &fixture.connection,
        "evtx-source",
        &cancel,
        |_| {},
    )
    .unwrap();
    let reader = std::fs::File::open(testing::fixtures::tiny_system_evtx()).unwrap();
    let parsed = persist_reader(&generation, &candidate(), Box::new(reader), &cancel).unwrap();
    assert!(parsed.artifact_count > 0);
    assert!(!parsed.output_digest.is_empty());
    assert_eq!(ArtifactRepo::new(&fixture.connection).count().unwrap(), 0);
    drop(generation);
    assert_eq!(ArtifactRepo::new(&fixture.connection).count().unwrap(), 0);
}

#[test]
fn file_backed_evtx_stream_honors_cancellation_before_reading() {
    let fixture = source();
    let cancel = AtomicBool::new(false);
    let generation = crate::analysis_service::extraction::native_output::begin_streaming(
        &fixture.connection,
        "evtx-source",
        &cancel,
        |_| {},
    )
    .unwrap();
    cancel.store(true, Ordering::Release);
    let reader = std::fs::File::open(testing::fixtures::tiny_system_evtx()).unwrap();
    assert!(matches!(
        persist_reader(&generation, &candidate(), Box::new(reader), &cancel),
        Err(AnalysisServiceError::Cancelled)
    ));
    assert_eq!(ArtifactRepo::new(&fixture.connection).count().unwrap(), 0);
}

#[test]
fn buffered_evtx_visitor_matches_the_file_visitor_without_publishing() {
    let cancel = AtomicBool::new(false);
    let candidates = candidate();
    let file = std::fs::File::open(testing::fixtures::tiny_system_evtx()).unwrap();
    let bytes = std::fs::read(testing::fixtures::tiny_system_evtx()).unwrap();
    let parse = |reader: Box<dyn evidence_core::ReadSeek>| {
        let fixture = source();
        let generation = crate::analysis_service::extraction::native_output::begin_streaming(
            &fixture.connection,
            "evtx-source",
            &cancel,
            |_| {},
        )
        .unwrap();
        let outcome = persist_reader(&generation, &candidates, reader, &cancel).unwrap();
        assert_eq!(ArtifactRepo::new(&fixture.connection).count().unwrap(), 0);
        outcome
    };
    let file = parse(Box::new(file));
    let buffer = parse(Box::new(std::io::Cursor::new(bytes)));
    assert!(file.artifact_count > 0);
    assert_eq!(file.artifact_count, buffer.artifact_count);
    assert_eq!(file.output_digest, buffer.output_digest);
    assert_eq!(file.warnings, buffer.warnings);
}
