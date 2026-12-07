use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

pub(crate) fn clear_preview_caches_for_source(
    app: &AppHandle,
    case_id: &str,
    data_source_id: &str,
) {
    let state = app.state::<AppState>();

    // Only clear caches if the imported case is currently active. Import jobs
    // for a closed case should not affect whatever case (if any) is open now.
    let active_case_id = {
        let guard = match state.active_case.lock() {
            Ok(guard) => guard,
            Err(error) => {
                tracing::error!(%error, "Failed to lock active case for cache invalidation");
                return;
            }
        };
        guard.as_ref().map(|active| active.meta.id.0.clone())
    };

    let Some(active_case_id) = active_case_id else {
        tracing::debug!("No active case; skipping cache invalidation");
        return;
    };

    if active_case_id != case_id {
        tracing::debug!(
            active_case_id = %active_case_id,
            imported_case_id = %case_id,
            "Imported case is not active; skipping cache invalidation"
        );
        return;
    }

    if let Err(error) = state
        .registry_browser
        .invalidate_source(case_id, data_source_id)
    {
        tracing::error!(%error, "Failed to refresh registry browser after import");
        return;
    }
    let drained = match state.preview_runtime.retire_source_preview_only_and_drain(
        case_id,
        data_source_id,
        Duration::from_secs(30),
    ) {
        Ok(drained) => drained,
        Err(error) => {
            tracing::error!(%error, "Failed to retire preview runtime after import");
            return;
        }
    };
    if !drained {
        tracing::error!(
            case_id = %case_id,
            data_source_id = %data_source_id,
            "Preview runtime remains retired because active reads did not drain after import"
        );
        return;
    }
    if let Err(error) = state
        .bitlocker_runtime
        .invalidate_source(case_id, data_source_id)
    {
        tracing::error!(%error, "Failed to refresh BitLocker runtime after import");
        return;
    }
    if let Err(error) = state.reactivate_preview_source(case_id, data_source_id) {
        tracing::error!(%error, "Failed to reactivate preview runtime after import");
        return;
    }
    tracing::info!(
        case_id = %case_id,
        data_source_id = %data_source_id,
        "Cleared preview caches after import"
    );
}
