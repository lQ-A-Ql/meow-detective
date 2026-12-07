use prost::Message;
use transport::{proto::meow::common::v1::RpcError, CommandError};

#[test]
fn binary_error_keeps_safe_details_exact_integers_and_suggestion() {
    let mut error = CommandError::parser("Registry recovery could not be completed");
    let details = serde_json::json!({
        "recovery": {
            "status": "failed",
            "sequence": u64::MAX,
            "diagnostics": [{"code": "sequenceGap"}],
        },
        "signed": i64::MIN,
    });
    error.details = Some(Box::new(details.clone()));
    error.suggestion = Some("Select the matching registry transaction logs".into());
    let message = transport::rpc::error(error);
    let decoded = RpcError::decode(message.encode_to_vec().as_slice()).unwrap();
    assert_eq!(decoded.code, "PARSER_ERROR");
    assert_eq!(
        transport::attributes::json(decoded.details.unwrap()).unwrap(),
        details,
    );
    assert_eq!(
        decoded.suggestion.as_deref(),
        Some("Select the matching registry transaction logs"),
    );
}

#[test]
fn binary_error_preserves_absent_details() {
    let message = transport::rpc::error(CommandError::invalid_input("Invalid range"));
    let decoded = RpcError::decode(message.encode_to_vec().as_slice()).unwrap();
    assert!(decoded.details.is_none());
    assert!(decoded.suggestion.is_none());
}
