use super::{
    platform_compatibility::ensure_supported_data_source_platforms_for_case, CaseServiceError,
    Result,
};
use domain::{CaseId, CaseMeta};
use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::runner;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteSession;
use source_kernel::source_db::ActiveCase;
use std::{fs, path::Path};

pub fn open_case(root: &Path) -> Result<ActiveCase> {
    let started = std::time::Instant::now();
    let (case_from_json, db_path) = validate_case_workspace(root)?;
    let (stored, conn) = preflight_case_workspace(root, &db_path, &case_from_json.id)?;
    let after_preflight = started.elapsed();
    let active = ActiveCase::new(stored, root.to_path_buf(), conn);
    // Stage timing is the factual basis for case cold-start optimization;
    // keep it at info level so it shows up in the regular log.
    tracing::info!(
        preflight_ms = after_preflight.as_millis(),
        source_migration_ms = 0,
        total_ms = started.elapsed().as_millis(),
        "case open stage timing"
    );
    active
        .with_write(|conn| {
            AuditRepo::new(conn).log_simple(
                Some(&active.meta.id.0),
                &AuditAction::CaseOpen,
                Some(&active.meta.id.0),
            )
        })
        .map_err(|error: persistence_sqlite::DbError| {
            CaseServiceError::InvalidCaseDir(format!(
                "case open audit could not be recorded: {error}"
            ))
        })?;
    Ok(active)
}

pub(super) fn open_case_for_deletion(root: &Path) -> Result<ActiveCase> {
    let (case_from_json, db_path) = validate_case_workspace(root)?;
    ensure_storage_manifest(root, &case_from_json.id)?;
    let conn = CaseWriteSession::open_existing(&db_path)?;
    let stored = load_case_record(&conn, &case_from_json.id)?;
    Ok(ActiveCase::new(stored, root.to_path_buf(), conn))
}

fn validate_case_workspace(root: &Path) -> Result<(CaseMeta, std::path::PathBuf)> {
    if !root.exists() {
        return Err(CaseServiceError::NotFound(root.to_path_buf()));
    }
    let case_json_path = root.join("case.json");
    if !case_json_path.exists() {
        return Err(CaseServiceError::InvalidCaseDir(
            "case.json not found".to_string(),
        ));
    }
    let case_json = fs::read_to_string(case_json_path)?;
    let case_from_json: CaseMeta = serde_json::from_str(&case_json)
        .map_err(|error| CaseServiceError::InvalidCaseDir(format!("Invalid case.json: {error}")))?;
    Ok((case_from_json, root.join("app.db")))
}

fn preflight_case_workspace(
    root: &Path,
    db_path: &Path,
    case_id: &CaseId,
) -> Result<(CaseMeta, CaseWriteSession)> {
    ensure_storage_manifest(root, case_id)?;
    let mut conn = CaseWriteSession::open_existing(db_path)?;
    ensure_current_schema(&conn)?;
    if !AuditRepo::new(&conn).has_required_tables()? {
        return Err(CaseServiceError::InvalidCaseDir(
            "case database is missing required audit tables (audit_log or forensic_ledger)".into(),
        ));
    }
    let stored = load_case_record(&conn, case_id)?;
    ensure_current_source_schemas(&conn, root, case_id)?;
    import_core::catalog::recover_catalog_handoffs(
        &conn,
        root,
        &case_id.0,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .map_err(|error| {
        CaseServiceError::InvalidCaseDir(format!("catalog handoff recovery failed: {error}"))
    })?;
    let recovery = crate::storage_recovery_service::scan_case_preflight(
        &mut conn, root, &case_id.0,
    )
    .map_err(|error| {
        CaseServiceError::InvalidCaseDir(format!("storage recovery scan failed: {error}"))
    })?;
    if !matches!(
        recovery.disposition,
        crate::storage_recovery_service::RecoveryDisposition::Ready
    ) {
        return Err(CaseServiceError::InvalidCaseDir(format!(
            "storage recovery required: {:?}",
            recovery.disposition
        )));
    }
    ensure_global_detail_boundary(&conn)?;
    ensure_supported_data_source_platforms_for_case(&conn, case_id)?;
    structure_runtime::runs::recover_case_runs(&mut conn, root, &case_id.0).map_err(|error| {
        CaseServiceError::InvalidCaseDir(format!("structure run recovery failed: {error}"))
    })?;
    crate::report::recover_reports_for_case(&conn, root, case_id).map_err(|error| {
        CaseServiceError::InvalidCaseDir(format!("report recovery failed: {error}"))
    })?;
    queue_retired_generation_cleanup(&conn, root, case_id)?;
    Ok((stored, conn))
}

fn queue_retired_generation_cleanup(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
) -> persistence_sqlite::DbResult<()> {
    let sources = persistence_sqlite::repositories::DataSourceRepo::new(conn);
    for source in sources.find_by_case(case_id)? {
        let Some(storage) = sources.find_storage(&source.id)? else {
            continue;
        };
        if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
            continue;
        }
        let current =
            persistence_source::control::current_source_generation_root(root, &source.id)?;
        let directory = current.parent().ok_or_else(|| {
            persistence_sqlite::DbError::System("source generation has no directory".into())
        })?;
        if persistence_source::publication::has_pending_analysis_gc(directory)? {
            persistence_source::publication::request_analysis_generation_gc(directory)?;
        }
    }
    Ok(())
}

fn ensure_storage_manifest(root: &Path, case_id: &CaseId) -> Result<()> {
    source_kernel::storage::validate_case(root, &case_id.0)
        .map(|_| ())
        .map_err(|error| CaseServiceError::UnsupportedStorageFormat(error.to_string()))
}

fn ensure_global_detail_boundary(conn: &(impl CaseReadAccess + ?Sized)) -> Result<()> {
    if conn.has_legacy_detail_tables()? {
        return Err(CaseServiceError::InvalidCaseDir(
            "case database contains forbidden global detail tables; re-import is required"
                .to_owned(),
        ));
    }
    Ok(())
}

fn ensure_current_source_schemas(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
) -> Result<()> {
    let repo = persistence_sqlite::repositories::DataSourceRepo::new(conn);
    for source in repo.find_by_case(case_id)? {
        let Some(storage) = repo.find_storage(&source.id)? else {
            return Err(CaseServiceError::InvalidCaseDir(format!(
                "data source '{}' is missing storage metadata; re-import is required",
                source.id.0
            )));
        };
        if !matches!(
            storage.import_state.trim().to_ascii_lowercase().as_str(),
            "ready" | "ready_metadata"
        ) {
            continue;
        }
        persistence_source::control::verify_registered_source_schema_current(
            conn, root, &source.id, &storage,
        )
        .map_err(|error| CaseServiceError::InvalidCaseDir(error.to_string()))?;
    }
    Ok(())
}

fn ensure_current_schema(conn: &(impl CaseReadAccess + ?Sized)) -> Result<()> {
    let current = conn.current_schema_version()?;
    if current.as_deref() != Some(runner::latest_version()) {
        return Err(CaseServiceError::InvalidCaseDir(format!(
            "Case schema is incompatible with this development version (found {}, expected {}); re-import is required",
            current.as_deref().unwrap_or("unversioned"),
            runner::latest_version()
        )));
    }
    Ok(())
}

fn load_case_record(conn: &(impl CaseReadAccess + ?Sized), case_id: &CaseId) -> Result<CaseMeta> {
    CaseRepo::new(conn)
        .find_by_id(case_id)?
        .ok_or_else(|| CaseServiceError::InvalidCaseDir("Case not in database".to_string()))
}
