use std::{path::PathBuf, time::Duration};

use app_services::case_service;
use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::cases::v1 as wire, CommandError};

use super::{
    lifecycle_support::{initialize_and_remember, rollback_created_case},
    transition::begin_active_case_transition,
};
use crate::{events::event_bridge, state::AppState};

#[tauri::command(async)]
pub fn create_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input =
        super::super::protobuf::decode::<wire::CreateCaseRequest>(&request).and_then(|input| {
            Ok((
                transport::cases::case_root(input.case_root)?,
                transport::cases::case_name(input.name)?,
                input.examiner,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((root, name, examiner)) => execute(state, app, root, name, examiner).await,
            Err(error) => Err(error),
        };
        Response::new(transport::cases::create_response(result))
    }
}

async fn execute(
    app_state: AppState,
    app: AppHandle,
    root: PathBuf,
    name: String,
    examiner: Option<String>,
) -> Result<domain::CaseMeta, CommandError> {
    let _lifecycle = app_state.case_transition().await?;
    let active = tauri::async_runtime::spawn_blocking(move || {
        case_service::create_case(&root, &name, examiner.as_deref())
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)??;
    let active_case_root = active.case_root.clone();
    let meta = active.meta.clone();
    let transition = match begin_active_case_transition(&app_state, active, Duration::from_secs(5))
    {
        Ok(transition) => transition,
        Err(error) => {
            rollback_created_case(active_case_root).await;
            return Err(error);
        }
    };
    if let Err(error) = initialize_and_remember(&app_state, &active_case_root, &meta) {
        transition.rollback(&app_state, Duration::from_secs(5));
        rollback_created_case(active_case_root).await;
        return Err(error);
    }
    transition.commit();
    event_bridge::emit_case_opened(&app, &meta.id.0, &meta.name);
    Ok(meta)
}
