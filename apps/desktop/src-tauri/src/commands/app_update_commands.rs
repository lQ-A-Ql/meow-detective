use tauri::{
    ipc::{Request, Response},
    AppHandle, Webview,
};
use transport::{proto::meow::application::update::v1 as wire, CommandError};

mod codec;

#[tauri::command(async)]
pub fn get_app_update_info(
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::GetUpdateInfoRequest>(&request);
    async move {
        let result = match decoded {
            Ok(_) => tauri::async_runtime::spawn_blocking(move || crate::app_update::info(&app))
                .await
                .map_err(CommandError::from_join_error)
                .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(codec::info(result))
    }
}

#[tauri::command(async)]
pub fn check_app_update(
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::CheckUpdateRequest>(&request);
    async move {
        let result = match decoded {
            Ok(_) => crate::app_update::check(app).await,
            Err(error) => Err(error),
        };
        Response::new(codec::info(result))
    }
}

#[tauri::command(async)]
pub fn install_app_update(
    app: AppHandle,
    webview: Webview,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        super::protobuf::decode::<wire::InstallUpdateRequest>(&request).and_then(|input| {
            if input.version.trim().is_empty() {
                return Err(CommandError::invalid_input("update version is required"));
            }
            Ok(input)
        });
    async move {
        let result = match decoded {
            Ok(input) => {
                crate::app_update::install(
                    app,
                    input.version,
                    codec::progress_channel(webview, input.channel_id),
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::installed(result))
    }
}
