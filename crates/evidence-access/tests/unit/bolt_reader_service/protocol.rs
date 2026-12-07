use super::*;

fn input() -> BoltWorkerInput {
    let mut input = crate::bolt_reader_service::profile::request(
        crate::bolt_reader_service::BoltReadMode::ContainerdImages,
        4096,
    );
    input.input_path = "source.db".into();
    input.input_sha256 = [7; 32];
    input
}

fn response(input: &BoltWorkerInput) -> wire::ReadResponse {
    wire::ReadResponse {
        protocol_version: wire::ProtocolVersion::V1 as i32,
        request_id: input.request_id.clone(),
        result: Some(wire::read_response::Result::Complete(wire::VerifiedRead {
            input_sha256: input.input_sha256.to_vec(),
            report: Some(wire::ReadReport {
                metadata: Some(wire::ReadMetadata {
                    page_size: 4096,
                    txid: u64::MAX,
                    metadata_checksum_verified: true,
                }),
                entries: vec![wire::ReadEntry {
                    bucket_path: vec![vec![0, 255, 1]],
                    key: b"value".to_vec(),
                    value_length: Some(0),
                    value: Some(vec![]),
                    is_bucket: false,
                }],
                visited_entries: 1,
                visited_buckets: 0,
                missing_bucket: Some(0),
            }),
        })),
    }
}

#[test]
fn request_encoding_preserves_binary_selectors_and_enforces_its_byte_limit() {
    let mut input = input();
    let decoded = wire::ReadRequest::decode(request(&input).unwrap().as_slice()).unwrap();
    assert_eq!(decoded.input_sha256, input.input_sha256);
    assert_eq!(decoded.request_id, input.request_id);
    let options = decoded.options.unwrap();
    assert_eq!(options.prefix, input.options.prefix);
    assert_eq!(options.parent_depth, Some(2));
    assert_eq!(options.bucket_parent_depth, Some(0));
    input.options.record_keys = vec![vec![0; 128 * 1024]];
    assert!(matches!(request(&input), Err(BoltReadError::InputLimit)));
}

#[test]
fn response_decoding_returns_native_report_without_losing_uint64_or_optional_bytes() {
    let input = input();
    let decoded = report(&input, &response(&input).encode_to_vec()).unwrap();
    assert_eq!(decoded.metadata.txid, u64::MAX);
    assert!(decoded.metadata.metadata_checksum_verified);
    assert_eq!(decoded.entries[0].bucket_path[0], [0, 255, 1]);
    assert_eq!(decoded.entries[0].value.as_deref(), Some([].as_slice()));
    assert_eq!(decoded.entries[0].value_length, Some(0));
    assert_eq!(decoded.missing_bucket, Some(0));
}

#[test]
fn response_requires_request_correlation_verified_input_and_report_metadata() {
    let input = input();
    let mut value = response(&input);
    value.request_id = "another-request".into();
    assert!(matches!(
        report(&input, &value.encode_to_vec()),
        Err(BoltReadError::InvalidResponse)
    ));
    value = response(&input);
    value.result = None;
    assert!(matches!(
        report(&input, &value.encode_to_vec()),
        Err(BoltReadError::InvalidResponse)
    ));
    value = response(&input);
    let Some(wire::read_response::Result::Complete(complete)) = &mut value.result else {
        unreachable!();
    };
    complete.input_sha256[0] ^= 1;
    assert!(matches!(
        report(&input, &value.encode_to_vec()),
        Err(BoltReadError::InvalidResponse)
    ));
    value = response(&input);
    let Some(wire::read_response::Result::Complete(complete)) = &mut value.result else {
        unreachable!();
    };
    complete.report.as_mut().unwrap().metadata = None;
    assert!(matches!(
        report(&input, &value.encode_to_vec()),
        Err(BoltReadError::InvalidResponse)
    ));
}

#[test]
fn worker_failures_preserve_their_categories_and_reject_unknown_codes() {
    for (code, expected) in [
        (
            wire::ReadFailureCode::InputChanged,
            BoltReadError::InputChanged,
        ),
        (
            wire::ReadFailureCode::InvalidOptions,
            BoltReadError::InvalidInput,
        ),
        (wire::ReadFailureCode::InputLimit, BoltReadError::InputLimit),
        (wire::ReadFailureCode::EntryLimit, BoltReadError::EntryLimit),
        (wire::ReadFailureCode::DepthLimit, BoltReadError::DepthLimit),
        (
            wire::ReadFailureCode::OutputLimit,
            BoltReadError::OutputLimit,
        ),
        (wire::ReadFailureCode::Decode, BoltReadError::Decode),
        (
            wire::ReadFailureCode::Unspecified,
            BoltReadError::InvalidResponse,
        ),
    ] {
        assert_eq!(
            std::mem::discriminant(&failure_error(code as i32)),
            std::mem::discriminant(&expected),
        );
    }
    assert!(matches!(
        failure_error(wire::ReadFailureCode::Io as i32),
        BoltReadError::Io(_)
    ));
    assert!(matches!(failure_error(99), BoltReadError::InvalidResponse));
}
