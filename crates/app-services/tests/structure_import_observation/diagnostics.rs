use super::{Fixture, RunCreation, StructureRunRepo};

pub(super) fn execution_failed(
    fixture: &Fixture,
    run: &RunCreation,
    error: structure_runtime::structure_run_service::StructureRunServiceError,
) -> ! {
    let owner = &run.run.registration.owner;
    let repository = StructureRunRepo::new(&fixture.connection);
    let persisted = repository.get(&owner.key);
    let activities = repository
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            persistence_sqlite::repositories::structure_run_repo::RunPageRequest::default(),
        )
        .map(|page| {
            page.entries
                .into_iter()
                .map(|entry| {
                    let definition = entry.registration.definition;
                    let activity = entry.registration.activity;
                    serde_json::json!({
                        "adapter": definition.pointer("/work/adapterId"),
                        "operation": definition.pointer("/work/operationId"),
                        "state": activity.state,
                        "failure": activity.failure,
                        "receipt": activity.output_receipt,
                        "capture": definition.pointer("/parameters/capture"),
                        "target": definition.pointer("/subject/selector"),
                        "requestedCoverage": definition.get("requestedCoverage"),
                        "input": definition.pointer("/parameters/input"),
                    })
                })
                .collect::<Vec<_>>()
        });
    panic!(
        "{error:?}; case: {}; persisted run: {persisted:?}; persisted activities: {activities:?}",
        fixture.root.path().display()
    );
}

#[cfg(windows)]
#[test]
fn unreadable_native_directory_persists_gap_and_keeps_independent_file() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, sync::atomic::AtomicBool};

    use domain::{structure::RunState, DataSourceKind};
    use evidence_core::{FileSystemReader, LogicalFsReader};
    use import_core::native_catalog_service::published_catalog_result;
    use persistence_sqlite::repositories::job_repo::JobRepo;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("directory-gap");
    let blocked = path.join("blocked");
    std::fs::create_dir_all(&blocked).unwrap();
    std::fs::write(path.join("readable.txt"), b"independent readable evidence").unwrap();
    std::fs::write(
        blocked.join("unavailable.txt"),
        b"inaccessible subtree evidence",
    )
    .unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(
            &fixture.case_id.0,
            "Import directory with an unreadable subtree",
        )
        .unwrap();
    let run = super::submit(
        &mut fixture,
        super::config(&path, DataSourceKind::LogicalDirectory),
        &job,
    );
    let reader = LogicalFsReader::open(&path, "directory-gap").unwrap();
    let locked = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&blocked)
        .unwrap();
    assert_eq!(reader.list_children("").unwrap().len(), 2);
    let failure = reader.list_children("blocked").unwrap_err();
    assert_eq!(failure.raw_os_error(), Some(32));
    assert_eq!(
        std::fs::read(path.join("readable.txt")).unwrap(),
        b"independent readable evidence"
    );
    let state = super::execute(&mut fixture, &run);
    drop(locked);
    assert_eq!(state, RunState::Partial);
    let domain::structure::StructureBootstrapResult::Observed { receipt } =
        super::result(&fixture, &run)
    else {
        panic!("directory import must preserve its actual native observation");
    };
    let catalog = published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &receipt.capture,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(catalog.publication.attempt_id, job.0);
    assert_eq!(catalog.counts.files, 1);
    assert_eq!(
        catalog.counts.total_bytes,
        b"independent readable evidence".len() as u64
    );
    assert_eq!(catalog.counts.warnings, 1);
    assert_eq!(catalog.counts.incomplete_diagnostics, 1);
    assert_catalog_gap(&fixture, &catalog, &failure.to_string());
    assert_saved_catalog_checkpoint(&fixture, &run, &catalog);
    structure_runtime::structure_import_service::publish_import_outcome(
        &mut fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        state,
    )
    .unwrap();
    let saved_job = JobRepo::new(&fixture.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(saved_job.status, "completed");
    assert!(saved_job.partial);
    assert!(saved_job.warning_count >= catalog.counts.warnings);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&run.run.registration.owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Partial
    );
}

#[cfg(windows)]
fn assert_catalog_gap(
    fixture: &Fixture,
    catalog: &import_core::native_catalog_service::CatalogBuildResult,
    failure: &str,
) {
    use domain::DataSourceId;
    use persistence_source::repositories::file_repo::FileRepo;

    let source_id = &catalog.capture.source.source_id;
    let native =
        persistence_source::runtime::open_source_read_only(fixture.root.path(), source_id).unwrap();
    let locator = catalog.diagnostics.as_ref().unwrap();
    assert_eq!(locator.diagnostics, 1);
    assert_eq!(locator.warnings, 1);
    let bytes = native.read_artifact(&locator.object).unwrap();
    assert_eq!(bytes.len() as u64, locator.bytes);
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["version"], 1);
    assert_eq!(document["sourceId"], source_id.as_str());
    assert_eq!(document["attemptId"], catalog.publication.attempt_id);
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["kind"], "directoryUnreadable");
    assert_eq!(diagnostics[0]["path"], "blocked");
    assert!(diagnostics[0]["message"]
        .as_str()
        .unwrap()
        .contains(failure));
    assert_eq!(
        document["warnings"],
        serde_json::json!([diagnostics[0]["message"]])
    );
    let source = DataSourceId(source_id.clone());
    let control = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &source,
    )
    .unwrap();
    let files = FileRepo::new(&control);
    let readable = files
        .find_by_partition_and_path(&source, 0, "readable.txt")
        .unwrap()
        .unwrap();
    assert_eq!(readable.path, "readable.txt");
    assert_eq!(
        readable.size,
        Some(b"independent readable evidence".len() as u64)
    );
    assert!(files
        .find_by_partition_and_path(&source, 0, "blocked/unavailable.txt")
        .unwrap()
        .is_none());
}

#[cfg(windows)]
fn assert_saved_catalog_checkpoint(
    fixture: &Fixture,
    run: &RunCreation,
    catalog: &import_core::native_catalog_service::CatalogBuildResult,
) {
    use persistence_source::analysis_results::{
        read_analysis_result_with_scope, AnalysisResultScope,
    };
    use persistence_sqlite::repositories::{
        structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
        structure_run_repo::RunPageRequest,
    };

    let owner = &run.run.registration.owner;
    let repository = StructureRunRepo::new(&fixture.connection);
    let page = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(page.next_cursor.is_none());
    let checkpoints = page
        .entries
        .iter()
        .filter_map(|row| {
            let activity = &row.registration.activity;
            let receipt_id = activity.output_receipt.as_deref()?;
            repository
                .get_checkpoint(
                    &owner.key,
                    &owner.attempt_id,
                    &activity.work_key,
                    receipt_id,
                )
                .unwrap()
        })
        .filter(|checkpoint| checkpoint.payload["nativeKind"] == "catalog")
        .collect::<Vec<_>>();
    assert_eq!(checkpoints.len(), 1);
    let checkpoint = &checkpoints[0];
    assert_eq!(checkpoint.payload["sourceComplete"], false);
    let StoredStructureReceipt::Snapshot(receipt) = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(owner, &checkpoint.checkpoint_id)
        .unwrap()
        .unwrap()
    else {
        panic!("catalog checkpoint must reference its actual Snapshot receipt");
    };
    let scope: AnalysisResultScope =
        serde_json::from_value(checkpoint.payload["scope"].clone()).unwrap();
    let saved = read_analysis_result_with_scope(
        fixture.root.path(),
        &receipt.source_revision,
        &receipt.id,
        scope,
    )
    .unwrap();
    assert_eq!(saved.receipt, receipt);
    assert_eq!(saved.output, serde_json::to_value(catalog).unwrap());
}
