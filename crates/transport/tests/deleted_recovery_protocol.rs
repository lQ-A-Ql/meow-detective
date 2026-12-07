use domain::deleted_recovery::DeletedRecoveryContentRange;
use prost::Message;
use transport::{deleted_recovery, proto::meow::recovery::deleted::v1 as wire, CommandError};

#[test]
fn recovery_range_preserves_binary_bytes_and_full_width_offsets() {
    let data = vec![0, 255, 128, 65];
    let encoded = deleted_recovery::range_response(Ok(DeletedRecoveryContentRange {
        recovery_id: format!("recovery:{}", "a".repeat(64)),
        offset: u64::MAX - 4,
        data: data.clone(),
        bytes_read: 4,
        declared_size: u64::MAX,
        eof: true,
        verified_range_ordinals: vec![0, 3],
    }));
    let response = wire::ReadDeletedRecoveryRangeResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::read_deleted_recovery_range_response::Result::Value(value)) = response.result
    else {
        panic!("expected a recovery range");
    };
    assert_eq!(value.data, data);
    assert_eq!(value.offset, u64::MAX - 4);
    assert_eq!(value.declared_size, u64::MAX);
    assert_eq!(value.bytes_read, 4);
    assert_eq!(value.verified_range_ordinals, vec![0, 3]);
    assert!(value.eof);
}

#[test]
fn recovery_response_preserves_structured_errors() {
    let encoded =
        deleted_recovery::export_response(Err(CommandError::conflict("Case context changed")));
    let response = wire::ExportDeletedRecoveryResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::export_deleted_recovery_response::Result::Error(error)) = response.result else {
        panic!("expected a recovery error");
    };
    assert_eq!(error.message, "Case context changed");
}

#[test]
fn recovery_request_preserves_case_and_optional_zero_partition() {
    let request = wire::RunDeletedRecoveryRequest {
        case_id: "case-1".into(),
        data_source_id: "source-1".into(),
        partition_index: Some(0),
    };
    let decoded =
        wire::RunDeletedRecoveryRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    assert_eq!(decoded.case_id, "case-1");
    assert_eq!(decoded.partition_index, Some(0));
    let decoded = deleted_recovery::run_request(decoded).unwrap();
    assert_eq!(decoded.data_source_id, "source-1");
}
