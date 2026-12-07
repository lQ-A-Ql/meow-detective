use std::{path::Path, path::PathBuf};

use app_services::case_service;
use transport::CommandError;

use super::recent::remember_recent_case;
use crate::state::AppState;

pub(super) fn initialize_and_remember(
    state: &AppState,
    case_root: &Path,
    meta: &domain::CaseMeta,
) -> Result<(), CommandError> {
    state
        .init_db_pragmas()
        .map_err(CommandError::from_service_error)?;
    remember_recent_case(case_root, meta)
}

pub(super) async fn rollback_created_case(case_root: PathBuf) {
    let cleanup_root = case_root.clone();
    let cleanup =
        tauri::async_runtime::spawn_blocking(move || case_service::delete_case(&cleanup_root))
            .await;
    match cleanup {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::error!(
            case_root = %case_root.display(),
            %error,
            "Failed to roll back case creation"
        ),
        Err(error) => tracing::error!(
            case_root = %case_root.display(),
            %error,
            "Case creation rollback worker failed"
        ),
    }
}
