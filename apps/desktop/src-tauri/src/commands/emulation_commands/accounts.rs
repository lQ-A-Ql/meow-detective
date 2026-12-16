use super::support;
use crate::state::AppState;
use persistence_sqlite::CaseReadAccess;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{emulation as codec, proto::meow::emulation::v1 as wire, CommandError};

fn decode(
    state: &AppState,
    request: &Request<'_>,
) -> Result<
    (
        crate::state::case_access::ActiveCaseSnapshot,
        wire::SourcePartitionRequest,
    ),
    CommandError,
> {
    let input = crate::commands::protobuf::decode::<wire::SourcePartitionRequest>(request)?;
    if input.data_source_id.trim().is_empty() {
        return Err(CommandError::invalid_input("data source is required"));
    }
    Ok((support::case(state, &input.case_id)?, input))
}

#[tauri::command(async)]
pub fn get_emulation_bypass_accounts(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode(&state, &request);
    support::run(
        "list-windows-accounts",
        move || {
            let (active, input) = decoded?;
            let connection =
                source_kernel::connection::open_existing_case_read_only(&active.db_path())
                    .map_err(CommandError::from_typed_service_error)?;
            emulation_services::emulation_bypass::list_bypass_accounts(
                &emulation_services::emulation_bypass::BypassCaseContext {
                    case_conn: connection.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                    data_source_id: &domain::DataSourceId(input.data_source_id),
                },
                input.partition_index,
            )
            .map(|values| wire::BypassAccounts {
                items: values.into_iter().map(codec::account).collect(),
            })
            .map_err(CommandError::from_typed_service_error)
        },
        codec::accounts_response,
    )
}

#[tauri::command(async)]
pub fn get_emulation_linux_accounts(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode(&state, &request);
    support::run(
        "list-linux-accounts",
        move || {
            let (active, input) = decoded?;
            let connection =
                source_kernel::connection::open_existing_case_read_only(&active.db_path())
                    .map_err(CommandError::from_typed_service_error)?;
            emulation_services::emulation_linux_bypass::list_linux_accounts(
                &emulation_services::emulation_bypass::BypassCaseContext {
                    case_conn: connection.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                    data_source_id: &domain::DataSourceId(input.data_source_id),
                },
                input.partition_index,
            )
            .map(|values| wire::LinuxAccounts {
                items: values.into_iter().map(codec::linux_account).collect(),
            })
            .map_err(CommandError::from_typed_service_error)
        },
        codec::linux_accounts_response,
    )
}
