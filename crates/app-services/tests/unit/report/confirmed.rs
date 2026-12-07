use super::*;

use domain::{evidence_lineage::ReceiptRef, structure::RunState, DataSourceId};
use persistence_sqlite::repositories::{
    source_capability_repo::SourceCapabilityRepo, structure_receipt_repo::StructureReceiptRepo,
};
use structure_runtime::{
    structure_import_service::{
        submit_structure_processing, NativeProcessingSelection, StructureProcessingRequest,
    },
    structure_run_service::{
        execute_structure_run, StructureRunExecution, StructureRunServiceError,
    },
};

fn context<'a>(
    active: &'a source_kernel::active_case::ActiveCase,
    connection: &'a rusqlite::Connection,
    request: &'a ExportReportRequest,
    cancel: &'a AtomicBool,
) -> ReportExportContext<'a> {
    ReportExportContext {
        connection,
        case: &active.meta,
        case_root: &active.case_root,
        request,
        cancel,
    }
}

fn process(
    active: &source_kernel::active_case::ActiveCase,
    connection: &rusqlite::Connection,
    source: &DataSourceId,
    selection: NativeProcessingSelection,
) -> Result<RunState, StructureRunServiceError> {
    let job = JobRepo::new(connection)
        .create(&active.meta.id.0, "Report analysis confirmation")
        .unwrap();
    let created = submit_structure_processing(StructureProcessingRequest {
        connection,
        case_root: &active.case_root,
        case_id: &active.meta.id,
        source_id: source,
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

#[test]
fn default_and_explicit_report_inputs_share_the_confirmed_receipt_and_generation() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let first =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    let source = &first.sources[0];
    let row = SourceCapabilityRepo::new(&connection)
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
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    assert_eq!(
        explicit.sources[0].analysis_receipt,
        source.analysis_receipt
    );
    assert_eq!(explicit.sources[0].generation, source.generation);
    assert_eq!(explicit.sources[0].summary, source.summary);
    let matrix = crate::capability_service::derive_capability_matrix(
        &connection,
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
fn confirmed_artifact_pages_use_published_metadata_without_reading_analysis_payloads() {
    let (_root, active) = imported_case();
    let mut connection = active.connection().unwrap();
    let source_id = DataSourceRepo::new(&connection)
        .find_by_case(&active.meta.id)
        .unwrap()
        .remove(0)
        .id;
    assert_eq!(
        process(
            &active,
            &connection,
            &source_id,
            NativeProcessingSelection::Artifacts,
        )
        .unwrap(),
        RunState::Succeeded
    );
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = Arc::clone(&reads);
    connection
        .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                rusqlite::hooks::AuthAction::Read {
                    table_name: "structure_view_inputs",
                    ..
                }
            ) {
                observed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            rusqlite::hooks::Authorization::Allow
        }))
        .unwrap();
    let baseline = persistence_source::analysis_results::analysis_result_read_work();
    let first = crate::artifact_service::get_artifact_rows_page_with_cursor_for_case(
        &connection,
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
        &connection,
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
    let native = crate::artifact_service::result_identity::native_from_connection(
        &source_kernel::source_db::open_registered_source_db_read_only(
            &connection,
            &active.case_root,
            &DataSourceId(source.source_id.clone()),
        )
        .unwrap(),
    )
    .unwrap();
    let revision = native.artifact_cursor_revision(&native.snapshot()).unwrap();
    let identity = crate::artifact_service::result_identity::ResultReadIdentity::from_source(
        &connection,
        source.clone(),
        native,
        revision,
        "artifacts",
    )
    .unwrap();
    let external = persistence_sqlite::open_existing(&active.db_path()).unwrap();
    external
        .execute(
            "UPDATE cases SET notes='external-query-change' WHERE id=?1",
            [&active.meta.id.0],
        )
        .unwrap();
    let before_refresh = reads.load(std::sync::atomic::Ordering::Relaxed);
    identity
        .require_current(&connection, &identity.origin.storage_generation, revision)
        .unwrap();
    let after_refresh = reads.load(std::sync::atomic::Ordering::Relaxed);
    assert!(after_refresh > before_refresh);
    identity
        .require_current(&connection, &identity.origin.storage_generation, revision)
        .unwrap();
    assert_eq!(
        reads.load(std::sync::atomic::Ordering::Relaxed),
        after_refresh
    );
    let repository = SourceCapabilityRepo::new(&connection);
    let mut row = repository
        .get(&source.case_id, &source.source_id, "artifacts")
        .unwrap()
        .unwrap();
    row.state = "failed".into();
    repository.upsert(&row).unwrap();
    assert!(identity
        .require_current(&connection, &identity.origin.storage_generation, revision)
        .is_err());
}

#[test]
fn timeline_generation_copy_keeps_artifacts_unconfirmed_without_reading_analysis_payloads() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let baseline = persistence_source::analysis_results::analysis_result_read_work();
    let page = crate::artifact_service::get_artifact_rows_page_with_cursor_for_case(
        &connection,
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
    let repository = SourceCapabilityRepo::new(&connection);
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
    assert!(StructureReceiptRepo::new(&connection)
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
    let connection = active.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let selected = request(&active.meta, ReportFormatDto::Json);
    let before =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    let source = DataSourceId(before.sources[0].data_source_id.clone());
    crate::analysis_service::run_source_analysis_extraction_execution_with_cancel(
        &connection,
        &active.case_root,
        &active.meta.id,
        &source,
        &["Registry"],
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        &connection,
        &active.case_root,
        &source,
    )
    .unwrap();
    let current = persistence_source::detail::generation_name(&control).unwrap();
    assert_ne!(current, before.sources[0].generation);
    drop(control);
    let after =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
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
    let connection = active.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let before =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    let source = DataSourceId(before.sources[0].data_source_id.clone());
    let captured = Arc::new(std::sync::Mutex::new(None::<String>));
    let observed = captured.clone();
    connection
        .create_scalar_function(
            "record_unconfirmed_report_receipt",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            move |context| {
                *observed.lock().unwrap() = Some(context.get::<String>(0)?);
                Ok(0i64)
            },
        )
        .unwrap();
    connection
        .execute_batch(
            "CREATE TEMP TRIGGER reject_report_analysis_confirmation
         BEFORE INSERT ON source_capability
         WHEN NEW.capability='artifacts' AND NEW.result_receipt_id IS NOT NULL
         BEGIN
             SELECT record_unconfirmed_report_receipt(NEW.result_receipt_id);
             SELECT RAISE(ABORT, 'report analysis confirmation rejected');
         END;",
        )
        .unwrap();
    assert!(!matches!(
        process(
            &active,
            &connection,
            &source,
            NativeProcessingSelection::All,
        ),
        Ok(RunState::Succeeded)
    ));
    connection
        .execute_batch("DROP TRIGGER reject_report_analysis_confirmation")
        .unwrap();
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
    assert!(StructureReceiptRepo::new(&connection)
        .confirmed_snapshot(&active.meta.id.0, &receipt_id)
        .unwrap()
        .is_none());
    selected.analysis_receipts = vec![ReceiptRef::from_snapshot(&stored.receipt).unwrap()];
    assert!(matches!(
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)),
        Err(ReportError::AnalysisUnavailable)
    ));
    selected.analysis_receipts.clear();
    let after =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    assert_eq!(
        after.sources[0].analysis_receipt,
        before.sources[0].analysis_receipt
    );
}

#[test]
fn changed_artifact_records_cannot_complete_a_formal_report() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let selected = request(&active.meta, ReportFormatDto::Json);
    let document =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    let source = &document.sources[0];
    let path = active
        .case_root
        .join("sources")
        .join(&source.data_source_id)
        .join(&source.generation);
    let store = persistence_source::fjall::open_shared_source_store(
        &path,
        persistence_source::fjall::DatabaseConfig::default(),
    )
    .unwrap();
    let records =
        persistence_source::fjall::ArtifactRecordStore::from_source_store((*store).clone());
    let mut page = records
        .list_by_source(
            &records.read_snapshot(),
            &source.data_source_id,
            None,
            persistence_source::fjall::ScanDirection::Forward,
            1,
        )
        .unwrap();
    let mut record = page.records.remove(0);
    record.attrs["record_change"] = serde_json::json!("changed after confirmation");
    records
        .upsert_batch_independent(&[record], persistence_source::fjall::PersistMode::SyncAll)
        .unwrap();
    assert!(export_report_for_case(context(&active, &connection, &selected, &cancel)).is_err());
    let history = get_report_history(&connection, &active.meta.id.0).unwrap();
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
    let connection = active.connection().unwrap();
    let other_connection = other.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let document =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    let other_selected = request(&other.meta, ReportFormatDto::Json);
    let other_document = read_report_document_for_case(&context(
        &other,
        &other_connection,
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
            read_report_document_for_case(&context(&active, &connection, &selected, &cancel)),
            Err(ReportError::InvalidInput(_))
        ));
    }
}

#[test]
fn generation_gc_preserves_the_confirmed_report_generation_until_replacement() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    let before =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    let source = DataSourceId(before.sources[0].data_source_id.clone());
    let directory = active.case_root.join("sources").join(&source.0);
    let old = directory.join(&before.sources[0].generation);
    crate::analysis_service::run_source_analysis_extraction_execution_with_cancel(
        &connection,
        &active.case_root,
        &active.meta.id,
        &source,
        &["Registry"],
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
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
            &connection,
            &source,
            NativeProcessingSelection::All,
        )
        .unwrap(),
        RunState::Succeeded
    );
    assert!(!SourceCapabilityRepo::new(&connection)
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
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).is_err()
    );
    selected.analysis_receipts.clear();
    let current =
        read_report_document_for_case(&context(&active, &connection, &selected, &cancel)).unwrap();
    assert_ne!(current.sources[0].generation, before.sources[0].generation);
}
