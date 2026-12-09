use super::*;

#[test]
fn api_error_dto_serializes_suggestion_in_camel_case() {
    let err = ApiErrorDto::new("IMPORT_NEEDED", "path reconstruction failed", true)
        .with_suggestion("建议重新导入 E01 镜像以重建完整路径");
    let value = serde_json::to_value(err).expect("serialize ApiErrorDto");
    assert_eq!(value["suggestion"], "建议重新导入 E01 镜像以重建完整路径");
    assert!(value.get("category").is_none());
    assert!(value.get("details").is_none());
}

#[test]
fn api_error_dto_omits_suggestion_when_none() {
    let err = ApiErrorDto::new("INTERNAL", "something failed", false);
    let value = serde_json::to_value(err).expect("serialize ApiErrorDto");
    assert!(value.get("suggestion").is_none());
    assert_eq!(value["code"], "INTERNAL");
    assert_eq!(value["recoverable"], false);
}

#[test]
fn typed_io_error_uses_its_category_for_every_message() {
    for message in [
        "timeout",
        "re-import required",
        "no partition metadata",
        "unsupported path reconstruction",
    ] {
        let error = CommandError::from_typed_service_error(std::io::Error::other(message));
        assert_eq!(error.code, "IO_ERROR");
        assert_eq!(error.category, "io");
        assert_eq!(error.recoverable, Some(false));
        assert_eq!(error.suggestion, None);
        assert_eq!(error.message, "A file system operation failed");
    }
}

#[test]
fn protocol_errors_preserve_their_typed_categories() {
    let schema_error = crate::proto_json::to_value(
        "meow.missing.v1.Message",
        &crate::proto::meow::jobs::v1::JobSnapshot::default(),
    )
    .unwrap_err();
    let error = CommandError::from_typed_service_error(schema_error);
    assert_eq!(error.category, "internal");
    assert_eq!(error.recoverable, Some(false));

    let json_error = serde_json::from_str::<Value>("{").unwrap_err();
    let error =
        CommandError::from_typed_service_error(crate::proto_json::ProtoJsonError::Json(json_error));
    assert_eq!(error.category, "parser");

    let error = crate::evidence_reference::from_proto(
        &crate::proto::meow::evidence::v1::EvidenceRef::default(),
    )
    .unwrap_err();
    let error = CommandError::from_typed_service_error(error);
    assert_eq!(error.category, "validation");
    assert_eq!(error.suggestion, None);
}
