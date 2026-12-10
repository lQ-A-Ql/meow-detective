use crate::analysis_service::extraction::state::{
    AnalysisOutputProducer, AnalysisOutputReplacement,
};
use chrono::Utc;
use domain::{Artifact, ArtifactId, FileEntryId, TimelineEvent, TimelineEventId};
use persistence_source::fjall::{
    ArtifactRecordStore, DatabaseConfig, PersistMode, SourceStore, TimelineRecordStore,
};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "native_output_publication.rs"]
mod publication;
#[path = "native_output_snapshots.rs"]
mod snapshots;
#[path = "native_output_staging.rs"]
mod staging;

fn setup() -> (tempfile::TempDir, Connection, SourceStore) {
    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/encapsulation-implementation/analysis-native-output");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let case_root = root.path().join("case");
    let source_dir = case_root.join("sources").join("source-1");
    std::fs::create_dir_all(&source_dir).unwrap();
    let connection =
        persistence_sqlite::open_or_create_source(&source_dir.join("source.db")).unwrap();
    persistence_source::control::identity::configure_source_identity(&connection, "source-1")
        .unwrap();
    persistence_source::control::generation::configure_source_fjall(
        &connection,
        &source_dir.join("source.db"),
    )
    .unwrap();
    let runtime =
        persistence_source::runtime::ReadWriteStorageRuntime::open(source_dir.join("source.fjall"))
            .unwrap();
    let handle = runtime.source();
    let store = handle.source_store().clone();
    let artifacts = ArtifactRecordStore::from_source_store(store.clone());
    artifacts
        .upsert(
            &persistence_source::repositories::artifact_repo::artifact_record(
                &artifact("old", "old", "linux.web.old"),
                "source-1",
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    let timeline = TimelineRecordStore::from_source_store(store.clone());
    timeline
        .upsert(
            &persistence_source::repositories::timeline_repo::timeline_record(
                &event("old-event", "old", "linux.web.old"),
                "source-1",
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::fjall::seal_source_generation_with_control(
        &store,
        "source-1",
        "attempt-1",
        &"a".repeat(64),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    (root, connection, store)
}

fn artifact(id: &str, object: &str, extractor: &str) -> Artifact {
    Artifact {
        id: ArtifactId(id.into()),
        family: "LinuxWebFinding".into(),
        source_object_id: Some(FileEntryId(object.into())),
        title: id.into(),
        summary: id.into(),
        extractor_id: Some(extractor.into()),
        extractor_version: Some("1".into()),
        confidence: Some(1.0),
        source_attribution: None,
        created_at: Utc::now(),
        attrs: BTreeMap::new(),
    }
}

fn event(id: &str, object: &str, parser: &str) -> TimelineEvent {
    TimelineEvent {
        id: TimelineEventId(id.into()),
        source_object_id: object.into(),
        event_type: "FILE_MODIFIED".into(),
        timestamp: Utc::now(),
        title: id.into(),
        description: id.into(),
        parser_id: Some(parser.into()),
        parser_version: Some("1".into()),
        confidence: Some(1.0),
        source_attribution: None,
        attrs: BTreeMap::new(),
    }
}

#[test]
fn publication_and_projection_request_commit_together() {
    let (root, connection, _source) = setup();
    let before = persistence_source::runtime::require_source_store(&connection)
        .unwrap()
        .database()
        .path()
        .to_owned();
    let mut staged = super::stage(
        &connection,
        &root.path().join("case"),
        "source-1",
        &[artifact("published", "object", "linux.web.current")],
        &[],
        &[],
    )
    .unwrap();
    let transaction =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    let publication = staged.bind(&transaction).unwrap();
    assert_eq!(
        persistence_source::publication::case_projection::requested(&transaction)
            .unwrap()
            .as_deref(),
        Some(staged.name.as_str())
    );
    drop(transaction);
    drop(publication);
    assert!(
        persistence_source::publication::case_projection::requested(&connection)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        persistence_source::runtime::require_source_store(&connection)
            .unwrap()
            .database()
            .path(),
        before
    );
    let transaction =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    let publication = staged.bind(&transaction).unwrap();
    transaction.commit().unwrap();
    drop(publication);
    staged.commit();
    assert_eq!(
        persistence_source::publication::case_projection::requested(&connection)
            .unwrap()
            .as_deref(),
        Some(staged.name.as_str())
    );
    let current = persistence_source::runtime::require_source_store(&connection).unwrap();
    let artifacts = ArtifactRecordStore::from_source_store((*current).clone());
    assert!(artifacts
        .get(&artifacts.read_snapshot(), "source-1", "published")
        .unwrap()
        .is_some());
}

#[test]
fn concurrent_staged_generations_require_the_original_publication() {
    let (root, connection, _source) = setup();
    let case_root = root.path().join("case");
    let mut first = super::stage(
        &connection,
        &case_root,
        "source-1",
        &[artifact("first", "object", "linux.web.current")],
        &[],
        &[],
    )
    .unwrap();
    let second = super::stage(
        &connection,
        &case_root,
        "source-1",
        &[artifact("second", "object", "linux.web.current")],
        &[],
        &[],
    )
    .unwrap();
    let transaction =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    let publication = first.bind(&transaction).unwrap();
    transaction.commit().unwrap();
    drop(publication);
    first.commit();
    let transaction =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    assert!(second.bind(&transaction).is_err());
    drop(transaction);
    let current = persistence_source::runtime::require_source_store(&connection).unwrap();
    let artifacts = ArtifactRecordStore::from_source_store((*current).clone());
    let snapshot = artifacts.read_snapshot();
    assert!(artifacts
        .get(&snapshot, "source-1", "first")
        .unwrap()
        .is_some());
    assert!(artifacts
        .get(&snapshot, "source-1", "second")
        .unwrap()
        .is_none());
}

#[test]
fn analysis_generation_replacement_preserves_previous_source_until_commit() {
    let (root, connection, source) = setup();
    let replacement = AnalysisOutputReplacement {
        source_object_id: "old".into(),
        producer: AnalysisOutputProducer::Prefix("linux.web."),
    };
    let staged = super::stage(
        &connection,
        &root.path().join("case"),
        "source-1",
        &[artifact("new", "old", "linux.web.current")],
        &[event("new-event", "old", "linux.web.current")],
        &[replacement],
    )
    .unwrap();
    let staged_path = root.path().join("case/sources/source-1").join(&staged.name);
    let old = ArtifactRecordStore::from_source_store(source.clone());
    assert!(old
        .get(&old.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_some());
    let staged_store = SourceStore::open(
        root.path().join("case/sources/source-1").join(&staged.name),
        DatabaseConfig::default(),
    )
    .unwrap();
    let staged_artifacts = ArtifactRecordStore::from_source_store(staged_store.clone());
    assert!(staged_artifacts
        .get(&staged_artifacts.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_none());
    assert!(staged_artifacts
        .get(&staged_artifacts.read_snapshot(), "source-1", "new")
        .unwrap()
        .is_some());
    drop(staged_store);
    drop(staged);
    assert!(!staged_path.exists());
}

#[test]
fn rebuild_derived_metrics_without_writes_leaves_derived_counts_unchanged() {
    let (_root, connection, source) = setup();
    crate::analysis_service::report_summary::rebuild(&source, "source-1", &AtomicBool::new(false))
        .unwrap();
    let snapshot = source.database().read_snapshot();
    let published_artifacts = ArtifactRecordStore::from_source_store(source.clone())
        .count(&snapshot, Some("source-1"))
        .unwrap();
    let published_events = TimelineRecordStore::from_source_store(source.clone())
        .count_by_time(&snapshot, "source-1", None, None)
        .unwrap();
    assert_eq!((published_artifacts, published_events), (1, 1));
    drop(snapshot);

    let generation =
        super::begin_streaming(&connection, "source-1", &AtomicBool::new(false), |_| {}).unwrap();
    let before = generation.store.catalog_update_sequence().unwrap();
    generation
        .rebuild_derived_metrics(&AtomicBool::new(false), |_| {})
        .unwrap();
    assert_eq!(generation.store.catalog_update_sequence().unwrap(), before);

    let snapshot = generation.store.database().read_snapshot();
    let artifacts = ArtifactRecordStore::from_source_store(generation.store.clone());
    let timeline = TimelineRecordStore::from_source_store(generation.store.clone());
    assert_eq!(
        artifacts.count(&snapshot, Some("source-1")).unwrap(),
        published_artifacts
    );
    assert_eq!(
        timeline
            .count_by_time(&snapshot, "source-1", None, None)
            .unwrap(),
        published_events
    );
    assert!(artifacts
        .get(&snapshot, "source-1", "old")
        .unwrap()
        .is_some());
    assert!(timeline
        .get(&snapshot, "source-1", "old-event")
        .unwrap()
        .is_some());
    drop(snapshot);
    drop(artifacts);
    drop(timeline);
    let super::StreamingGeneration { staged, store, .. } = generation;
    drop(store);
    drop(staged);
}

#[test]
fn streaming_summary_tracks_relevant_insertions_and_removals() {
    let (_root, connection, _source) = setup();
    let cancel = AtomicBool::new(false);
    let generation = super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    generation.rebuild_derived_metrics(&cancel, |_| {}).unwrap();
    let mut browser = artifact("browser", "history", "browser.history");
    browser.family = "BrowserHistory".into();
    generation.write_batch(&[browser], &[]).unwrap();
    generation.rebuild_derived_metrics(&cancel, |_| {}).unwrap();
    assert_eq!(read_summary(&generation.store).browsers.record_count, 1);
    let mut staged = generation.seal(&cancel, |_, _| {}).unwrap();
    let transaction =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    let publication = staged.bind(&transaction).unwrap();
    transaction.commit().unwrap();
    drop(publication);
    staged.commit();

    let generation = super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    generation
        .complete_replacements(
            &[AnalysisOutputReplacement {
                source_object_id: "history".into(),
                producer: AnalysisOutputProducer::Prefix("browser."),
            }],
            &cancel,
        )
        .unwrap();
    generation.rebuild_derived_metrics(&cancel, |_| {}).unwrap();
    assert_eq!(read_summary(&generation.store).browsers.record_count, 0);
}

fn read_summary(store: &SourceStore) -> domain::report::ReportSourceSummary {
    store
        .read_envelope(
            &store.database().read_snapshot(),
            persistence_source::fjall::KeyspaceName::Meta,
            &crate::analysis_service::report_summary::summary_key("source-1").unwrap(),
        )
        .unwrap()
        .unwrap()
        .decode_payload()
        .unwrap()
}

#[test]
fn checkpoint_and_linux_catalog_commit_advance_one_analysis_revision() {
    use crate::analysis_service::{
        candidates::LinuxCatalogMetadata, extraction::state::ExtractionState,
    };
    use persistence_sqlite::repositories::analysis_scan_repo::{
        AnalysisScanRepo, CleanAnalysisCandidateScan,
    };

    let (_root, connection, _source) = setup();
    let before = AnalysisScanRepo::new(&connection).revision().unwrap();
    let cancel = AtomicBool::new(false);
    let staged = super::begin_streaming(&connection, "source-1", &cancel, |_| {})
        .unwrap()
        .seal(&cancel, |_, _| {})
        .unwrap();
    let mut state = ExtractionState::new(&[]);
    state.clean_scans.push(CleanAnalysisCandidateScan {
        source_object_id: "empty-input".into(),
        capability_key: "LinuxSystemConfig".into(),
        extractor_version: "1".into(),
        source_size: 0,
        content_identity: "empty".into(),
    });
    state.record_linux_catalog(LinuxCatalogMetadata::default());
    crate::analysis_service::extraction::output_persistence::commit_analysis_control(
        &connection,
        &mut state,
        staged,
    )
    .unwrap();
    assert_eq!(
        AnalysisScanRepo::new(&connection).revision().unwrap(),
        before + 1
    );
}

fn assert_no_build_generation(root: &std::path::Path) {
    let source_dir = root.join("case/sources/source-1");
    let names = std::fs::read_dir(source_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert!(
        names
            .iter()
            .all(|name| !name.starts_with("source.fjall.build.")),
        "{names:?}"
    );
}

#[test]
fn cancellation_during_clone_removes_build_and_preserves_published_records() {
    let (root, connection, source) = setup();
    let published = ArtifactRecordStore::from_source_store(source.clone());
    let records = (0..5_000)
        .map(|index| {
            persistence_source::repositories::artifact_repo::artifact_record(
                &artifact(&format!("extra-{index}"), "old", "linux.web.old"),
                "source-1",
            )
        })
        .collect::<Vec<_>>();
    published
        .upsert_batch(&records, PersistMode::SyncAll)
        .unwrap();
    let revision = published
        .cursor_revision(&published.read_snapshot())
        .unwrap();
    let cancel = AtomicBool::new(false);
    let mut copied = 0;
    let result = super::begin_streaming(&connection, "source-1", &cancel, |progress| {
        copied = progress.records_copied;
        if copied > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(
        result,
        Err(crate::analysis_service::error::AnalysisServiceError::Cancelled)
    ));
    assert!(copied > 0);
    assert_no_build_generation(root.path());
    let snapshot = published.read_snapshot();
    assert_eq!(published.count(&snapshot, Some("source-1")).unwrap(), 5_001);
    assert_eq!(published.cursor_revision(&snapshot).unwrap(), revision);
    assert!(published
        .get(&snapshot, "source-1", "old")
        .unwrap()
        .is_some());
}

#[test]
fn dropping_streaming_generation_releases_store_before_removing_build() {
    let (root, connection, _source) = setup();
    let generation =
        super::begin_streaming(&connection, "source-1", &AtomicBool::new(false), |_| {}).unwrap();
    let path = generation.staged.path.clone();
    assert!(path.is_dir());
    drop(generation);
    assert!(!path.exists());
    assert_no_build_generation(root.path());
}

#[test]
fn failed_nonstreaming_stage_removes_build_and_preserves_published_records() {
    let (root, connection, source) = setup();
    let invalid = artifact("", "old", "linux.web.new");
    assert!(super::stage(
        &connection,
        &root.path().join("case"),
        "source-1",
        &[invalid],
        &[],
        &[],
    )
    .is_err());
    assert_no_build_generation(root.path());
    let published = ArtifactRecordStore::from_source_store(source);
    let snapshot = published.read_snapshot();
    assert_eq!(published.count(&snapshot, Some("source-1")).unwrap(), 1);
    assert!(published
        .get(&snapshot, "source-1", "old")
        .unwrap()
        .is_some());
}

#[test]
fn replacement_reads_only_selected_source_objects_and_preserves_published_data() {
    let (_root, connection, source) = setup();
    let records = (0..2_000)
        .map(|index| {
            persistence_source::repositories::artifact_repo::artifact_record(
                &artifact(
                    &format!("unrelated-{index}"),
                    &format!("object-{index}"),
                    "linux.web.old",
                ),
                "source-1",
            )
        })
        .collect::<Vec<_>>();
    let published = ArtifactRecordStore::from_source_store(source.clone());
    published
        .upsert_batch(&records, PersistMode::SyncAll)
        .unwrap();
    persistence_source::fjall::instrumentation::enable();
    let generation =
        super::begin_streaming(&connection, "source-1", &AtomicBool::new(false), |_| {}).unwrap();
    persistence_source::fjall::instrumentation::reset();
    generation
        .complete_replacements(
            &[AnalysisOutputReplacement {
                source_object_id: "old".into(),
                producer: AnalysisOutputProducer::Prefix("linux.web."),
            }],
            &AtomicBool::new(false),
        )
        .unwrap();
    let counters = persistence_source::fjall::instrumentation::snapshot();
    assert!(
        counters.scan_entries < 20,
        "replacement scanned unrelated objects: {counters:?}"
    );
    let staged = ArtifactRecordStore::from_source_store(generation.store.clone());
    assert!(staged
        .get(&staged.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_none());
    assert!(published
        .get(&published.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_some());
}

#[test]
fn cancellation_before_candidate_commit_discards_the_new_generation() {
    let (root, connection, source) = setup();
    let cancel = AtomicBool::new(false);
    let generation = super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    generation
        .write_batch(&[artifact("new", "old", "linux.web.new")], &[])
        .unwrap();
    cancel.store(true, Ordering::Release);
    let result = generation.complete_replacements(
        &[AnalysisOutputReplacement {
            source_object_id: "old".into(),
            producer: AnalysisOutputProducer::Prefix("linux.web."),
        }],
        &cancel,
    );
    assert!(matches!(
        result,
        Err(crate::analysis_service::AnalysisServiceError::Cancelled)
    ));
    drop(generation);
    assert_no_build_generation(root.path());
    let published = ArtifactRecordStore::from_source_store(source);
    assert!(published
        .get(&published.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_some());
}

#[test]
fn candidate_output_retains_original_records_until_successful_completion() {
    let (_root, connection, source) = setup();
    let scope = AnalysisOutputReplacement {
        source_object_id: "old".into(),
        producer: AnalysisOutputProducer::Prefix("linux.web."),
    };
    let cancel = AtomicBool::new(false);
    let generation = super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    let current = ArtifactRecordStore::from_source_store(generation.store.clone());
    assert!(current
        .get(&current.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_some());
    generation
        .write_batch(&[artifact("new", "old", "linux.web.new")], &[])
        .unwrap();
    generation.complete_replacements(&[scope], &cancel).unwrap();
    assert!(current
        .get(&current.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_none());
    assert!(current
        .get(&current.read_snapshot(), "source-1", "new")
        .unwrap()
        .is_some());
    let published = ArtifactRecordStore::from_source_store(source);
    assert!(published
        .get(&published.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_some());
}

#[test]
fn failed_streamed_candidate_removes_partial_outputs_and_restores_original_records() {
    let (_root, connection, _source) = setup();
    let scope = AnalysisOutputReplacement {
        source_object_id: "old".into(),
        producer: AnalysisOutputProducer::Prefix("linux.web."),
    };
    let cancel = AtomicBool::new(false);
    let generation = super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    generation
        .write_batch(
            &[artifact("partial", "old", "linux.web.new")],
            &[event("partial-event", "old", "linux.web.new")],
        )
        .unwrap();
    assert_eq!(
        generation.preserve_replacements(&[scope], &cancel).unwrap(),
        2
    );
    generation.rebuild_derived_metrics(&cancel, |_| {}).unwrap();
    let current = ArtifactRecordStore::from_source_store(generation.store.clone());
    let timeline = TimelineRecordStore::from_source_store(generation.store.clone());
    assert!(current
        .get(&current.read_snapshot(), "source-1", "old")
        .unwrap()
        .is_some());
    assert!(current
        .get(&current.read_snapshot(), "source-1", "partial")
        .unwrap()
        .is_none());
    assert!(timeline
        .get(&timeline.read_snapshot(), "source-1", "old-event")
        .unwrap()
        .is_some());
    assert!(timeline
        .get(&timeline.read_snapshot(), "source-1", "partial-event")
        .unwrap()
        .is_none());
    assert_eq!(
        current
            .count(&current.read_snapshot(), Some("source-1"))
            .unwrap(),
        1
    );
}

#[test]
fn plugin_failure_preserves_only_its_own_previous_producer() {
    let (_root, connection, source) = setup();
    let originals = ArtifactRecordStore::from_source_store(source.clone());
    originals
        .upsert_batch(
            &[
                persistence_source::repositories::artifact_repo::artifact_record(
                    &artifact("plugin-a-old", "plugins", "plugin.a"),
                    "source-1",
                ),
                persistence_source::repositories::artifact_repo::artifact_record(
                    &artifact("plugin-b-old", "plugins", "plugin.b"),
                    "source-1",
                ),
            ],
            PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::fjall::replace_source_generation(
        &source,
        "source-1",
        "plugins",
        &"b".repeat(64),
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let generation = super::begin_streaming(&connection, "source-1", &cancel, |_| {}).unwrap();
    generation
        .write_batch(
            &[
                artifact("plugin-a-new", "plugins", "plugin.a"),
                artifact("plugin-b-partial", "plugins", "plugin.b"),
            ],
            &[],
        )
        .unwrap();
    generation
        .complete_replacements(
            &[AnalysisOutputReplacement {
                source_object_id: "plugins".into(),
                producer: AnalysisOutputProducer::ExtractorId("plugin.a".into()),
            }],
            &cancel,
        )
        .unwrap();
    generation
        .preserve_replacements(
            &[AnalysisOutputReplacement {
                source_object_id: "plugins".into(),
                producer: AnalysisOutputProducer::ExtractorId("plugin.b".into()),
            }],
            &cancel,
        )
        .unwrap();
    let current = ArtifactRecordStore::from_source_store(generation.store.clone());
    let snapshot = current.read_snapshot();
    for id in ["plugin-a-new", "plugin-b-old"] {
        assert!(
            current.get(&snapshot, "source-1", id).unwrap().is_some(),
            "{id}"
        );
    }
    for id in ["plugin-a-old", "plugin-b-partial"] {
        assert!(
            current.get(&snapshot, "source-1", id).unwrap().is_none(),
            "{id}"
        );
    }
}
