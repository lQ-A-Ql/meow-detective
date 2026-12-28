use super::*;

use domain::{evidence_lineage::ReceiptRef, structure::RunState, DataSourceId};
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::repositories::StructureReceiptRepo;
use structure_runtime::intake::submit_structure_processing;
use structure_runtime::intake::NativeProcessingSelection;
use structure_runtime::intake::StructureProcessingRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::runs::StructureRunServiceError;

#[cfg(windows)]
#[path = "../../support/plugin_fixture_util.rs"]
mod plugin_fixture_util;
#[cfg(windows)]
#[path = "../../support/report_plugin_case.rs"]
mod report_plugin_case;

fn context<'a>(
    active: &'a source_kernel::source_db::ActiveCase,
    connection: &'a (impl persistence_sqlite::CaseReadAccess + ?Sized),
    request: &'a ExportReportRequest,
    cancel: &'a AtomicBool,
) -> ReportReadContext<'a> {
    ReportReadContext {
        connection: connection.read(),
        case: &active.meta,
        case_root: &active.case_root,
        request,
        cancel,
    }
}

fn process(
    active: &source_kernel::source_db::ActiveCase,
    connection: &mut persistence_sqlite::CaseWriteSession,
    source: &DataSourceId,
    selection: NativeProcessingSelection,
) -> Result<RunState, StructureRunServiceError> {
    let (revision, content) =
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
            .current(&active.meta.id.0, &source.0)
            .unwrap();
    let capture =
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    let job = JobRepo::new(&*connection)
        .create(&active.meta.id.0, "Report analysis confirmation")
        .unwrap();
    let created = submit_structure_processing(StructureProcessingRequest {
        connection,
        case_root: &active.case_root,
        capture: &capture,
        job_id: &job,
        request_key: &job.0,
        selection,
        max_analysis_workers: Some(1),
    })
    .unwrap();
    execute_structure_run(StructureRunExecution {
        connection,
        case_root: &active.case_root,
        active_case_id: &active.meta.id,
        owner: &created.run.registration.owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
    })
}

fn stage_unconfirmed_generation(
    active: &source_kernel::source_db::ActiveCase,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &DataSourceId,
) {
    let mut source_connection = persistence_source::control::open_registered_source_db(
        connection,
        &active.case_root,
        source,
    )
    .unwrap();
    let mut staged = analysis_core::analysis_service::stage_source_generation(
        &source_connection,
        &source.0,
        &AtomicBool::new(false),
    )
    .unwrap();
    let publication = source_connection
        .with_immediate_tx(|transaction| staged.bind(transaction))
        .unwrap();
    drop(publication);
    staged.commit();
}

#[test]
fn capability_source_revision_change_withdraws_an_old_receipt() {
    let (_root, active) = imported_case();
    let connection = active.write_session().unwrap();
    let matrix = || {
        crate::capability_service::derive_capability_matrix(
            &*connection,
            &active.case_root,
            &active.meta.id,
        )
        .unwrap()
    };
    let before = matrix()
        .sources
        .into_iter()
        .find(|row| row.capability == domain::capability::CapabilityKind::Artifacts)
        .unwrap();
    assert!(before.result_receipt.is_some(), "{before:?}");
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection);
    let (previous, mut content) = revisions
        .current(&active.meta.id.0, &before.data_source_id)
        .unwrap();
    content.acquisition_id = domain::structure::AcquisitionId("next-acquisition".into());
    assert_ne!(
        revisions
            .bind(&active.meta.id.0, &before.data_source_id, &content, true)
            .unwrap(),
        previous
    );

    let after = matrix()
        .sources
        .into_iter()
        .find(|row| {
            row.capability == before.capability && row.data_source_id == before.data_source_id
        })
        .unwrap();
    assert_eq!(after.state, domain::capability::CapabilityState::Stale);
    assert!(after.result_receipt.is_none());
    assert!(after.result_sha256.is_none());
    assert!(after.progress.is_none());
}

#[test]
fn default_and_explicit_report_inputs_share_the_confirmed_receipt_and_generation() {
    let (_root, active) = imported_case();
    let connection = active.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let first =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    let source = &first.sources[0];
    let row = SourceCapabilityRepo::new(&*connection)
        .get(&active.meta.id.0, &source.data_source_id, "artifacts")
        .unwrap()
        .unwrap();
    assert_eq!(
        row.result_receipt_id.as_deref(),
        Some(source.analysis_receipt.id())
    );
    assert_eq!(
        row.result_generation_name.as_deref(),
        Some(source.generation.as_str())
    );
    assert_eq!(
        row.result_sha256.as_deref(),
        Some(source.result_sha256.as_str())
    );
    selected.analysis_receipts = vec![source.analysis_receipt.clone()];
    let explicit =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    assert_eq!(
        explicit.sources[0].analysis_receipt,
        source.analysis_receipt
    );
    assert_eq!(explicit.sources[0].generation, source.generation);
    assert_eq!(explicit.sources[0].summary, source.summary);
    let matrix = crate::capability_service::derive_capability_matrix(
        &*connection,
        &active.case_root,
        &active.meta.id,
    )
    .unwrap();
    let capability = matrix
        .sources
        .iter()
        .find(|row| {
            row.data_source_id == source.data_source_id
                && row.capability == domain::capability::CapabilityKind::Artifacts
        })
        .unwrap();
    assert_eq!(
        capability.result_receipt.as_ref(),
        Some(&source.analysis_receipt)
    );
    assert_eq!(
        capability.result_sha256.as_deref(),
        Some(source.result_sha256.as_str())
    );
}

#[test]
#[cfg(windows)]
fn confirmed_plugin_increment_keeps_native_summary_for_default_and_explicit_reports() {
    let (_root, active) = report_plugin_case::imported_case();
    let connection = active.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let before =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    assert_eq!(before.sources[0].summary.operating_system.record_count, 6);
    let source = DataSourceId(before.sources[0].data_source_id.clone());
    let initial_result = persistence_source::analysis_results::read_analysis_result(
        &active.case_root,
        before.sources[0]
            .analysis_receipt
            .generation()
            .source_revision(),
        before.sources[0].analysis_receipt.id(),
    )
    .unwrap();
    let initial: structure_runtime::runs::NativeProcessingResult =
        serde_json::from_value(initial_result.output).unwrap();
    let (revision, content) =
        persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection)
            .current(&active.meta.id.0, &source.0)
            .unwrap();
    let capture =
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    let plugins = plugin_fixture_util::stage_plugins(&["good"]);
    let report = analysis_plugins::plugin_loader::load_plugins_from_dirs_reporting(&[plugins
        .path()
        .to_owned()]);
    assert_eq!(report.plugins.len(), 1);
    assert!(report.rejections.is_empty());
    let capabilities = crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary()
        .with_plugins(report);
    let tasks = source_kernel::task_runtime::TaskManager::new();
    drop(connection);
    let run = crate::analysis::AnalysisService::new()
        .start(
            &active,
            domain::analysis_query::requests::PluginRunRequest {
                capture: capture.clone(),
                client_request_key: "report-confirmed-plugin-increment".into(),
            },
            &tasks,
            Arc::new(capabilities),
        )
        .unwrap();
    let connection = active.write_session().unwrap();
    let record = persistence_sqlite::repositories::StructureRunRepo::new(&*connection)
        .get(&domain::structure::RunKey {
            case_id: run.case_id,
            run_id: run.run_id,
        })
        .unwrap()
        .unwrap();
    drop(connection);
    tasks
        .wait_task(
            record.registration.job_id.as_deref().unwrap(),
            std::time::Duration::from_secs(30),
        )
        .unwrap()
        .unwrap();
    let mut connection = active.write_session().unwrap();
    let row = SourceCapabilityRepo::new(&*connection)
        .get(&active.meta.id.0, &source.0, "artifacts")
        .unwrap()
        .unwrap();
    let receipt_id = row.result_receipt_id.as_deref().unwrap();
    let stored = persistence_source::analysis_results::read_analysis_result(
        &active.case_root,
        &capture.source,
        receipt_id,
    )
    .unwrap();
    let result: structure_runtime::runs::NativeProcessingResult =
        serde_json::from_value(stored.output).unwrap();
    assert_eq!(
        result.kind,
        structure_runtime::runs::NativeProcessingKind::Plugins
    );
    assert_eq!(result.counts.scanned_inputs, 1);
    assert_eq!(
        result.counts.artifact_records,
        initial.counts.artifact_records + 1
    );
    assert_eq!(
        result.manifest.baseline.as_ref().unwrap().receipt_id,
        before.sources[0].analysis_receipt.id()
    );
    let current =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    assert_eq!(current.sources[0].analysis_receipt.id(), receipt_id);
    assert_eq!(current.sources[0].summary, before.sources[0].summary);
    assert_ne!(current.sources[0].generation, before.sources[0].generation);
    assert_eq!(
        current.sources[0].result_sha256,
        stored.reference.output_sha256
    );
    assert_eq!(
        export_report_for_case(ReportExportContext {
            connection: &mut connection,
            case: &active.meta,
            case_root: &active.case_root,
            request: &selected,
            cancel: &cancel
        })
        .unwrap()
        .status,
        ReportStatusDto::Completed
    );
    selected.analysis_receipts = vec![current.sources[0].analysis_receipt.clone()];
    let explicit =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    assert_eq!(
        explicit.sources[0].analysis_receipt,
        current.sources[0].analysis_receipt
    );
    assert_eq!(
        explicit.sources[0].generation,
        current.sources[0].generation
    );
    assert_eq!(explicit.sources[0].summary, current.sources[0].summary);
    assert_eq!(
        export_report_for_case(ReportExportContext {
            connection: &mut connection,
            case: &active.meta,
            case_root: &active.case_root,
            request: &selected,
            cancel: &cancel
        })
        .unwrap()
        .status,
        ReportStatusDto::Completed
    );
}

#[test]
fn confirmed_artifact_pages_use_published_metadata_without_reading_analysis_payloads() {
    let (_root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let source_id = DataSourceRepo::new(&*connection)
        .find_by_case(&active.meta.id)
        .unwrap()
        .remove(0)
        .id;
    assert_eq!(
        process(
            &active,
            &mut connection,
            &source_id,
            NativeProcessingSelection::Artifacts,
        )
        .unwrap(),
        RunState::Succeeded
    );
    let reads = fixtures::observe_view_input_reads(&mut connection).unwrap();
    let baseline = persistence_source::analysis_results::analysis_result_read_work();
    let first = crate::artifact_service::get_artifact_rows_page_with_cursor_for_case(
        &*connection,
        &active.case_root,
        &active.meta.id,
        None,
        0,
        1,
        None,
    )
    .unwrap();
    let first_reads = reads.load(std::sync::atomic::Ordering::Relaxed);
    let before_second = persistence_source::analysis_results::analysis_result_read_work();
    let second = crate::artifact_service::get_artifact_rows_page_with_cursor_for_case(
        &*connection,
        &active.case_root,
        &active.meta.id,
        None,
        0,
        500,
        first.next_cursor.as_deref(),
    )
    .unwrap();
    let second_reads = reads.load(std::sync::atomic::Ordering::Relaxed) - first_reads;
    assert!(!first.items.is_empty());
    assert!(!second.items.is_empty());
    assert!(first_reads > 0);
    assert_eq!(first_reads, second_reads);
    assert_eq!(baseline, before_second);
    assert_eq!(
        baseline,
        persistence_source::analysis_results::analysis_result_read_work()
    );
    assert!(first.items.iter().chain(&second.items).all(|row| {
        row.origin.as_ref().unwrap().publication == domain::query_page::ResultPublication::Confirmed
    }));
    let source = first.items[0]
        .evidence_ref
        .as_ref()
        .unwrap()
        .source()
        .unwrap();
    let native = crate::result_query::native_from_connection(
        &persistence_source::control::open_registered_source_db_read_only(
            &*connection,
            &active.case_root,
            &DataSourceId(source.source_id.clone()),
        )
        .unwrap(),
    )
    .unwrap();
    let revision = native.artifact_cursor_revision(&native.snapshot()).unwrap();
    let identity = crate::result_query::ResultReadIdentity::from_source(
        &*connection,
        source.clone(),
        native,
        revision,
        "artifacts",
    )
    .unwrap();
    let external = persistence_sqlite::CaseWriteSession::open_existing(&active.db_path()).unwrap();
    persistence_sqlite::test_fixtures::set_lifecycle_case_notes(
        &external,
        &active.meta.id,
        "external-query-change",
    )
    .unwrap();
    let before_refresh = reads.load(std::sync::atomic::Ordering::Relaxed);
    identity
        .require_current(&*connection, &identity.origin.storage_generation, revision)
        .unwrap();
    let after_refresh = reads.load(std::sync::atomic::Ordering::Relaxed);
    assert!(after_refresh > before_refresh);
    identity
        .require_current(&*connection, &identity.origin.storage_generation, revision)
        .unwrap();
    assert_eq!(
        reads.load(std::sync::atomic::Ordering::Relaxed),
        after_refresh
    );
    let repository = SourceCapabilityRepo::new(&*connection);
    let mut row = repository
        .get(&source.case_id, &source.source_id, "artifacts")
        .unwrap()
        .unwrap();
    row.state = "failed".into();
    repository.upsert(&row).unwrap();
    assert!(identity
        .require_current(&*connection, &identity.origin.storage_generation, revision)
        .is_err());
}

#[test]
fn timeline_generation_copy_keeps_artifacts_unconfirmed_without_reading_analysis_payloads() {
    let (_root, active) = imported_case();
    let connection = active.write_session().unwrap();
    let baseline = persistence_source::analysis_results::analysis_result_read_work();
    let page = crate::artifact_service::get_artifact_rows_page_with_cursor_for_case(
        &*connection,
        &active.case_root,
        &active.meta.id,
        None,
        0,
        500,
        None,
    )
    .unwrap();
    assert!(!page.items.is_empty());
    let source = page.items[0]
        .evidence_ref
        .as_ref()
        .unwrap()
        .source()
        .unwrap();
    let repository = SourceCapabilityRepo::new(&*connection);
    let artifacts = repository
        .get(&source.case_id, &source.source_id, "artifacts")
        .unwrap()
        .unwrap();
    let timeline = repository
        .get(&source.case_id, &source.source_id, "timeline")
        .unwrap()
        .unwrap();
    let origin = page.items[0].origin.as_ref().unwrap();
    assert_eq!(
        repository.published_record_revision(&artifacts).unwrap(),
        Some(origin.record_revision)
    );
    assert_ne!(
        artifacts.result_generation_name.as_deref(),
        Some(origin.storage_generation.as_str())
    );
    assert_eq!(
        timeline.result_generation_name.as_deref(),
        Some(origin.storage_generation.as_str())
    );
    assert!(StructureReceiptRepo::new(&*connection)
        .confirmed_snapshot(
            &source.case_id,
            artifacts.result_receipt_id.as_deref().unwrap(),
        )
        .unwrap()
        .is_some());
    assert!(page.items.iter().all(|row| {
        row.origin.as_ref().unwrap().publication
            == domain::query_page::ResultPublication::Unconfirmed
    }));
    assert_eq!(
        baseline,
        persistence_source::analysis_results::analysis_result_read_work()
    );
}

#[test]
fn unconfirmed_current_artifacts_do_not_replace_the_report_input() {
    let (_root, active) = imported_case();
    let connection = active.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    let selected = request(&active.meta, ReportFormatDto::Json);
    let before =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    let source = DataSourceId(before.sources[0].data_source_id.clone());
    stage_unconfirmed_generation(&active, &*connection, &source);
    let control = persistence_source::control::open_registered_source_db_read_only(
        &*connection,
        &active.case_root,
        &source,
    )
    .unwrap();
    let current = persistence_source::control::generation_name(&control).unwrap();
    assert_ne!(current, before.sources[0].generation);
    drop(control);
    let after =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    assert_eq!(after.sources[0].generation, before.sources[0].generation);
    assert_eq!(
        after.sources[0].analysis_receipt,
        before.sources[0].analysis_receipt
    );
    assert_eq!(after.sources[0].summary, before.sources[0].summary);
}

#[test]
fn a_failed_confirmation_cannot_publish_its_stored_analysis_result_to_reports() {
    let (_root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let before =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    let source = DataSourceId(before.sources[0].data_source_id.clone());
    let captured = fixtures::reject_analysis_confirmation(&*connection).unwrap();
    assert!(!matches!(
        process(
            &active,
            &mut connection,
            &source,
            NativeProcessingSelection::All,
        ),
        Ok(RunState::Succeeded)
    ));
    fixtures::allow_analysis_confirmation(&*connection).unwrap();
    let receipt_id = captured.lock().unwrap().clone().unwrap();
    let revision = before.sources[0]
        .analysis_receipt
        .generation()
        .source_revision();
    let stored = persistence_source::analysis_results::read_analysis_result(
        &active.case_root,
        revision,
        &receipt_id,
    )
    .unwrap();
    assert!(StructureReceiptRepo::new(&*connection)
        .confirmed_snapshot(&active.meta.id.0, &receipt_id)
        .unwrap()
        .is_none());
    selected.analysis_receipts = vec![ReceiptRef::from_snapshot(&stored.receipt).unwrap()];
    assert!(matches!(
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)),
        Err(ReportError::AnalysisUnavailable)
    ));
    selected.analysis_receipts.clear();
    let after =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    assert_eq!(
        after.sources[0].analysis_receipt,
        before.sources[0].analysis_receipt
    );
}

#[test]
fn changed_artifact_records_cannot_complete_a_formal_report() {
    let (_root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    let selected = request(&active.meta, ReportFormatDto::Json);
    let document =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    let source = &document.sources[0];
    let path = active
        .case_root
        .join("sources")
        .join(&source.data_source_id)
        .join(&source.generation);
    let runtime = persistence_source::runtime::ReadWriteStorageRuntime::open(&path).unwrap();
    let handle = runtime.source();
    let store = handle.source_store().clone();
    let records = persistence_source::store::ArtifactRecordStore::from_source_store(store);
    let mut page = records
        .list_by_source(
            &records.read_snapshot(),
            &source.data_source_id,
            None,
            persistence_source::store::ScanDirection::Forward,
            1,
        )
        .unwrap();
    let mut record = page.records.remove(0);
    record.attrs["record_change"] = serde_json::json!("changed after confirmation");
    records
        .upsert_batch_independent(&[record], persistence_source::store::PersistMode::SyncAll)
        .unwrap();
    assert!(export_report_for_case(ReportExportContext {
        connection: &mut connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &cancel
    })
    .is_err());
    let history = get_report_history(&*connection, &active.meta.id.0).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, ReportStatusDto::Failed);
    assert_eq!(
        std::fs::read_dir(active.case_root.join("reports"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn report_receipt_selection_rejects_duplicate_and_foreign_sources() {
    let (_root, active) = imported_case();
    let (_other_root, other) = imported_case();
    let connection = active.write_session().unwrap();
    let other_connection = other.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let document =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    let other_selected = request(&other.meta, ReportFormatDto::Json);
    let other_document = read_report_document_for_case(&context(
        &other,
        &*other_connection,
        &other_selected,
        &cancel,
    ))
    .unwrap();
    for receipts in [
        vec![document.sources[0].analysis_receipt.clone(); 2],
        vec![other_document.sources[0].analysis_receipt.clone()],
    ] {
        selected.analysis_receipts = receipts;
        assert!(matches!(
            read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)),
            Err(ReportError::InvalidInput(_))
        ));
    }
}

#[test]
fn generation_gc_preserves_the_confirmed_report_generation_until_replacement() {
    let (_root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let before =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    let source = DataSourceId(before.sources[0].data_source_id.clone());
    let directory = active.case_root.join("sources").join(&source.0);
    let old = directory.join(&before.sources[0].generation);
    stage_unconfirmed_generation(&active, &*connection, &source);
    persistence_source::publication::drain_analysis_generation_gc(std::time::Duration::from_secs(
        10,
    ))
    .unwrap();
    persistence_source::publication::reclaim_analysis_generations(&directory)
        .unwrap()
        .unwrap();
    assert!(old.is_dir());
    let historical = persistence_source::runtime::open_source_generation_read_only(
        &active.case_root,
        &source.0,
        &before.sources[0].generation,
    )
    .unwrap();
    assert_eq!(
        process(
            &active,
            &mut connection,
            &source,
            NativeProcessingSelection::All,
        )
        .unwrap(),
        RunState::Succeeded
    );
    assert!(!SourceCapabilityRepo::new(&*connection)
        .result_generations(&active.meta.id.0, &source.0)
        .unwrap()
        .contains(&before.sources[0].generation));
    persistence_source::publication::reclaim_analysis_generations(&directory).unwrap();
    assert!(old.is_dir());
    assert_eq!(
        historical.source_root(),
        old.canonicalize().unwrap().as_path()
    );
    drop(historical);
    persistence_source::publication::drain_analysis_generation_gc(std::time::Duration::from_secs(
        10,
    ))
    .unwrap();
    persistence_source::publication::reclaim_analysis_generations(&directory)
        .unwrap()
        .unwrap();
    assert!(!old.exists());
    selected.analysis_receipts = vec![before.sources[0].analysis_receipt.clone()];
    assert!(
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).is_err()
    );
    selected.analysis_receipts.clear();
    let current =
        read_report_document_for_case(&context(&active, &*connection, &selected, &cancel)).unwrap();
    assert_ne!(current.sources[0].generation, before.sources[0].generation);
}
