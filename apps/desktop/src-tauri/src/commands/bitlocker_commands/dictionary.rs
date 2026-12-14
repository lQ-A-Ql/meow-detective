use std::path::PathBuf;
use std::sync::{atomic::AtomicBool, Arc};

use domain::bitlocker::{
    BitLockerDictionaryAttack, BitLockerDictionaryBackend, BitLockerDictionaryPhase,
    BitLockerVolumeTarget,
};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::bitlocker::v1 as wire, CommandError};

use crate::state::case_access::require_active_case;
use crate::state::{AppState, TaskScope};

mod dictionary_worker;
use dictionary_worker::{run_dictionary_attack, DictionaryJob};

#[tauri::command(async)]
pub fn start_bitlocker_dictionary_attack(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::DictionaryStartRequest>(&request)
        .and_then(|input| {
            Ok((
                BitLockerVolumeTarget {
                    source_revision: transport::bitlocker::source_revision(input.source_revision)?,
                    partition_index: input.partition_index,
                },
                transport::bitlocker::dictionary::backend(input.backend)?,
                PathBuf::from(input.dictionary_path),
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((target, backend, path)) => start(state, target, backend, path).await,
            Err(error) => Err(error),
        };
        Response::new(transport::bitlocker::dictionary::response(result))
    }
}

async fn start(
    state: AppState,
    target: BitLockerVolumeTarget,
    backend: BitLockerDictionaryBackend,
    dictionary_path: PathBuf,
) -> Result<BitLockerDictionaryAttack, CommandError> {
    let path = dictionary_path.clone();
    let (case_root, source, total_bytes) = crate::commands::command_support::run_case_read_command(
        state.clone(),
        move |connection, active| {
            let source = super::support::resolve(connection, active, &target)?;
            let total = app_services::bitlocker_service::validate_dictionary_path(&path)
                .map_err(CommandError::from_typed_service_error)?;
            Ok((active.case_root.clone(), source, total))
        },
    )
    .await?;
    let registry = state.bitlocker_dictionary_attacks();
    let queued = registry
        .admit(
            source.binding(),
            source.partition_index(),
            backend,
            total_bytes,
        )
        .ok_or_else(|| CommandError::conflict("BitLocker dictionary attack is already running"))?;
    let revision = &queued.binding.capture().source;
    let task_id = queued.task_id.clone();
    let scope = TaskScope::data_source(&revision.case_id, &revision.source_id, &task_id);
    let cancel_token = Arc::new(AtomicBool::new(false));
    let job = DictionaryJob {
        case_root,
        source,
        dictionary_path,
        backend,
        task_id: task_id.clone(),
        cancel_token: cancel_token.clone(),
    };
    let worker_state = state.clone();
    if let Err(error) =
        state
            .task_manager()
            .spawn_scoped(task_id.clone(), scope, cancel_token, move || {
                run_dictionary_attack(worker_state, job)
            })
    {
        registry.finish(
            &task_id,
            BitLockerDictionaryPhase::Failed,
            None,
            Some("BITLOCKER_DICTIONARY_TASK_START_FAILED".into()),
        );
        return Err(CommandError::internal(format!(
            "BitLocker dictionary task registration failed: {error}"
        )));
    }
    if registry.registered(&task_id) {
        state.task_manager().cancel(&task_id);
    }
    Ok(queued)
}

fn task_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<(String, domain::structure::SourceRevisionRef), CommandError> {
    let input = crate::commands::protobuf::decode::<wire::DictionaryTaskRequest>(request)?;
    let revision = transport::bitlocker::source_revision(input.source_revision)?;
    if revision.case_id != require_active_case(state)?.case_id || input.task_id.trim().is_empty() {
        return Err(CommandError::invalid_input(
            "dictionary task does not identify the active case",
        ));
    }
    Ok((input.task_id, revision))
}

#[tauri::command]
pub fn get_bitlocker_dictionary_attack_status(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> Response {
    let result = super::support::volume_request(&request).and_then(|target| {
        if target.source_revision.case_id != require_active_case(state.inner())?.case_id {
            return Err(CommandError::invalid_input(
                "sourceRevision belongs to a different case",
            ));
        }
        Ok(state.bitlocker_dictionary_attacks().reconcile_volume(
            &target.source_revision,
            target.partition_index,
            |task| state.task_manager().is_running(task),
        ))
    });
    Response::new(transport::bitlocker::dictionary::optional_response(result))
}

#[tauri::command]
pub fn cancel_bitlocker_dictionary_attack(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> Response {
    let result = task_request(state.inner(), &request).map(|(task_id, revision)| {
        if !state
            .bitlocker_dictionary_attacks()
            .request_cancel(&task_id, &revision)
        {
            return false;
        }
        state.task_manager().cancel(&task_id);
        true
    });
    Response::new(transport::bitlocker::dictionary::cancel_response(result))
}
