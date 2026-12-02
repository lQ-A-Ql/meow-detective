use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Duration};

use super::*;
use domain::structure::{
    AcquisitionId, ReadPriority, RunOwner, RunState, SourceCaptureRef, SourceRevisionContent,
    StructureGoal, StructureInputRef, StructureResourcePolicy, StructureSubmission,
    VersionSelection,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    structure_run_repo::StructureRunRepo,
};
use transport::dto::{
    StructureRunEventPayloadDto, StructureRunPageRequestDto, StructureRunRequestDto,
    StructureRunStateDto,
};

struct Fixture {
    state: AppState,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target/test-workspaces/structure-run-query-commands");
        std::fs::create_dir_all(&parent).unwrap();
        let directory = tempfile::tempdir_in(parent).unwrap();
        let active =
            app_services::case_service::create_case(directory.path(), "Run query", None).unwrap();
        let state = AppState::default();
        *state.active_case.lock().unwrap() = Some(active);
        Self {
            state,
            _directory: directory,
        }
    }

    fn queued_run(&self) -> RunOwner {
        let bytes = b"desktop query source registration";
        let source_path = self._directory.path().join("query-source.raw");
        std::fs::write(&source_path, bytes).unwrap();
        let active = self.state.active_case.lock().unwrap();
        let active = active.as_ref().unwrap();
        let connection = active.connection().unwrap();
        let source_id = domain::DataSourceId("query-source".into());
        DataSourceRepo::new(&connection)
            .insert(
                &active.meta.id,
                &domain::DataSource {
                    id: source_id.clone(),
                    name: "Query source".into(),
                    kind: domain::DataSourceKind::Raw,
                    source_path,
                    imported_at: chrono::Utc::now(),
                    provenance: domain::DataSourceProvenance::unknown(),
                },
            )
            .unwrap();
        let acquisition = AcquisitionId::new("query-capture").unwrap();
        let content = std::fs::read(self._directory.path().join("query-source.raw")).unwrap();
        let revision = SourceRevisionRepo::new(&connection)
            .bind(
                &active.meta.id.0,
                &source_id.0,
                &SourceRevisionContent::captured(
                    acquisition.clone(),
                    content.len() as u64,
                    None,
                    infrastructure::hashing::sha256_bytes(&content),
                ),
                true,
            )
            .unwrap();
        let submission = StructureSubmission {
            case_id: active.meta.id.0.clone(),
            inputs: vec![StructureInputRef::Registered {
                capture: SourceCaptureRef::new(revision, acquisition).unwrap(),
            }],
            targets: vec![],
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::Inventory]),
            analysis_profiles: BTreeSet::new(),
            resource_policy: StructureResourcePolicy {
                bytes: 32 * 1024 * 1024,
                readers: 1,
                handles: 1,
                cpu: 1,
                io_domains: 1,
                priority: ReadPriority::Normal,
                deadline_unix_ms: None,
                active_work_items: 64,
                page_rows: 64,
                page_bytes: 1024 * 1024,
            },
            adapter_hints: BTreeSet::new(),
            import_options: None,
        };
        structure_runtime::structure_run_service::submit_structure_run(
            &connection,
            &active.meta.id,
            &submission,
            "desktop-query",
            None,
        )
        .unwrap()
        .run
        .registration
        .owner
    }
}

fn request() -> StructureRunRequestDto {
    StructureRunRequestDto {
        run_id: "unavailable-run".into(),
    }
}

#[tokio::test]
async fn query_requires_an_active_case() {
    let error = query(AppState::default(), |service, active| {
        service.get_run(active, &request())
    })
    .await
    .unwrap_err();
    assert_eq!(error.code, "NO_ACTIVE_CASE");
    assert_eq!(error.category, "validation");
}

#[tokio::test]
async fn query_preserves_typed_service_errors_from_the_real_case_database() {
    let fixture = Fixture::new();
    let error = query(fixture.state.clone(), |service, active| {
        service.get_run(active, &request())
    })
    .await
    .unwrap_err();
    assert_eq!(error.code, "STRUCTURE_QUERY_UNAVAILABLE");
    assert_eq!(error.category, "security");
    assert!(error.details.is_none());
    assert!(!error
        .message
        .contains(fixture._directory.path().to_str().unwrap()));
    assert!(fixture.state.case_lifecycle.try_write().is_ok());
}

#[tokio::test]
async fn app_state_clones_continue_the_same_persisted_run_event_snapshot() {
    let fixture = Fixture::new();
    let owner = fixture.queued_run();
    {
        let active = fixture.state.active_case.lock().unwrap();
        let connection = active.as_ref().unwrap().connection().unwrap();
        StructureRunRepo::new(&connection)
            .transition(&owner, RunState::Queued, RunState::Cancelled)
            .unwrap();
    }
    let first_state = fixture.state.clone();
    let second_state = fixture.state.clone();
    assert!(Arc::ptr_eq(
        &first_state.structure_run_queries,
        &second_state.structure_run_queries,
    ));
    let first_request = StructureRunPageRequestDto {
        run_id: owner.key.run_id.clone(),
        cursor: None,
        limit: 1,
        page_bytes: 64 * 1024,
    };
    let first = query(first_state, move |service, active| {
        service.list_events(active, &first_request)
    })
    .await
    .unwrap();
    assert_eq!(first.entries.len(), 1);
    assert_eq!(
        first.entries[0].event,
        StructureRunEventPayloadDto::StateChanged {
            state: StructureRunStateDto::Queued,
        },
    );
    let next_request = StructureRunPageRequestDto {
        run_id: owner.key.run_id.clone(),
        cursor: Some(first.next_cursor.unwrap()),
        limit: 1,
        page_bytes: 64 * 1024,
    };
    let second = query(second_state, move |service, active| {
        service.list_events(active, &next_request)
    })
    .await
    .unwrap();
    assert_eq!(second.entries.len(), 1);
    assert_eq!(
        second.entries[0].event,
        StructureRunEventPayloadDto::StateChanged {
            state: StructureRunStateDto::Cancelled,
        },
    );
    assert_eq!(second.entries[0].sequence, "2");
    assert_eq!(first.query_version, second.query_version);
    assert_eq!(first.event_sequence, second.event_sequence);
    assert_eq!(second.attempt_id, owner.attempt_id);
    assert!(second.next_cursor.is_none());
}

#[tokio::test]
async fn query_rejects_an_active_case_transition() {
    let fixture = Fixture::new();
    let transition = fixture.state.case_transition().await.unwrap();
    let error = query(fixture.state.clone(), |service, active| {
        service.get_run(active, &request())
    })
    .await
    .unwrap_err();
    assert_eq!(error.code, "CONFLICT");
    assert_eq!(error.category, "validation");
    drop(transition);
    let error = query(fixture.state.clone(), |service, active| {
        service.get_run(active, &request())
    })
    .await
    .unwrap_err();
    assert_eq!(error.code, "STRUCTURE_QUERY_UNAVAILABLE");
}

#[tokio::test]
async fn aborted_async_query_retains_case_access_until_its_worker_finishes() {
    let fixture = Fixture::new();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let worker_state = fixture.state.clone();
    let task = tokio::spawn(async move {
        query(worker_state, move |service, active| {
            started_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            service.get_run(active, &request())
        })
        .await
    });
    tokio::time::timeout(Duration::from_secs(5), started_rx)
        .await
        .unwrap()
        .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(fixture.state.case_lifecycle.try_write().is_err());
    release_tx.send(()).unwrap();
    let access = tokio::time::timeout(Duration::from_secs(5), fixture.state.case_lifecycle.write())
        .await
        .unwrap();
    drop(access);
}
