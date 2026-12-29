use super::{CaseServiceError, Result};
use chrono::Utc;
use domain::{CaseId, CaseMeta};
use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::CaseWriteSession;
use source_kernel::source_db::ActiveCase;
use std::{fs, path::Path};
use uuid::Uuid;

const DIRS: &[&str] = &["evidence", "exports", "reports", "indexes", "cache", "logs"];

fn validate_case_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > infrastructure::constants::MAX_CASE_NAME_LENGTH {
        return Err(CaseServiceError::InvalidCaseDir(format!(
            "Case name must be 1-{} characters",
            infrastructure::constants::MAX_CASE_NAME_LENGTH
        )));
    }
    if name.contains("..") || name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err(CaseServiceError::InvalidCaseDir(
            "Case name contains invalid characters (path separators or traversal)".to_string(),
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_')
    {
        return Err(CaseServiceError::InvalidCaseDir(
            "Case name may only contain letters, digits, spaces, hyphens, and underscores"
                .to_string(),
        ));
    }
    let name_part = name.split(' ').next().unwrap_or("");
    if infrastructure::paths::is_windows_reserved_device_name(name_part) {
        return Err(CaseServiceError::InvalidCaseDir(format!(
            "'{}' is a reserved system name",
            name_part.to_ascii_uppercase()
        )));
    }
    Ok(())
}

pub fn create_case(root: &Path, name: &str, examiner: Option<&str>) -> Result<ActiveCase> {
    validate_case_name(name)?;
    let case_root = root.join(name);
    if case_root.exists() {
        return Err(CaseServiceError::AlreadyExists(case_root));
    }
    for dir in DIRS {
        fs::create_dir_all(case_root.join(dir))?;
    }
    let db_path = case_root.join("app.db");
    let mut conn = CaseWriteSession::create_new_case(&db_path)?;
    let now = Utc::now();
    let case = CaseMeta {
        id: CaseId(Uuid::new_v4().to_string()),
        name: name.to_string(),
        number: None,
        examiner: examiner.map(str::to_string),
        notes: None,
        created_at: now,
        updated_at: now,
    };
    conn.with_immediate_tx(|tx| {
        CaseRepo::new(tx).create(&case)?;
        AuditRepo::new(tx).log_in_transaction(
            tx,
            Some(&case.id.0),
            "system",
            &AuditAction::CaseCreate,
            Some(&case.id.0),
            &serde_json::json!({"name": name, "examiner": examiner}).to_string(),
        )
    })?;
    fs::write(
        case_root.join("case.json"),
        serde_json::to_string_pretty(&case)?,
    )?;
    source_kernel::storage::initialize_case(&case_root, &case.id.0)
        .map_err(|error| CaseServiceError::InvalidCaseDir(error.to_string()))?;
    Ok(ActiveCase::new(case, case_root, conn))
}
