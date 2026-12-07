use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::notebook::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn list_notebook_entries(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::ListEntriesRequest>(&request).and_then(|input| {
            let expected = crate::commands::command_support::require_case(&state, &input.case_id)?;
            let filters = persistence_sqlite::repositories::notebook_repo::NotebookEntryFilters {
                entry_type: input.entry_type.map(super::codec::entry_type).transpose()?,
                status: input.status.map(super::codec::status).transpose()?,
                tags: Some(input.tags),
                search: input.search,
                limit: input.limit,
                after: None,
            };
            Ok((filters, input.cursor, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((filters, cursor, expected)) => {
                super::access::read(state, expected, move |connection, case, _| {
                    app_services::notebook_service::list_entries(
                        connection,
                        case,
                        &filters,
                        cursor.as_deref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(super::codec::entries_response(result))
    }
}

#[tauri::command(async)]
pub fn get_notebook_thread(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::EntryRequest>(&request).and_then(|input| {
            let expected = crate::commands::command_support::require_case(&state, &input.case_id)?;
            Ok((input, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, expected)) => {
                super::access::read(state, expected, move |connection, case, _| {
                    app_services::notebook_service::get_thread(
                        connection,
                        case,
                        &input.entry_id,
                        input.limit,
                        input.cursor.as_deref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(super::codec::entries_response(result))
    }
}
