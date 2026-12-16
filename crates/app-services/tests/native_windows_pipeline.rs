use analysis_core::analysis_service::{
    run_bound_analysis, AnalysisExtractionExecution, AnalysisRequest, AnalysisServiceError,
    AnalysisSourceReadRuntime,
};
use domain::{CaseId, DataSourceId, DataSourcePlatform, EntryType, FileEntry};
use persistence_source::repositories::{
    artifact_repo::ArtifactRepo, file_repo::FileRepo, timeline_repo::TimelineRepo,
};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;

struct NativeSource {
    connection: persistence_sqlite::CaseWriteSession,
    root: PathBuf,
    input: PathBuf,
    case: CaseId,
    source: DataSourceId,
    entry: FileEntry,
    _directory: tempfile::TempDir,
}

impl NativeSource {
    fn new() -> Self {
        let workspace =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/native-windows");
        fs::create_dir_all(&workspace).unwrap();
        let directory = tempfile::tempdir_in(workspace).unwrap();
        let evidence = directory.path().join("evidence");
        let relative = "Users/alice/AppData/Roaming/Microsoft/Windows/Recent/notepad.lnk";
        let input = evidence.join(relative);
        fs::create_dir_all(input.parent().unwrap()).unwrap();
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testdata/fixtures/public-small/windows-parsers/notepad-xp.lnk"),
            &input,
        )
        .unwrap();
        let active = app_services::case_service::create_case(
            &directory.path().join("cases"),
            "native-windows",
            None,
        )
        .unwrap();
        let mut connection =
            persistence_sqlite::CaseWriteSession::open_existing(&active.case_root.join("app.db"))
                .unwrap();
        let job = persistence_sqlite::repositories::job_repo::JobRepo::new(&connection)
            .create(&active.meta.id.0, "Native Windows catalog")
            .unwrap();
        let config = import_core::import_precheck::prepare_import_source_config_from_path(
            evidence.to_str().unwrap(),
            DataSourcePlatform::Windows,
        )
        .unwrap();
        unified_import::execute(
            &mut connection,
            &active.meta.id,
            &active.case_root,
            config,
            &job,
            unified_import::ImportSettings {
                cancel: &Arc::new(AtomicBool::new(false)),
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
                capabilities:
                    &app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary(
                    ),
            },
        )
        .unwrap();
        let source = DataSourceRepo::new(&connection)
            .find_by_case(&active.meta.id)
            .unwrap()
            .remove(0)
            .id;
        let control = persistence_source::SourceWriteSession::open_registered(
            &connection,
            &active.case_root,
            &source,
        )
        .unwrap();
        let entry = FileRepo::new(&control)
            .find_by_data_source(&source)
            .unwrap()
            .into_iter()
            .find(|entry| entry.entry_type == EntryType::File && entry.name == "notepad.lnk")
            .unwrap();
        Self {
            connection,
            root: active.case_root.clone(),
            input,
            case: active.meta.id.clone(),
            source,
            entry,
            _directory: directory,
        }
    }

    fn run(
        &mut self,
        cancelled: bool,
    ) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
        let mut prepared = bound_analysis::PreparedAnalysis::new(
            &mut self.connection,
            &self.root,
            &self.case,
            &self.source,
        )?;
        let baseline = prepared.baseline()?;
        run_bound_analysis(
            &mut prepared.input()?,
            AnalysisRequest {
                baseline: &baseline,
                categories: &["UserActivity"],
                runtime: &AnalysisSourceReadRuntime::default(),
                cancel: Arc::new(AtomicBool::new(cancelled)),
                run_id: "native-windows-link",
                browser_password: None,
            },
            |_| {},
        )
    }

    fn source_connection(&self) -> persistence_source::SourceReadSession {
        persistence_source::SourceReadSession::open_registered(
            &self.connection,
            &self.root,
            &self.source,
        )
        .unwrap()
    }

    fn artifact_ids(&self) -> Vec<String> {
        let mut ids = ArtifactRepo::new(&self.source_connection())
            .list_by_family(Some("LNK"))
            .unwrap()
            .into_iter()
            .map(|artifact| artifact.id.0)
            .collect::<Vec<_>>();
        ids.sort();
        ids
    }
}

#[test]
fn published_link_produces_attributed_artifact_and_canonical_timeline() {
    let mut source = NativeSource::new();
    let original = fs::read(&source.input).unwrap();
    let execution = source.run(false).unwrap();
    assert_eq!(execution.dto.artifact_count, 1);
    assert_eq!(execution.retryable_failure_count, 0);
    assert!(execution.dto.warnings.is_empty());
    let connection = source.source_connection();
    let artifacts = ArtifactRepo::new(&connection)
        .list_by_family(Some("LNK"))
        .unwrap();
    assert_eq!(
        artifacts[0].source_object_id.as_ref(),
        Some(&source.entry.id)
    );
    assert_eq!(
        artifacts[0].extractor_id.as_deref(),
        Some("windows.native.activity.lnk")
    );
    assert!(artifacts[0].attrs["target_path"]
        .as_str()
        .unwrap()
        .ends_with("notepad.exe"));
    let (events, catalog): (Vec<_>, Vec<_>) = TimelineRepo::new(&connection)
        .query_filtered(0, 20, None, None, None)
        .unwrap()
        .into_iter()
        .partition(|event| event.parser_id.as_deref() == Some("windows.native.activity.lnk"));
    assert_eq!(events.len(), 3);
    assert_eq!(catalog.len(), 3);
    assert!(events.iter().all(|event| {
        event.source_object_id == source.entry.id.0
            && event.parser_id.as_deref() == Some("windows.native.activity.lnk")
            && matches!(
                event.event_type.as_str(),
                "FILE_CREATED" | "FILE_MODIFIED" | "FILE_ACCESSED"
            )
    }));
    let unconfirmed = source.run(false).unwrap();
    assert_eq!(unconfirmed.dto.checkpoint_hit_count, 0);
    confirmed_analysis::artifacts(
        &mut source.connection,
        &source.root,
        &source.case,
        &source.source,
        &Arc::new(AtomicBool::new(false)),
    );
    let original_ids = source.artifact_ids();
    let repeated = source.run(false).unwrap();
    assert_eq!(repeated.dto.checkpoint_hit_count, 1);
    assert_eq!(source.artifact_ids(), original_ids);
    assert_eq!(fs::read(&source.input).unwrap(), original);
}

#[test]
fn cancelled_run_does_not_publish_native_output() {
    let mut source = NativeSource::new();
    let original_ids = source.artifact_ids();
    assert_eq!(original_ids.len(), 1);
    assert!(matches!(
        source.run(true),
        Err(AnalysisServiceError::Cancelled)
    ));
    assert_eq!(source.artifact_ids(), original_ids);
}

#[test]
#[cfg(windows)]
fn sharing_failure_preserves_output_and_successful_retry_replaces_it() {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    let mut source = NativeSource::new();
    let original = fs::read(&source.input).unwrap();
    let original_ids = source.artifact_ids();
    assert_eq!(original_ids.len(), 1);
    let locked = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&source.input)
        .unwrap();
    let failed = source.run(false).unwrap();
    assert_eq!(failed.retryable_failure_count, 1);
    assert!(!failed.dto.warnings.is_empty());
    assert_eq!(source.artifact_ids(), original_ids);
    drop(locked);
    let retried = source.run(false).unwrap();
    assert_eq!(retried.retryable_failure_count, 0);
    assert_eq!(retried.dto.scanned_count, 1);
    assert_eq!(source.artifact_ids().len(), 1);
    assert_eq!(fs::read(&source.input).unwrap(), original);
}
