use containers_bolt::worker_wire as wire;
use containers_bolt::ReadResponseResult;
use prost::Message;

#[test]
fn bolt_binary_report_preserves_uint64_binary_keys_and_value_presence() {
    let input = wire::ReadReport {
        metadata: Some(wire::ReadMetadata {
            page_size: 4096,
            txid: u64::MAX,
            metadata_checksum_verified: true,
        }),
        visited_entries: 9_007_199_254_740_993,
        visited_buckets: 42,
        missing_bucket: Some(0),
        entries: vec![
            wire::ReadEntry {
                bucket_path: vec![vec![0, 255, 1]],
                key: vec![255, 0],
                value_length: Some(u64::MAX),
                value: None,
                is_bucket: false,
            },
            wire::ReadEntry {
                value_length: Some(0),
                value: Some(vec![]),
                ..Default::default()
            },
        ],
    };
    let output = wire::ReadReport::decode(input.encode_to_vec().as_slice()).unwrap();
    assert_eq!(output, input);
    assert!(output.entries[0].value.is_none());
    assert_eq!(output.entries[1].value.as_deref(), Some([].as_slice()));
}

#[test]
fn bolt_binary_result_keeps_success_and_failure_exclusive() {
    for result in [
        ReadResponseResult::Complete(wire::VerifiedRead {
            input_sha256: vec![7; 32],
            report: Some(wire::ReadReport::default()),
        }),
        ReadResponseResult::Failed(wire::ReadFailure {
            code: wire::ReadFailureCode::InputChanged as i32,
        }),
    ] {
        let input = wire::ReadResponse {
            protocol_version: wire::ProtocolVersion::V1 as i32,
            request_id: "request-1".into(),
            result: Some(result),
        };
        assert_eq!(
            wire::ReadResponse::decode(input.encode_to_vec().as_slice()).unwrap(),
            input,
        );
    }
}
