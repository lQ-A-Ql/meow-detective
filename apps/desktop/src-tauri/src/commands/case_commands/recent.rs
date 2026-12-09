use prost::Message;
use std::path::Path;
use tauri::ipc::{Request, Response};
use transport::{proto::meow::cases::v1 as wire, CommandError};

use crate::state::case_lifecycle::{
    recent_store::{read_recent_cases, save_recent_cases, RecentCase},
    transition::same_path,
};

#[tauri::command]
pub fn get_recent_cases(request: Request<'_>) -> Response {
    let result = super::super::protobuf::decode::<wire::GetRecentCasesRequest>(&request)
        .and_then(|_| read_recent_cases());
    Response::new(recent_response(result))
}

#[tauri::command]
pub fn remove_case_from_list(request: Request<'_>) -> Response {
    let result = super::super::protobuf::decode::<wire::RemoveCaseFromListRequest>(&request)
        .and_then(|request| transport::cases::case_root(request.case_root))
        .and_then(|root| {
            let mut recent = read_recent_cases()?;
            recent.retain(|item| !same_path(Path::new(&item.case_root), &root));
            save_recent_cases(&recent)
        });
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
