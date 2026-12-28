use std::{path::PathBuf, time::Duration};

use app_services::cases as case_service;
use tauri::AppHandle;
use transport::CommandError;

use super::{
    lifecycle_support::{initialize_and_remember, rollback_created_case},
    transition::begin_active_case_transition,
};
use crate::{events::event_bridge, state::AppState};

pub(crate) async fn execute(
    app_state: AppState,
    app: AppHandle,
    root: PathBuf,
    name: String,
    examiner: Option<String>,
) -> Result<domain::CaseMeta, CommandError> {
    let lifecycle =
        super::admission::begin(&app_state, super::admission::Retirement::Active).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lifecycle = lifecycle;
        let active = case_service::create_case(&root, &name, examiner.as_deref())
            .map_err(CommandError::from_typed_service_error)?;
        activate_created_case(app_state, app, active)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

fn activate_created_case(
    app_state: AppState,
    app: AppHandle,
    active: case_service::ActiveCase,
) -> Result<domain::CaseMeta, CommandError> {
    let active_case_root = active.case_root.clone();
    let meta = active.meta.clone();
    let transition = match begin_active_case_transition(&app_state, active, Duration::from_secs(5))
    {
        Ok(transition) => transition,
        Err(error) => {
            rollback_created_case(active_case_root);
            return Err(error);
        }
    };
    if let Err(error) = initialize_and_remember(&app_state, &active_case_root, &meta) {
        transition.rollback(&app_state, Duration::from_secs(5));
        rollback_created_case(active_case_root);
        return Err(error);
    }
    transition.commit();
    event_bridge::emit_case_opened(&app, &meta.id.0, &meta.name);
    Ok(meta)
}
