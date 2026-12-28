use prost::Message;
use std::path::Path;
use tauri::ipc::{Request, Response};
use tauri::State;
use transport::{proto::meow::cases::v1 as wire, CommandError};

use crate::state::case_lifecycle::recent_store;
use crate::state::read_recent_cases;
use crate::state::same_path;
use crate::state::save_recent_cases;
use crate::state::{AppState, RecentCase};

#[tauri::command(async)]
pub fn get_recent_cases(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::super::protobuf::decode::<wire::GetRecentCasesRequest>(&request);
    let state = state.inner().clone();
    async move {
        let result =
            recent_store::run(state, move || input.and_then(|_| read_recent_cases())).await;
        Response::new(recent_response(result))
    }
}

#[tauri::command(async)]
pub fn remove_case_from_list(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::super::protobuf::decode::<wire::RemoveCaseFromListRequest>(&request)
        .and_then(|request| transport::cases::case_root(request.case_root));
    let state = state.inner().clone();
    async move {
        let result = recent_store::run(state, move || {
            let root = input?;
            let mut recent = read_recent_cases()?;
            recent.retain(|item| !same_path(Path::new(&item.case_root), &root));
            save_recent_cases(&recent)
        })
        .await;
        remove_response(result)
    }
}

fn remove_response(result: Result<(), CommandError>) -> Response {
    use wire::remove_case_from_list_response::Result;
    Response::new(
        wire::RemoveCaseFromListResponse {
            result: Some(match result {
                Ok(()) => Result::Value(wire::OperationCompleted {}),
                Err(error) => Result::Error(transport::rpc::error(error)),
            }),
        }
        .encode_to_vec(),
    )
}

pub(super) fn recent_response(result: Result<Vec<RecentCase>, CommandError>) -> Vec<u8> {
    use wire::get_recent_cases_response::Result;
    wire::GetRecentCasesResponse {
        result: Some(match result {
            Ok(items) => Result::Value(wire::RecentCases {
                items: items
                    .into_iter()
                    .map(|item| wire::RecentCase {
                        case_root: item.case_root,
                        name: item.name,
                        opened_at: item.opened_at,
                    })
                    .collect(),
            }),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
