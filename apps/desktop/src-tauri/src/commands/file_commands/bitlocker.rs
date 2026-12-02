use app_services::bitlocker_service;
use domain::{CaseId, DataSourceId};
use tauri::State;
use transport::{dto::BitLockerCatalogImportDto, dto::BitLockerVolumeStatusDto, CommandError};
use volume_bitlocker::Passphrase;

use crate::state::AppState;

use super::support::{run_active_case_command, run_read_case_command};

mod dictionary;
mod memory;
mod persistence;

pub use dictionary::{
    cancel_bitlocker_dictionary_attack, get_bitlocker_dictionary_attack_status,
    start_bitlocker_dictionary_attack,
};
pub use memory::unlock_bitlocker_with_memory_image;
pub use persistence::{forget_persisted_bitlocker_key, restore_persisted_bitlocker_key};

#[tauri::command]
pub async fn inspect_bitlocker_volume(
    state: State<'_, AppState>,
    data_source_id: String,
    partition_index: u32,
) -> Result<BitLockerVolumeStatusDto, CommandError> {
    let app_state = state.inner().clone();
    let preview_runtime = app_state.preview_runtime.clone();
    let runtime = app_state.bitlocker_runtime.clone();
    let key_store = app_state.bitlocker_key_store.clone();
    run_read_case_command(app_state, move |connection, active| {
        let runtimes = bitlocker_service::BitLockerRuntimeContext::new(
            &preview_runtime,
            &runtime,
            key_store.as_ref(),
        );
        bitlocker_service::inspect_bitlocker_volume(
            connection,
            &active.case_root,
            &CaseId(active.case_id.clone()),
            &DataSourceId(data_source_id),
            partition_index,
            runtimes,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}

#[tauri::command]
pub async fn unlock_bitlocker_with_password(
    state: State<'_, AppState>,
    data_source_id: String,
    partition_index: u32,
    credential: String,
) -> Result<BitLockerVolumeStatusDto, CommandError> {
    let credential = required_credential(credential)?;
    let app_state = state.inner().clone();
    let preview_runtime = app_state.preview_runtime.clone();
    let runtime = app_state.bitlocker_runtime.clone();
    let key_store = app_state.bitlocker_key_store.clone();
    run_active_case_command(app_state, move |connection, active| {
        let runtimes = bitlocker_service::BitLockerRuntimeContext::new(
            &preview_runtime,
            &runtime,
            key_store.as_ref(),
        );
        bitlocker_service::unlock_bitlocker_with_password(
            connection,
            &active.case_root,
            &CaseId(active.case_id.clone()),
            &DataSourceId(data_source_id),
            partition_index,
            credential,
            runtimes,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}

#[tauri::command]
pub async fn unlock_bitlocker_with_recovery_password(
    state: State<'_, AppState>,
    data_source_id: String,
    partition_index: u32,
    credential: String,
) -> Result<BitLockerVolumeStatusDto, CommandError> {
    let credential = required_credential(credential)?;
    let app_state = state.inner().clone();
    let preview_runtime = app_state.preview_runtime.clone();
    let runtime = app_state.bitlocker_runtime.clone();
    let key_store = app_state.bitlocker_key_store.clone();
    run_active_case_command(app_state, move |connection, active| {
        let runtimes = bitlocker_service::BitLockerRuntimeContext::new(
            &preview_runtime,
            &runtime,
            key_store.as_ref(),
        );
        bitlocker_service::unlock_bitlocker_with_recovery_password(
            connection,
            &active.case_root,
            &CaseId(active.case_id.clone()),
            &DataSourceId(data_source_id),
            partition_index,
            credential,
            runtimes,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}

#[tauri::command]
pub async fn import_unlocked_bitlocker_catalog(
    state: State<'_, AppState>,
    data_source_id: String,
    partition_index: u32,
) -> Result<BitLockerCatalogImportDto, CommandError> {
    let app_state = state.inner().clone();
    let preview_runtime = app_state.preview_runtime.clone();
    let bitlocker_runtime = app_state.bitlocker_runtime.clone();
    let key_store = app_state.bitlocker_key_store.clone();
    let capabilities = app_state.structure_run_capabilities.clone();
    let tasks = app_state.task_manager.clone();
    let scheduling_tasks = tasks.clone();
    let scheduled = run_active_case_command(app_state, move |connection, active| {
        let runtimes = bitlocker_service::BitLockerRuntimeContext::new(
            &preview_runtime,
            &bitlocker_runtime,
            key_store.as_ref(),
        );
        app_services::structure_unlocked_import_service::schedule_unlocked_catalog(
            app_services::structure_unlocked_import_service::UnlockedCatalogImport {
                connection,
                root: &active.case_root,
                case_id: &CaseId(active.case_id.clone()),
                source_id: &DataSourceId(data_source_id),
                partition_index,
                readers: runtimes,
                capabilities,
                tasks: &scheduling_tasks,
            },
        )
    })
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        app_services::structure_unlocked_import_service::finish_unlocked_catalog(scheduled, &tasks)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[tauri::command]
pub async fn lock_bitlocker_volume(
    state: State<'_, AppState>,
    data_source_id: String,
    partition_index: u32,
) -> Result<BitLockerVolumeStatusDto, CommandError> {
    let app_state = state.inner().clone();
    let preview_runtime = app_state.preview_runtime.clone();
    let bitlocker_runtime = app_state.bitlocker_runtime.clone();
    let key_store = app_state.bitlocker_key_store.clone();
    run_active_case_command(app_state, move |connection, active| {
        let runtimes = bitlocker_service::BitLockerRuntimeContext::new(
            &preview_runtime,
            &bitlocker_runtime,
            key_store.as_ref(),
        );
        bitlocker_service::lock_bitlocker_volume(
            connection,
            &active.case_root,
            &CaseId(active.case_id.clone()),
            &DataSourceId(data_source_id),
            partition_index,
            runtimes,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}

fn required_credential(value: String) -> Result<Passphrase, CommandError> {
    let credential = Passphrase::new(value);
    if credential.is_empty() {
        return Err(CommandError::invalid_input(
            "A BitLocker credential is required",
        ));
    }
    Ok(credential)
}
