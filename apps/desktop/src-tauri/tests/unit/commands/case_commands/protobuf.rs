use app_services::cases as case_service;
use prost::Message;
use tauri::ipc::InvokeBody;
use transport::proto::meow::cases::v1 as wire;

#[test]
fn case_lifecycle_rejects_json_and_malformed_binary() {
    for body in [
        InvokeBody::Json(serde_json::json!({"caseRoot": "cases"})),
        InvokeBody::Raw(vec![0xff, 0xff]),
    ] {
        assert!(crate::commands::protobuf::decode_body::<wire::CreateCaseRequest>(&body).is_err());
        assert!(crate::commands::protobuf::decode_body::<wire::OpenCaseRequest>(&body).is_err());
        assert!(crate::commands::protobuf::decode_body::<wire::CloseCaseRequest>(&body).is_err());
        assert!(crate::commands::protobuf::decode_body::<wire::DeleteCaseRequest>(&body).is_err());
        assert!(
            crate::commands::protobuf::decode_body::<wire::DeleteDataSourceRequest>(&body).is_err()
        );
    }
}

#[test]
fn real_case_metadata_crosses_the_binary_boundary_without_a_second_model() {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/test-workspaces/case-lifecycle");
    std::fs::create_dir_all(&parent).unwrap();
    let directory = tempfile::tempdir_in(parent).unwrap();
    let input = wire::CreateCaseRequest {
        case_root: directory.path().display().to_string(),
        name: "Protocol Case".into(),
        examiner: Some("Analyst".into()),
    };
    let body = InvokeBody::Raw(input.encode_to_vec());
    let decoded = crate::commands::protobuf::decode_body::<wire::CreateCaseRequest>(&body).unwrap();
    let root = transport::cases::case_root(decoded.case_root).unwrap();
    let name = transport::cases::case_name(decoded.name).unwrap();
    let created = case_service::create_case(&root, &name, decoded.examiner.as_deref()).unwrap();
    let expected_id = created.meta.id.0.clone();
    let actual_root = created.case_root.clone();
    let encoded = transport::cases::create_response(Ok(created.meta.clone()));
    drop(created);
    let response = wire::CreateCaseResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::create_case_response::Result::Value(summary)) = response.result else {
        panic!("created case metadata is required");
    };
    assert_eq!(summary.id, expected_id);
    assert_eq!(summary.examiner.as_deref(), Some("Analyst"));
    let reopened = case_service::open_case(&actual_root).unwrap();
    assert_eq!(reopened.meta.id.0, summary.id);
    assert_eq!(reopened.meta.name, summary.name);
}
