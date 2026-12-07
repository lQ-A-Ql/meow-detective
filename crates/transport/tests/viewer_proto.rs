use domain::{
    evidence_io::{
        BoundFileRange, FileHandleInfo, FilePreviewKind, FileRange, FileRangeError, OpenedFile,
        MAX_FILE_RANGE_LENGTH,
    },
    structure::{AcquisitionId, SourceBinding, SourceCaptureRef, SourceRevisionRef},
};
use prost::Message;
use transport::{
    proto::meow::{common::v1 as common, evidence::v1 as evidence, viewer::v1 as wire},
    CommandError,
};

fn binding() -> SourceBinding {
    let source = SourceRevisionRef {
        case_id: "viewer-case".into(),
        source_id: "viewer-source".into(),
        revision: u64::MAX,
    };
    SourceBinding::new(
        SourceCaptureRef::new(source.clone(), AcquisitionId("viewer-capture".into())).unwrap(),
        "ab".repeat(32),
        "viewer-generation",
        vec![source],
    )
    .unwrap()
}

fn file_reference() -> evidence::EvidenceRef {
    transport::evidence_reference::to_proto(
        &domain::evidence_lineage::EvidenceRef::file(
            domain::evidence_lineage::GenerationRef::new(
                binding().capture().source.clone(),
                "catalog-generation",
            )
            .unwrap(),
            domain::FileEntryId("file-1".into()),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn viewer_open_round_trip_retains_binding_and_optional_metadata() {
    let expected = binding();
    let request = wire::OpenFileHandleRequest {
        file_ref: Some(file_reference()),
        expected_session_binding: Some(transport::binding::to_proto(&expected).unwrap()),
    };
    let decoded = wire::OpenFileHandleRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let (file_ref, expected_binding) = transport::viewer::open_request(decoded).unwrap();
    assert_eq!(
        transport::evidence_reference::to_proto(&file_ref).unwrap(),
        request.file_ref.unwrap()
    );
    assert_eq!(expected_binding, Some(expected.clone()));
    let encoded = transport::viewer::opened_response(Ok(OpenedFile {
        info: FileHandleInfo {
            handle_id: "viewer-handle".into(),
            size: 9_007_199_254_740_993,
            mime: Some("image/tiff".into()),
            preview_kind: Some(FilePreviewKind::ImageMetadataOnly),
        },
        binding: expected.clone(),
    }));
    let decoded = wire::OpenFileHandleResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::open_file_handle_response::Result::Value(handle)) = decoded.result else {
        panic!("open must return its value");
    };
    assert_eq!(handle.handle_id, "viewer-handle");
    assert_eq!(handle.size, 9_007_199_254_740_993);
    assert_eq!(handle.mime.as_deref(), Some("image/tiff"));
    assert_eq!(
        handle.preview_kind,
        Some(wire::FilePreviewKind::ImageMetadataOnly as i32)
    );
    assert_eq!(
        transport::binding::from_proto(&handle.binding.unwrap()).unwrap(),
        expected
    );
}

#[test]
fn viewer_open_round_trip_preserves_absent_optional_values() {
    let request = wire::OpenFileHandleRequest {
        file_ref: Some(file_reference()),
        expected_session_binding: None,
    };
    let decoded = wire::OpenFileHandleRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    assert!(transport::viewer::open_request(decoded)
        .unwrap()
        .1
        .is_none());
    let encoded = transport::viewer::opened_response(Ok(OpenedFile {
        info: FileHandleInfo {
            handle_id: "viewer-handle".into(),
            size: 0,
            mime: None,
            preview_kind: None,
        },
        binding: binding(),
    }));
    let decoded = wire::OpenFileHandleResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::open_file_handle_response::Result::Value(handle)) = decoded.result else {
        panic!("open must return its value");
    };
    assert!(handle.mime.is_none());
    assert!(handle.preview_kind.is_none());
    assert!(handle.binding.is_some());
}

#[test]
fn viewer_range_round_trip_preserves_all_offset_and_revision_bits() {
    for offset in [9_007_199_254_740_993, u64::MAX] {
        let request = wire::ReadFileRangeRequest {
            handle_id: "viewer-handle".into(),
            offset,
            length: 4096,
        };
        let decoded =
            wire::ReadFileRangeRequest::decode(request.encode_to_vec().as_slice()).unwrap();
        let request = transport::viewer::range_request(decoded);
        assert_eq!(request.offset, offset);
        assert_eq!(request.length, 4096);
        let source = binding().capture().source.clone();
        let bytes = vec![0, 0x11, 0xff, 0];
        let encoded = transport::viewer::range_response(Ok(BoundFileRange {
            range: FileRange {
                offset,
                bytes_read: bytes.len() as u32,
                eof: true,
                raw_bytes: bytes.clone(),
            },
            source_revision: source.clone(),
            file_id: "ds:viewer-source:file-1".into(),
            size: u64::MAX,
        }));
        let decoded = wire::ReadFileRangeResponse::decode(encoded.as_slice()).unwrap();
        let Some(wire::read_file_range_response::Result::Value(range)) = decoded.result else {
            panic!("read must return its value");
        };
        assert_eq!(range.offset, offset);
        assert_eq!(range.data, bytes);
        assert!(range.eof);
        let revision = range.source_revision.unwrap();
        assert_eq!(revision.case_id, source.case_id);
        assert_eq!(revision.source_id, source.source_id);
        assert_eq!(revision.revision, u64::MAX);
    }
}

#[test]
fn viewer_open_rejects_missing_file_or_binding_identity() {
    for request in [
        wire::OpenFileHandleRequest {
            file_ref: None,
            expected_session_binding: None,
        },
        wire::OpenFileHandleRequest {
            file_ref: Some(file_reference()),
            expected_session_binding: Some(evidence::EvidenceBinding::default()),
        },
    ] {
        let decoded =
            wire::OpenFileHandleRequest::decode(request.encode_to_vec().as_slice()).unwrap();
        let error = transport::viewer::open_request(decoded).unwrap_err();
        assert_eq!(error.code, "EVIDENCE_RANGE_INVALID");
        let encoded = transport::viewer::opened_response(Err(error));
        let decoded = wire::OpenFileHandleResponse::decode(encoded.as_slice()).unwrap();
        let Some(wire::open_file_handle_response::Result::Error(error)) = decoded.result else {
            panic!("invalid open must return an error");
        };
        assert_eq!(error.category, common::ErrorCategory::Validation as i32);
        assert_eq!(error.code, "EVIDENCE_RANGE_INVALID");
        assert!(error.retryable);
        assert!(!error.message.is_empty());
    }
}

#[test]
fn viewer_range_validates_required_values_and_bounds_length() {
    for (handle_id, length, expected) in [
        (" \t", 4096, FileRangeError::MissingHandle),
        ("viewer-handle", 0, FileRangeError::EmptyLength),
    ] {
        let request = wire::ReadFileRangeRequest {
            handle_id: handle_id.into(),
            offset: 0,
            length,
        };
        let decoded =
            wire::ReadFileRangeRequest::decode(request.encode_to_vec().as_slice()).unwrap();
        let mut request = transport::viewer::range_request(decoded);
        assert_eq!(
            request.validate().unwrap_err().to_string(),
            expected.to_string()
        );
    }
    let mut request = transport::viewer::range_request(wire::ReadFileRangeRequest {
        handle_id: "viewer-handle".into(),
        offset: 0,
        length: u32::MAX,
    });
    request.validate().unwrap();
    assert_eq!(request.length, MAX_FILE_RANGE_LENGTH);
}

#[test]
fn viewer_error_envelopes_preserve_code_category_message_and_retryability() {
    let error = || CommandError::evidence_binding_changed("The source revision changed");
    let expected = common::RpcError {
        category: common::ErrorCategory::Validation as i32,
        code: "EVIDENCE_BINDING_CHANGED".into(),
        message: "The source revision changed".into(),
        retryable: true,
        details: None,
        suggestion: None,
    };
    let opened = transport::viewer::opened_response(Err(error()));
    let opened = wire::OpenFileHandleResponse::decode(opened.as_slice()).unwrap();
    assert_eq!(
        opened.result,
        Some(wire::open_file_handle_response::Result::Error(
            expected.clone()
        ))
    );
    let range = transport::viewer::range_response(Err(error()));
    let range = wire::ReadFileRangeResponse::decode(range.as_slice()).unwrap();
    assert_eq!(
        range.result,
        Some(wire::read_file_range_response::Result::Error(
            expected.clone()
        ))
    );
    let closed = transport::viewer::closed_response(Err(error()));
    let closed = wire::CloseFileHandleResponse::decode(closed.as_slice()).unwrap();
    assert_eq!(
        closed.result,
        Some(wire::close_file_handle_response::Result::Error(expected))
    );
}

#[test]
fn viewer_close_preserves_false_inside_the_value_variant() {
    for closed in [false, true] {
        let encoded = transport::viewer::closed_response(Ok(closed));
        let decoded = wire::CloseFileHandleResponse::decode(encoded.as_slice()).unwrap();
        assert_eq!(
            decoded.result,
            Some(wire::close_file_handle_response::Result::Value(
                wire::CloseFileHandleResult { closed }
            ))
        );
    }
}
