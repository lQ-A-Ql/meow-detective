use app_services::cases as case_service;
use app_services::search as search_service;
use domain::DataSourceId;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::LedgerRepo;
use serde_json::{json, Value};
use source_kernel::source_db::ActiveCase;
use std::{path::Path, time::Instant};

#[path = "real_sample_evidence_export.rs"]
mod evidence_export;
#[path = "real_sample_report_export.rs"]
mod report_export;

pub fn run(active: ActiveCase, source: &DataSourceId, output: &Path, original: &Value) -> Value {
    let started = Instant::now();
    let root = active.case_root.canonicalize().unwrap();
    assert!(root.starts_with(output.canonicalize().unwrap()));
    let case_id = active.meta.id.clone();
    let (extraction, extraction_ms) = timed(|| evidence_export::run(&active, source, output));
    let (reports, reports_ms) = timed(|| report_export::run(&active, source, output));
    let (_, close_ms) = timed(|| close(active));
    eprintln!("REAL_SAMPLE_LIFECYCLE reopening");
    let (reopened, reopen_ms) = timed(|| case_service::open_case(&root).unwrap());
    assert_eq!(reopened.meta.id, case_id);
    let (checks, reopen_checks_ms) = timed(|| {
        let connection = reopened.write_session().unwrap();
        super::query_checks::run(&*connection, &root, &case_id, source)
    });
    assert_eq!(checks["allRequiredPassed"], true);
    assert_eq!(
        checks["storageCountsAndRevisions"],
        original["storageCountsAndRevisions"]
    );
    let (ledger, history_ms) = timed(|| {
        let connection = reopened.write_session().unwrap();
        let history =
            app_services::investigation::get_report_history(&*connection, &case_id.0).unwrap();
        assert_eq!(history.len(), reports.as_array().unwrap().len());
        LedgerRepo::new(&*connection)
            .verify(Some(&case_id.0))
            .unwrap()
    });
    assert!(
        ledger.valid,
        "ledger verification failed: {:?}",
        ledger.first_error
    );
    eprintln!("REAL_SAMPLE_LIFECYCLE deleting_source");
    let source_start = Instant::now();
    {
        let mut connection = reopened.write_session().unwrap();
        search_service::clear_case_file_search_cache(&case_id.0).unwrap();
        source_kernel::source_runtime::invalidate_case(&case_id.0);
        app_services::evidence::clear_e01_reader_cache_for_case(&case_id.0);
        case_service::delete_data_source_in(&mut connection, &root, &source.0).unwrap();
        assert!(DataSourceRepo::new(&*connection)
            .find_by_case(&case_id)
            .unwrap()
            .iter()
            .all(|entry| entry.id != *source));
        assert!(!root.join("sources").join(&source.0).exists());
    }
    let delete_source_ms = source_start.elapsed().as_millis();
    let (_, final_close_ms) = timed(|| close(reopened));
    eprintln!("REAL_SAMPLE_LIFECYCLE deleting_case");
    let (_, delete_case_ms) = timed(|| case_service::delete_case_in(&root).unwrap());
    assert!(!root.exists());
    assert!(case_service::open_case(&root).is_err());
    json!({
        "status":"passed", "caseId":case_id.0, "sourceId":source.0,
        "extraction":extraction, "reports":reports, "reopenedQueries":checks,
        "ledgerEntries":ledger.entry_count, "ledgerHead":ledger.head_hash,
        "sourceDeleted":true, "caseDeleted":true, "elapsedMs":started.elapsed().as_millis(),
        "phaseElapsedMs": {
            "evidenceExport":extraction_ms, "reportExport":reports_ms,
            "firstClose":close_ms, "reopen":reopen_ms, "reopenedQueries":reopen_checks_ms,
            "reportHistoryAndLedger":history_ms, "deleteSource":delete_source_ms,
            "finalClose":final_close_ms, "deleteScratchCase":delete_case_ms
        }
    })
}

fn timed<T>(work: impl FnOnce() -> T) -> (T, u128) {
    let start = Instant::now();
    let value = work();
    (value, start.elapsed().as_millis())
}

pub fn select_source(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &domain::CaseId,
) -> DataSourceId {
    let registered = DataSourceRepo::new(connection)
        .find_by_case(case_id)
        .unwrap();
    let mut candidates = Vec::new();
    for source in registered {
        let control =
            persistence_source::SourceReadSession::open_registered(connection, root, &source.id)
                .unwrap();
        assert_eq!(
            persistence_source::control::source_id(&control).unwrap(),
            Some(source.id.0.clone())
        );
        let state = DataSourceRepo::new(connection)
            .find_storage(&source.id)
            .unwrap()
            .unwrap();
        assert!(matches!(
            state.import_state.as_str(),
            "ready" | "ready_metadata"
        ));
        if state.import_state == "ready" {
            let handle =
                persistence_source::runtime::open_source_read_only(root, &source.id.0).unwrap();
            let count = handle
                .catalog_file_count(&handle.snapshot(), &source.id.0)
                .unwrap();
            if count > 0 {
                candidates.push((count, source.id.0));
            }
        }
    }
    let (_, source) = candidates
        .into_iter()
        .max()
        .expect("completed import has no file catalog");
    DataSourceId(source)
}

fn close(active: ActiveCase) {
    eprintln!("REAL_SAMPLE_LIFECYCLE closing");
    let root = active.case_root.clone();
    let case_id = active.meta.id.0.clone();
    {
        let mut connection = active.write_session().unwrap();
        let drain = case_service::close_case_drain(&mut connection, &case_id, 5000).unwrap();
        assert!(drain.fully_drained);
        assert!(drain.pending_jobs.is_empty());
    }
    search_service::clear_case_file_search_cache(&case_id).unwrap();
    source_kernel::source_runtime::invalidate_case(&case_id);
    app_services::evidence::clear_e01_reader_cache_for_case(&case_id);
    evidence_access::storage_pools::clear_mapping_cache();
    drop(active);
    let closed = persistence_source::runtime::close_case_source_stores(&root).unwrap();
    assert!(closed.is_some(), "case storage still has a borrowed owner");
}
