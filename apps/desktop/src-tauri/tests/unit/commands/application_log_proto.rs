use app_services::application_log_service::ApplicationLogService;
use infrastructure::logging::{LogConfig, LogRuntime};
use prost::Message;
use tauri::ipc::InvokeBody;
use tracing_subscriber::prelude::*;
use transport::{proto::meow::application::logs::v1 as wire, CommandError};

fn request() -> wire::ReadLogsRequest {
    wire::ReadLogsRequest {
        direction: wire::LogDirection::Latest as i32,
        cursors: Vec::new(),
        filter: Some(wire::LogFilter::default()),
        limit_per_level: 2,
    }
}

#[test]
fn application_log_binary_adapter_preserves_real_runtime_records_and_cursors() {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/protocol-logs-runtime");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let (runtime, _guard) = LogRuntime::start(LogConfig::new(directory.path().to_owned())).unwrap();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(runtime.layer()), || {
        for item in 0..5 {
            tracing::info!(item, "service log");
        }
        tracing::warn!("warning");
        tracing::error!("error");
    });
    let service = ApplicationLogService::new(runtime.clone());
    let raw = InvokeBody::Raw(request().encode_to_vec());
    let input = crate::commands::protobuf::decode_body::<wire::ReadLogsRequest>(&raw).unwrap();
    let input = super::read_request(input).unwrap();
    let bytes = super::read_response(
        service
            .read(input)
            .map_err(CommandError::from_typed_service_error),
    );
    let response = wire::ReadLogsResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::read_logs_response::Result::Value(snapshot)) = response.result else {
        panic!("the actual log runtime must return a snapshot");
    };
    assert_eq!(snapshot.session_id, runtime.session_id());
    assert_eq!(snapshot.pages.len(), 3);
    assert_eq!(
        snapshot.pages[0]
            .records
            .iter()
            .map(|record| record.sequence)
            .collect::<Vec<_>>(),
        [4, 5]
    );
    assert_eq!(snapshot.pages[1].records[0].message, "warning");
    assert_eq!(snapshot.pages[2].records[0].message, "error");
    let original = runtime.record(4).unwrap();
    assert_eq!(
        snapshot.pages[0].records[0].fields,
        original.fields.clone().into_iter().collect()
    );
    let detail = super::record_response(
        service
            .record(runtime.session_id(), 4)
            .map_err(CommandError::from_typed_service_error),
    );
    let detail = wire::GetLogResponse::decode(detail.as_slice()).unwrap();
    assert_eq!(
        detail.result,
        Some(wire::get_log_response::Result::Value(
            snapshot.pages[0].records[0].clone()
        ))
    );
    let mut filtered = request();
    filtered.filter.as_mut().unwrap().text = "absent".into();
    let filtered = super::read_request(filtered).unwrap();
    let empty = super::read_response(
        service
            .read(filtered)
            .map_err(CommandError::from_typed_service_error),
    );
    let decoded = wire::ReadLogsResponse::decode(empty.as_slice()).unwrap();
    let Some(wire::read_logs_response::Result::Value(filtered)) = decoded.result else {
        panic!("a valid filter must return a snapshot");
    };
    assert!(filtered.pages.iter().all(|page| page.records.is_empty()));
    assert!(filtered
        .pages
        .iter()
        .all(|page| !page.forward_cursor.is_empty()));
    if let Some(root) = std::env::var_os("FORENSICS_LOG_PROTO_OUTPUT") {
        let root = std::path::PathBuf::from(root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("snapshot.pb"), bytes).unwrap();
        std::fs::write(root.join("empty.pb"), empty).unwrap();
    }
}

#[test]
fn application_log_protocol_rejects_invalid_requests_and_preserves_typed_errors() {
    for input in [
        wire::ReadLogsRequest {
            direction: 0,
            ..request()
        },
        wire::ReadLogsRequest {
            direction: 999,
            ..request()
        },
        wire::ReadLogsRequest {
            filter: None,
            ..request()
        },
    ] {
        let error = super::read_request(input).err().unwrap();
        assert_eq!(error.code, "INVALID_INPUT");
        let response = super::read_response(Err(error));
        let response = wire::ReadLogsResponse::decode(response.as_slice()).unwrap();
        assert!(matches!(
            response.result,
            Some(wire::read_logs_response::Result::Error(_))
        ));
    }
    let error = CommandError::invalid_input("record expired");
    let response =
        wire::GetLogResponse::decode(super::record_response(Err(error)).as_slice()).unwrap();
    let Some(wire::get_log_response::Result::Error(error)) = response.result else {
        panic!("an unavailable record must return a protocol error");
    };
    assert_eq!(error.code, "INVALID_INPUT");
    assert_eq!(
        error.category,
        transport::proto::meow::common::v1::ErrorCategory::Validation as i32
    );
    let request = wire::GetLogRequest {
        session_id: "session".into(),
        sequence: u64::MAX,
    };
    let decoded = crate::commands::protobuf::decode_body::<wire::GetLogRequest>(&InvokeBody::Raw(
        request.encode_to_vec(),
    ))
    .unwrap();
    assert_eq!(decoded.sequence, u64::MAX);
}
