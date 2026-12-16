use crate::state::AppState;
use analysis_core::registry_browser_service::{
    RegistryBrowserContext, RegistryBrowserError, RegistryBrowserRegistry,
};
use persistence_sqlite::CaseReadAccess;
use tauri::ipc::{Request, Response};
use transport::CommandError;

pub(super) fn run_proto<Q, R, T, O, E>(
    state: AppState,
    request: Request<'_>,
    decode: fn(Q) -> Result<(String, R), CommandError>,
    operation: O,
    encode: E,
) -> impl std::future::Future<Output = Response> + Send + 'static
where
    Q: prost::Message + Default + Send + 'static,
    R: Send + 'static,
    T: Send + 'static,
    O: for<'a> FnOnce(
            &RegistryBrowserRegistry,
            &RegistryBrowserContext<'a>,
            R,
        ) -> Result<T, RegistryBrowserError>
        + Send
        + 'static,
    E: FnOnce(Result<T, CommandError>) -> Vec<u8> + Send + 'static,
{
    let request = crate::commands::protobuf::decode::<Q>(&request);
    async move {
        let _lifecycle = state.wait_case_access().await;
        let worker = state.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            let _lifecycle = _lifecycle;
            let request = request?;
            let (case_id, request) = decode(request)?;
            let active = crate::state::case_access::require_active_case(&worker)?;
            if active.case_id != case_id {
                return Err(CommandError::invalid_input(
                    "registry request belongs to a different case",
                ));
            }
            let conn = crate::commands::command_support::get_case_read_connection(&worker)?;
            let context = RegistryBrowserContext {
                case_conn: conn.session().read(),
                case_root: &active.case_root,
                case_id: &active.meta.id,
                bitlocker: worker.bitlocker_runtime(),
                preview: worker.preview_runtime(),
            };
            operation(worker.registry_browser(), &context, request)
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(encode(result))
    }
}
