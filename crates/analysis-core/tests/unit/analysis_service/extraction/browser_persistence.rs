use super::*;
use chrono::Utc;
use domain::{Artifact, ArtifactId, FileEntryId, TimelineEvent, TimelineEventId};
use persistence_source::repositories::{artifact_repo::ArtifactRepo, timeline_repo::TimelineRepo};
use persistence_source::SourceWriteSession;
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

const CASE_ID: &str = "case-browser";
const DATA_SOURCE_ID: &str = "source-browser";

#[test]
fn cancellation_drops_the_unpublished_generation_without_changing_published_outputs() {
    let fixture = native_source();
    let cancel = AtomicBool::new(true);
    let (bytes, candidate) = browser_candidate();
    let preload = BrowserPreloadContext::empty();
    let output = crate::analysis_service::extraction::native_output::begin_streaming(
        &fixture.connection,
        DATA_SOURCE_ID,
        &AtomicBool::new(false),
        |_| {},
    )
    .expect("stage browser generation");

    assert!(matches!(
        persist_worker(&output, &candidate, &bytes, &[], &preload, &cancel),
        Err(AnalysisServiceError::Cancelled)
    ));
    drop(output);
    assert_previous_outputs_unchanged(&fixture.connection);
    assert_eq!(checkpoint_count(&fixture.connection), 0);
    assert_no_build_generation(&fixture.source_dir);
}

struct NativeSource {
    _root: tempfile::TempDir,
    source_dir: std::path::PathBuf,
    connection: SourceWriteSession,
}

fn native_source() -> NativeSource {
    let root = tempfile::tempdir().expect("create native source fixture");
    let source_dir = root.path().join("case/sources").join(DATA_SOURCE_ID);
    std::fs::create_dir_all(&source_dir).expect("create source directory");
    let database_path = source_dir.join("source.db");
    let connection = SourceWriteSession::open_at_path(&database_path, DATA_SOURCE_ID)
        .expect("open source database");
    let source = domain::DataSource {
        id: domain::DataSourceId(DATA_SOURCE_ID.into()),
        name: "Browser".into(),
        kind: domain::DataSourceKind::LogicalDirectory,
        source_path: "evidence".into(),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    persistence_source::repositories::datasource_repo::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&domain::CaseId(CASE_ID.into()), &source)
        .expect("register source");
    let runtime =
        persistence_source::runtime::ReadWriteStorageRuntime::open(source_dir.join("source.fjall"))
            .expect("open source runtime");
    let handle = runtime.source();
    let store = handle.source_store().clone();
    persistence_source::store::ArtifactRecordStore::from_source_store(store.clone())
        .upsert(
            &persistence_source::repositories::artifact_repo::artifact_record(
                &previous_artifact(),
                DATA_SOURCE_ID,
            ),
            persistence_source::store::PersistMode::SyncAll,
        )
        .expect("seed previous artifact");
    persistence_source::store::TimelineRecordStore::from_source_store(store.clone())
        .upsert(
            &persistence_source::repositories::timeline_repo::timeline_record(
                &previous_event(),
                DATA_SOURCE_ID,
            ),
            persistence_source::store::PersistMode::SyncAll,
        )
        .expect("seed previous timeline event");
    persistence_source::store::seal_source_generation_with_control(
        &store,
        DATA_SOURCE_ID,
        "fixture",
        &"a".repeat(64),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .expect("seal native source fixture");
    drop(store);
    NativeSource {
        _root: root,
        source_dir,
        connection,
    }
}

fn browser_candidate() -> (Vec<u8>, EvidenceCandidate) {
    let bytes = artifacts_browser::test_support::chromium_history_bytes(
        &[artifacts_browser::test_support::HistoryUrl {
            id: 1,
            url: Some("https://example.test/"),
            title: Some("Page"),
            visit_count: 1107,
            raw_time: None,
        }],
        &(1..=1107)
            .map(|id| artifacts_browser::test_support::HistoryVisit {
                id,
                url_id: 1,
                raw_time: Some(13300000000000001),
            })
            .collect::<Vec<_>>(),
        &[],
    )
    .expect("create browser input");
    let candidate = EvidenceCandidate {
        file_id: FileEntryId("history".into()),
        data_source_id: DATA_SOURCE_ID.into(),
        partition_index: None,
        path: "Users/A/AppData/Local/Google/Chrome/User Data/Default/History".into(),
        size: bytes.len() as u64,
        encrypted: false,
        content_identity: "input-one".into(),
        companions: Vec::new(),
        evidence_kind: "browser".into(),
        parser: "browser.history".into(),
        category: "BrowserHistory".into(),
        modified_at: None,
    };
    (bytes, candidate)
}

fn previous_artifact() -> Artifact {
    Artifact {
        id: ArtifactId("previous".into()),
        family: "BrowserHistory".into(),
        source_object_id: Some(FileEntryId("history".into())),
        title: "Previous".into(),
        summary: "Previous".into(),
        extractor_id: Some("browser.history".into()),
        extractor_version: Some("1".into()),
        confidence: Some(1.0),
        source_attribution: None,
        created_at: Utc::now(),
        attrs: BTreeMap::new(),
    }
}

fn previous_event() -> TimelineEvent {
    TimelineEvent {
        id: TimelineEventId("previous-event".into()),
        source_object_id: "history".into(),
        event_type: "WEB_VISIT".into(),
        timestamp: Utc::now(),
        title: "Previous".into(),
        description: "Previous".into(),
        parser_id: Some("browser.history".into()),
        parser_version: Some("1".into()),
        confidence: Some(1.0),
        source_attribution: None,
        attrs: BTreeMap::new(),
    }
}

fn assert_previous_outputs_unchanged(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
) {
    let artifacts = ArtifactRepo::new(connection)
        .list_analysis_outputs("history", "browser.history")
        .expect("list browser artifacts");
    assert_eq!(artifacts.len(), 1);
    assert_eq!(artifacts[0].id.0, "previous");
    let events = TimelineRepo::new(connection)
        .list_analysis_outputs("history", "browser.history")
        .expect("list browser timeline events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].id.0, "previous-event");
}

fn checkpoint_count(connection: &(impl persistence_source::SourceReadAccess + ?Sized)) -> u64 {
    persistence_source::test_fixtures::count_analysis_checkpoints(connection)
        .expect("count checkpoints")
}

fn assert_no_build_generation(source_dir: &std::path::Path) {
    let leaked = std::fs::read_dir(source_dir)
        .expect("read source directory")
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("source.fjall.build.")
        });
    assert!(!leaked, "failed streaming output left a build generation");
}
