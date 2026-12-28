use std::{path::Path, path::PathBuf};

use app_services::cases as case_service;
use transport::CommandError;

use super::recent_store::remember_recent_case;
use crate::state::AppState;

pub(super) fn initialize_and_remember(
    state: &AppState,
    case_root: &Path,
    meta: &domain::CaseMeta,
) -> Result<(), CommandError> {
    state.init_db_pragmas()?;
    remember_recent_case(case_root, meta)
}

pub(super) fn rollback_created_case(case_root: PathBuf) {
    if let Err(error) = case_service::delete_case(&case_root) {
        tracing::error!(
            case_root = %case_root.display(),
            %error,
            "Failed to roll back case creation"
        );
    }
}
