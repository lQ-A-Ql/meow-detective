use std::thread;

use super::*;

#[test]
fn failed_candidate_restores_only_records_from_its_fixed_original_snapshot() {
    let (_root, connection, source) = setup();
    let cancel = AtomicBool::new(false);
    let generation =
        super::super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    let writer = source.clone();
    thread::spawn(move || {
        let mut changed = artifact("old", "old", "linux.web.old");
        changed.title = "unconfirmed replacement".into();
        ArtifactRecordStore::from_source_store(writer.clone())
            .upsert_batch(
                &[
                    persistence_source::repositories::artifact_repo::artifact_record(
                        &changed, "source-1",
                    ),
                    persistence_source::repositories::artifact_repo::artifact_record(
                        &artifact("unconfirmed", "old", "linux.web.old"),
                        "source-1",
                    ),
                ],
                PersistMode::SyncAll,
            )
            .unwrap();
        let mut changed = event("old-event", "old", "linux.web.old");
        changed.title = "unconfirmed event replacement".into();
        TimelineRecordStore::from_source_store(writer)
            .upsert_batch(
                &[
                    persistence_source::repositories::timeline_repo::timeline_record(
                        &changed, "source-1",
                    ),
                    persistence_source::repositories::timeline_repo::timeline_record(
                        &event("unconfirmed-event", "old", "linux.web.old"),
                        "source-1",
                    ),
                ],
                PersistMode::SyncAll,
            )
            .unwrap();
    })
    .join()
    .unwrap();
    generation
        .write_batch(
            &[artifact("partial", "old", "linux.web.new")],
            &[event("partial-event", "old", "linux.web.new")],
        )
        .unwrap();
    assert_eq!(
        generation
            .preserve_replacements(&[replacement()], &cancel)
            .unwrap(),
        2
    );
    let snapshot = generation.store.database().read_snapshot();
    let artifacts = ArtifactRecordStore::from_source_store(generation.store.clone());
    let timeline = TimelineRecordStore::from_source_store(generation.store.clone());
    assert_eq!(
        artifacts
            .get(&snapshot, "source-1", "old")
            .unwrap()
            .unwrap()
            .attrs["title"],
        "old",
    );
    assert_eq!(
        timeline
            .get(&snapshot, "source-1", "old-event")
            .unwrap()
            .unwrap()
            .title,
        "old-event"
    );
    for id in ["unconfirmed", "partial"] {
        assert!(artifacts.get(&snapshot, "source-1", id).unwrap().is_none());
    }
    for id in ["unconfirmed-event", "partial-event"] {
        assert!(timeline.get(&snapshot, "source-1", id).unwrap().is_none());
    }
    let current = ArtifactRecordStore::from_source_store(source);
    let current_snapshot = current.read_snapshot();
    assert_eq!(
        current
            .get(&current_snapshot, "source-1", "old")
            .unwrap()
            .unwrap()
            .attrs["title"],
        "unconfirmed replacement",
    );
    assert!(current
        .get(&current_snapshot, "source-1", "unconfirmed")
        .unwrap()
        .is_some());
}

#[test]
fn a_candidate_without_a_confirmed_original_snapshot_cannot_restore_unpublished_records() {
    let (root, connection, source) = setup();
    let cancel = AtomicBool::new(false);
    let (_case, baseline) = unconfirmed_baseline(&root, &connection);
    assert!(baseline.reference().is_none());
    let generation = super::super::baseline::begin_streaming_from_baseline(
        &connection,
        "source-1",
        &baseline,
        &cancel,
        |_| {},
    )
    .unwrap();
    generation
        .write_batch(
            &[artifact("partial", "old", "linux.web.new")],
            &[event("partial-event", "old", "linux.web.new")],
        )
        .unwrap();
    assert_eq!(
        generation
            .preserve_replacements(&[replacement()], &cancel)
            .unwrap(),
        0
    );
    let snapshot = generation.store.database().read_snapshot();
    assert_eq!(
        ArtifactRecordStore::from_source_store(generation.store.clone())
            .count(&snapshot, Some("source-1"))
            .unwrap(),
        0
    );
    assert_eq!(
        TimelineRecordStore::from_source_store(generation.store.clone())
            .count_by_time(&snapshot, "source-1", None, None)
            .unwrap(),
        0
    );
    let original = ArtifactRecordStore::from_source_store(source);
    assert!(original
        .get(&original.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_some());
}

fn unconfirmed_baseline(
    root: &tempfile::TempDir,
    source: &(impl persistence_source::SourceWriteAccess + ?Sized),
) -> (
    persistence_sqlite::CaseWriteSession,
    crate::analysis_service::AnalysisBaseline,
) {
    use domain::structure::{AcquisitionId, SourceRevisionContent};
    use domain::{
        CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
    };
    use persistence_sqlite::repositories::{
        case_repo::CaseRepo, datasource_repo::DataSourceRepo,
        source_revision_repo::SourceRevisionRepo,
    };

    let case_root = root.path().join("case");
    std::fs::create_dir_all(case_root.join("artifacts/objects")).unwrap();
    let evidence = root.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("actual.txt"), b"actual directory input").unwrap();
    let case =
        persistence_sqlite::CaseWriteSession::open_or_create(&case_root.join("app.db")).unwrap();
    case.run_migrations().unwrap();
    let case_id = CaseId("case-1".into());
    CaseRepo::new(&case)
        .create(&CaseMeta {
            id: case_id.clone(),
            name: "Unconfirmed analysis".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        })
        .unwrap();
    let input = DataSource {
        id: DataSourceId("source-1".into()),
        name: "Actual source".into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: evidence,
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage("source-1", Some("linux"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(&case)
        .insert_with_storage(&case_id, &input, &storage)
        .unwrap();
    persistence_source::repositories::datasource_repo::DataSourceRepo::new(source)
        .upsert_source_local_metadata(&case_id, &input)
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(source)
        .unwrap()
        .unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            "source-1".into(),
        )],
    )
    .unwrap();
    let marker = persistence_source::store::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        "source-1",
        "source-1",
        1,
        Vec::new(),
    );
    store
        .write_envelope(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            PersistMode::SyncAll,
        )
        .unwrap();
    let revision = SourceRevisionRepo::new(&case)
        .bind(
            &case_id.0,
            "source-1",
            &SourceRevisionContent::observed(
                AcquisitionId::new("source-1").unwrap(),
                0,
                Some("actual-directory-observation".into()),
            ),
            false,
        )
        .unwrap();
    let scope =
        source_kernel::source_runtime::read_scope::SourceReadScope::acquire(&case_root, &revision)
            .unwrap();
    let baseline = crate::analysis_service::AnalysisBaseline::resolve(
        &case,
        &case_root,
        &scope,
        &AtomicBool::new(false),
    )
    .unwrap();
    (case, baseline)
}

fn replacement() -> AnalysisOutputReplacement {
    AnalysisOutputReplacement {
        source_object_id: "old".into(),
        producer: AnalysisOutputProducer::Prefix("linux.web."),
    }
}
