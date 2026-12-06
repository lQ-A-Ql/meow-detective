use prost::Message;
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse, Response};
use transport::proto::meow::viewer::v1 as wire;

#[test]
fn viewer_rejects_json_requests() {
    let error = super::decode::<wire::ReadFileRangeRequest>(&InvokeBody::Json(
        serde_json::json!({"handleId": "handle", "offset": 0, "length": 16}),
    ))
    .unwrap_err();
    assert_eq!(error.code, "EVIDENCE_RANGE_INVALID");
}

#[test]
fn viewer_rejects_malformed_and_oversized_binary_requests() {
    for bytes in [vec![0xff], vec![0; 1024 * 1024 + 1]] {
        let error =
            super::decode::<wire::ReadFileRangeRequest>(&InvokeBody::Raw(bytes)).unwrap_err();
        assert_eq!(error.code, "EVIDENCE_RANGE_INVALID");
    }
}

#[test]
fn viewer_preserves_the_full_u64_offset() {
    let request = wire::ReadFileRangeRequest {
        handle_id: "handle".into(),
        offset: u64::MAX - 1,
        length: 4096,
    };
    let decoded =
        super::decode::<wire::ReadFileRangeRequest>(&InvokeBody::Raw(request.encode_to_vec()))
            .unwrap();
    assert_eq!(decoded, request);
}

#[test]
fn viewer_errors_use_a_raw_protobuf_response() {
    let response = Response::new(transport::viewer::range_response(Err(
        transport::CommandError::no_active_case(),
    )));
    let InvokeResponseBody::Raw(bytes) = response.body().unwrap() else {
        panic!("Viewer response must use Raw IPC");
    };
    let response = wire::ReadFileRangeResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::read_file_range_response::Result::Error(error)) = response.result else {
        panic!("Viewer response must contain its business error");
    };
    assert_eq!(error.code, "NO_ACTIVE_CASE");
}
