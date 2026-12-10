#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;

#[path = "structure_import_service/acceptance.rs"]
mod acceptance;
#[path = "structure_import_service/transactions.rs"]
mod transactions;

use std::{
    cell::Cell,
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{
    structure::{DigestVerification, RunState, StructureSubmission},
    DataSourceKind, DataSourcePlatform,
};
use import_core::{
    import_analysis::ImportAnalysisMode, import_precheck::prepare_import_source_config_with_kind,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, job_repo::JobRepo, structure_run_repo::StructureRunRepo,
};
use structure_runtime::structure_import_service::{
    submit_structure_import, StructureImportRequest,
};
use structure_runtime::{
    structure_run_control_service::execute_and_publish,
    structure_run_service::StructureRunExecution,
};

use fixture::Fixture;

fn iso_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso")
}

fn flat_vmdk_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/vmdk/medium-flat.vmdk")
}

#[test]
fn unified_import_executes_native_catalog_and_preserves_all_iso_file_bytes() {
    let _subscriber =
        tracing::subscriber::set_default(tracing_subscriber::fmt().with_test_writer().finish());
    let path = iso_path();
    verify_public_image_import(&path, &path, 1);
}

#[test]
fn two_workers_share_the_source_scope_and_preserve_all_iso_file_bytes() {
    let path = iso_path();
    verify_public_image_import(&path, &path, 2);
}

#[test]
fn unified_import_auto_admits_flat_vmdk_and_preserves_all_iso_file_bytes() {
    let path = flat_vmdk_path();
    let logical_path = path.with_file_name("medium-flat.bin");
    verify_public_image_import(&path, &logical_path, 1);
}

fn verify_public_image_import(image: &Path, logical: &Path, workers: usize) {
    let fixture = Fixture::new();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import data source")
        .unwrap();
    let config = prepare_import_source_config_with_kind(
        image.to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        None,
    )
    .unwrap();
    let run = submit_structure_import(StructureImportRequest {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources: vec![config],
        evidence_set: None,
        max_import_workers: Some(workers),
        max_analysis_workers: Some(workers),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    let owner = run.run.registration.owner;
    let stored: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload).unwrap();
    let registered: (u64, u64, u64) = fixture
        .connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM data_sources),
                    (SELECT COUNT(*) FROM source_revisions),
                    (SELECT COUNT(*) FROM structure_receipt_bodies)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(registered, (0, 0, 0));
    assert_eq!(stored.import_options.as_ref().unwrap().sources.len(), 1);
    assert_eq!(
        stored.resource_policy.cpu as usize,
        source_kernel::resource_budget::default_cpu_budget()
    );
    assert_eq!(
        stored.import_options.as_ref().unwrap().max_import_workers,
        Some(workers as u32)
    );
    assert_eq!(
        stored.import_options.as_ref().unwrap().max_analysis_workers,
        Some(workers as u32)
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Cell::new(false);
    let connection =
        source_kernel::connection::open_existing_case_db(&fixture.root.path().join("app.db"))
            .unwrap();
    let capabilities = StructureRunCapabilityPort::ordinary();
    assert_eq!(
        execute_and_publish(
            StructureRunExecution {
                connection: &connection,
                case_root: fixture.root.path(),
                active_case_id: &fixture.case_id,
                owner: &owner,
                cancel: &cancel,
                capabilities: &capabilities,
            },
            None,
            || started.set(true),
        )
        .unwrap_or_else(|error| {
            let activities = StructureRunRepo::new(&fixture.connection)
                .list_activities(
                    &owner.key,
                    &owner.attempt_id,
                    persistence_sqlite::repositories::structure_run_repo::RunPageRequest::default(),
                )
                .unwrap()
                .entries
                .into_iter()
                .map(|value| {
                    (
                        value.registration.definition["work"]["operationId"].clone(),
                        value.registration.activity.state,
                    )
                })
                .collect::<Vec<_>>();
            panic!("{error:?}; persisted activities: {activities:?}");
        }),
        RunState::Succeeded,
        "activity outcomes: {:?}",
        StructureRunRepo::new(&fixture.connection)
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                persistence_sqlite::repositories::structure_run_repo::RunPageRequest::default(),
            )
            .unwrap()
            .entries
            .iter()
            .map(|entry| (
                &entry.registration.activity.state,
                &entry.registration.activity.failure
            ))
            .collect::<Vec<_>>()
    );
    assert!(started.get());
    let sources = DataSourceRepo::new(&fixture.connection)
        .find_by_case(&fixture.case_id)
        .unwrap();
    assert_eq!(sources.len(), 1);
    let source = &sources[0];
    let (revision, content) =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
            &fixture.connection,
        )
        .current(&fixture.case_id.0, &source.id.0)
        .unwrap();
    assert_eq!(content.logical_sha256_status, DigestVerification::Missing);
    assert_eq!(content.logical_sha256, None);
    assert_eq!(
        content.metadata_identity_status,
        DigestVerification::Recorded
    );
    let metadata_identity = content
        .metadata_identity
        .as_deref()
        .expect("metadata-only physical import retains its snapshot identity");
    assert!(metadata_identity.starts_with("metadata-v2:"));
    let (stored_content, _permit) =
        evidence_access::source_runtime::content::load_registered_content(
            &fixture.connection,
            fixture.root.path(),
            &revision,
        )
        .unwrap();
    assert_eq!(stored_content.metadata_identity(), metadata_identity);
    let capture =
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    acceptance::assert_public_bootstrap(&fixture, &owner, &stored, &capture);
    let result = import_core::native_catalog_service::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &cancel,
    )
    .unwrap();
    let mut namespace = result.namespace.unwrap().open(fixture.root.path()).unwrap();
    let mut cursor = None;
    let mut paths = BTreeSet::new();
    let mut entries = Vec::new();
    loop {
        let page = namespace.page(cursor.as_deref()).unwrap();
        paths.extend(page.entries.iter().map(|entry| entry.path.clone()));
        entries.extend(page.entries);
        cursor = page.next_cursor;
        if cursor.is_none() {
            assert!(page.eof_witness.is_some());
            break;
        }
    }
    for expected in [
        "README.TXT",
        "报告.TXT",
        "REPORT/SUMMARY.TXT",
        "REPORT/DATA/VALUES.BIN",
    ] {
        assert!(
            paths.iter().any(|path| path.ends_with(expected)),
            "{expected}"
        );
    }
    let run = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    let activities = StructureRunRepo::new(&fixture.connection)
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            persistence_sqlite::repositories::structure_run_repo::RunPageRequest::default(),
        )
        .unwrap();
    assert!(activities.entries.iter().all(|value| {
        value.registration.activity.state == domain::structure::ActivityState::Succeeded
    }));
    let visible = app_services::job_service::get_job_from_db(&fixture.connection, &job).unwrap();
    assert_eq!(visible.status, domain::job_query::JobStatus::Completed);
    let associated = visible.structure_run.unwrap();
    assert_eq!(associated.run_id, owner.key.run_id);
    assert_eq!(associated.attempt_id, owner.attempt_id);
    assert_eq!(associated.state, domain::structure::RunState::Succeeded);
    let sources = evidence_access::file_service::get_data_sources_for_case(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
    )
    .unwrap();
    let visible_source = sources.iter().find(|item| item.id == source.id.0).unwrap();
    assert_eq!(visible_source.structure_run.as_ref(), Some(&associated));
    assert_eq!(
        visible_source.catalog_version.as_ref(),
        Some(&result.publication.manifest.immutable_data_digest)
    );
    let wire = serde_json::to_value(visible_source).unwrap();
    assert!(wire.get("processing").is_none());
    verify_all_iso_file_bytes(&fixture, &source.id, &entries, logical);
}

fn verify_all_iso_file_bytes(
    fixture: &Fixture,
    source: &domain::DataSourceId,
    entries: &[domain::FileEntry],
    logical_path: &Path,
) {
    let logical = std::fs::read(logical_path).unwrap();
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
            &fixture.connection,
        )
        .current(&fixture.case_id.0, &source.0)
        .unwrap()
        .0;
    let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
        &fixture.connection,
        fixture.root.path(),
        &reference,
    )
    .unwrap();
    let mut reader =
        evidence_access::file_service::SourceReadSession::open_bound(fixture.root.path(), scope)
            .unwrap();
    let files = entries
        .iter()
        .filter(|entry| entry.is_file())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 4);
    // Extents and lengths are fixed by scripts/generate-image-fixtures.ps1.
    for (path, block, length) in [
        ("README.TXT", 30, 8192),
        ("报告.TXT", 34, 4096),
        ("REPORT/SUMMARY.TXT", 31, 4096),
        ("REPORT/DATA/VALUES.BIN", 32, 2048),
    ] {
        let entry = files
            .iter()
            .find(|entry| entry.path.ends_with(path))
            .unwrap();
        let actual = reader
            .with_context(|context| {
                context.read_extraction_chunk_by_id(&entry.id, 0, length as u32 + 1)
            })
            .unwrap();
        assert_eq!(
            actual,
            logical[block * 2048..block * 2048 + length],
            "{path}"
        );
        let eof = reader
            .with_context(|context| {
                context.read_extraction_chunk_by_id(&entry.id, length as u64, 1)
            })
            .unwrap();
        assert!(eof.is_empty(), "{path}");
    }
}

#[test]
fn import_job_replay_preserves_the_run_and_rejects_changed_analysis_settings() {
    let fixture = Fixture::new();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import data source")
        .unwrap();
    let config = prepare_import_source_config_with_kind(
        iso_path().to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        Some(DataSourceKind::Raw),
    )
    .unwrap();
    let submit = |mode, import_workers, analysis_workers| {
        submit_structure_import(StructureImportRequest {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            case_id: &fixture.case_id,
            job_id: &job,
            client_request_key: job.0.as_str(),
            sources: vec![config.clone()],
            evidence_set: None,
            max_import_workers: import_workers,
            max_analysis_workers: analysis_workers,
            analysis_mode: mode,
        })
    };
    let first = submit(ImportAnalysisMode::MetadataOnly, Some(1), Some(4)).unwrap();
    let replay = submit(ImportAnalysisMode::MetadataOnly, Some(1), Some(4)).unwrap();
    assert!(first.created);
    assert!(!replay.created);
    assert_eq!(first.run.registration.owner, replay.run.registration.owner);
    let stored: StructureSubmission =
        serde_json::from_value(first.run.registration.request.payload).unwrap();
    let options = stored.import_options.unwrap();
    assert_eq!(options.max_import_workers, Some(1));
    assert_eq!(options.max_analysis_workers, Some(4));
    assert_eq!(
        stored.resource_policy.cpu as usize,
        source_kernel::resource_budget::default_cpu_budget()
    );
    assert!(submit(ImportAnalysisMode::FullContent, Some(1), Some(4)).is_err());
    assert!(submit(ImportAnalysisMode::MetadataOnly, Some(2), Some(4)).is_err());
    assert!(submit(ImportAnalysisMode::MetadataOnly, Some(1), Some(3)).is_err());
    assert!(submit(ImportAnalysisMode::MetadataOnly, None, None).is_err());
}

#[test]
fn replay_import_job_reuses_the_existing_job_and_run() {
    use structure_runtime::structure_import_service::{submit_import_job, ImportJobRequest};
    let fixture = Fixture::new();
    let config = prepare_import_source_config_with_kind(
        iso_path().to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        Some(DataSourceKind::Raw),
    )
    .unwrap();
    let submit = || {
        submit_import_job(ImportJobRequest {
            connection: &fixture.connection,
            root: fixture.root.path(),
            case_id: &fixture.case_id,
            request_key: "stable-import",
            input_sha256: &"f".repeat(64),
            sources: vec![config.clone()],
            evidence_set: None,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
    };
    let first = submit().unwrap();
    let replay = submit().unwrap();
    assert!(!replay.created);
    assert_eq!(first.run.registration.owner, replay.run.registration.owner);
    let jobs = JobRepo::new(&fixture.connection).list_recent(20).unwrap();
    assert_eq!(jobs.len(), 1);
}

#[test]
fn automatic_worker_settings_remain_unspecified_in_the_persisted_submission() {
    let fixture = Fixture::new();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import with automatic workers")
        .unwrap();
    let config = prepare_import_source_config_with_kind(
        iso_path().to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        Some(DataSourceKind::Raw),
    )
    .unwrap();
    let creation = submit_structure_import(StructureImportRequest {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources: vec![config],
        evidence_set: None,
        max_import_workers: None,
        max_analysis_workers: None,
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    let payload = creation.run.registration.request.payload;
    assert!(payload["importOptions"].get("maxImportWorkers").is_none());
    assert!(payload["importOptions"].get("maxAnalysisWorkers").is_none());
    let submission: StructureSubmission = serde_json::from_value(payload).unwrap();
    let options = submission.import_options.unwrap();
    assert_eq!(options.max_import_workers, None);
    assert_eq!(options.max_analysis_workers, None);
}
