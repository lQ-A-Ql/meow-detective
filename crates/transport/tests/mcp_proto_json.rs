use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use transport::{
    mcp_files,
    proto::meow::{
        common::v1::{SourceCaptureRef, SourceRevisionRef},
        evidence::v1::EvidenceBinding,
        mcp::v1::{
            file_chunk::Content, read_file_request::Target, CloseFileRequest, CloseFileResponse,
            FileChunk, FileEncoding, ReadFileRequest,
        },
    },
    proto_json::{from_value, to_value, ProtoJsonError},
};

const READ_REQUEST: &str = "meow.mcp.v1.ReadFileRequest";
const READ_RESPONSE: &str = "meow.mcp.v1.FileChunk";
const CLOSE_REQUEST: &str = "meow.mcp.v1.CloseFileRequest";
const CLOSE_RESPONSE: &str = "meow.mcp.v1.CloseFileResponse";

#[test]
fn read_request_preserves_uint64_decimal_strings() {
    for offset in [9_007_199_254_740_993, u64::MAX] {
        let input = json!({"handleId": "handle", "offset": offset.to_string()});
        let request: ReadFileRequest = from_value(READ_REQUEST, input.clone()).unwrap();
        assert_eq!(request.offset, offset);
        assert_eq!(request.target, Some(Target::HandleId("handle".into())));
        assert_eq!(to_value(READ_REQUEST, &request).unwrap(), input);
    }
    for offset in ["-1", "18446744073709551616"] {
        let result = from_value::<ReadFileRequest>(READ_REQUEST, json!({"offset": offset}));
        assert!(matches!(result, Err(ProtoJsonError::Json(_))));
    }
}

#[test]
fn file_chunk_preserves_binary_content_digest_binding_and_all_uint64_fields() {
    let bytes = vec![0, 0xff, 0xfb, 0xfa];
    let digest = Sha256::digest(&bytes).to_vec();
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    let binding = EvidenceBinding {
        capture: Some(SourceCaptureRef {
            source: Some(source.clone()),
            acquisition_id: "capture".into(),
        }),
        scope_fingerprint: digest.clone(),
        generation_identity: "generation".into(),
        dependencies: vec![source.clone()],
    };
    let chunk = FileChunk {
        file_id: "ds:source:file".into(),
        handle_id: "handle".into(),
        source_revision: Some(source),
        size: u64::MAX,
        offset: 9_007_199_254_740_993,
        bytes_read: bytes.len() as u32,
        next_offset: u64::MAX,
        eof: true,
        chunk_sha256: digest.clone(),
        binding: Some(binding),
        content: Some(Content::Data(bytes)),
    };
    let value = to_value(READ_RESPONSE, &chunk).unwrap();
    assert_eq!(value["data"], "AP/7+g==");
    assert_eq!(value["chunkSha256"], STANDARD.encode(&digest));
    assert_eq!(value["size"], u64::MAX.to_string());
    assert_eq!(value["offset"], "9007199254740993");
    assert_eq!(value["nextOffset"], u64::MAX.to_string());
    assert_eq!(value["sourceRevision"]["revision"], u64::MAX.to_string());
    assert_eq!(
        value["binding"]["scopeFingerprint"],
        STANDARD.encode(&digest)
    );
    assert_eq!(digest.len(), 32);
    assert_eq!(
        from_value::<FileChunk>(READ_RESPONSE, value).unwrap(),
        chunk
    );
}

#[test]
fn content_oneof_preserves_unicode_and_empty_variant_presence() {
    for (content, field, expected) in [
        (Content::Text("取证内容\n".into()), "text", "取证内容\n"),
        (Content::Text(String::new()), "text", ""),
        (Content::Data(Vec::new()), "data", ""),
    ] {
        let chunk = FileChunk {
            content: Some(content),
            ..FileChunk::default()
        };
        let value = to_value(READ_RESPONSE, &chunk).unwrap();
        assert_eq!(value, json!({field: expected}));
        assert_eq!(
            from_value::<FileChunk>(READ_RESPONSE, value).unwrap(),
            chunk
        );
    }
    let absent = FileChunk::default();
    assert_eq!(to_value(READ_RESPONSE, &absent).unwrap(), json!({}));
    assert!(from_value::<FileChunk>(READ_RESPONSE, json!({}))
        .unwrap()
        .content
        .is_none());
}

#[test]
fn optional_fields_preserve_absence_and_explicit_zero() {
    let absent = ReadFileRequest::default();
    assert_eq!(to_value(READ_REQUEST, &absent).unwrap(), json!({}));
    let explicit = ReadFileRequest {
        length: Some(0),
        encoding: Some(FileEncoding::Unspecified as i32),
        expected_session_binding: Some(EvidenceBinding::default()),
        ..ReadFileRequest::default()
    };
    let value = to_value(READ_REQUEST, &explicit).unwrap();
    assert_eq!(
        value,
        json!({"length": 0, "encoding": "FILE_ENCODING_UNSPECIFIED", "expectedSessionBinding": {}})
    );
    assert_eq!(
        from_value::<ReadFileRequest>(READ_REQUEST, value).unwrap(),
        explicit
    );
    assert_eq!(
        from_value::<ReadFileRequest>(
            READ_REQUEST,
            json!({"length": null, "encoding": null, "expectedSessionBinding": null})
        )
        .unwrap(),
        absent
    );
}

#[test]
fn target_oneof_preserves_empty_selection_and_rejects_two_targets() {
    for (target, field, expected) in [
        (Target::FileRef(Default::default()), "fileRef", json!({})),
        (Target::HandleId(String::new()), "handleId", json!("")),
    ] {
        let request = ReadFileRequest {
            target: Some(target),
            ..ReadFileRequest::default()
        };
        let value = to_value(READ_REQUEST, &request).unwrap();
        assert_eq!(value, json!({field: expected}));
        assert_eq!(
            from_value::<ReadFileRequest>(READ_REQUEST, value).unwrap(),
            request
        );
    }
    assert!(matches!(
        from_value::<ReadFileRequest>(READ_REQUEST, json!({"fileRef": {}, "handleId": "handle"})),
        Err(ProtoJsonError::Json(_))
    ));
    assert!(matches!(
        from_value::<FileChunk>(READ_RESPONSE, json!({"text": "", "data": ""})),
        Err(ProtoJsonError::Json(_))
    ));
}

#[test]
fn enum_json_mapping_preserves_unknown_numeric_values_for_business_validation() {
    let request: ReadFileRequest =
        from_value(READ_REQUEST, json!({"encoding": "FILE_ENCODING_UTF8"})).unwrap();
    assert_eq!(request.encoding, Some(FileEncoding::Utf8 as i32));
    assert_eq!(
        to_value(READ_REQUEST, &request).unwrap(),
        json!({"encoding": "FILE_ENCODING_UTF8"})
    );
    let unknown: ReadFileRequest = from_value(READ_REQUEST, json!({"encoding": 777})).unwrap();
    assert_eq!(unknown.encoding, Some(777));
    assert!(FileEncoding::try_from(unknown.encoding.unwrap()).is_err());
    assert_eq!(
        to_value(READ_REQUEST, &unknown).unwrap(),
        json!({"encoding": 777})
    );
    assert!(matches!(
        from_value::<ReadFileRequest>(READ_REQUEST, json!({"encoding": "FILE_ENCODING_UNKNOWN"})),
        Err(ProtoJsonError::Json(_))
    ));
}

#[test]
fn unknown_fields_and_invalid_base64_return_json_errors() {
    assert!(matches!(
        from_value::<ReadFileRequest>(READ_REQUEST, json!({"unexpected": true})),
        Err(ProtoJsonError::Json(_))
    ));
    assert!(matches!(
        from_value::<CloseFileRequest>(CLOSE_REQUEST, json!({"fileId": "file"})),
        Err(ProtoJsonError::Json(_))
    ));
    for value in [
        json!({"data": "%%%"}),
        json!({"chunkSha256": "%%%"}),
        json!({"data": [0, 255]}),
        json!({"binding": {"scopeFingerprint": "%%%"}}),
    ] {
        assert!(matches!(
            from_value::<FileChunk>(READ_RESPONSE, value),
            Err(ProtoJsonError::Json(_))
        ));
    }
}

#[test]
fn close_messages_preserve_handle_and_closed_state() {
    let request = CloseFileRequest {
        handle_id: "handle".into(),
    };
    let value = to_value(CLOSE_REQUEST, &request).unwrap();
    assert_eq!(value, json!({"handleId": "handle"}));
    assert_eq!(
        from_value::<CloseFileRequest>(CLOSE_REQUEST, value).unwrap(),
        request
    );
    for closed in [false, true] {
        let response = CloseFileResponse { closed };
        let value = to_value(CLOSE_RESPONSE, &response).unwrap();
        assert_eq!(
            value,
            if closed {
                json!({"closed": true})
            } else {
                json!({})
            }
        );
        assert_eq!(
            from_value::<CloseFileResponse>(CLOSE_RESPONSE, value).unwrap(),
            response
        );
    }
}

#[test]
fn unknown_message_names_return_typed_errors() {
    for result in [
        from_value::<ReadFileRequest>("meow.mcp.v1.Unknown", json!({})).map(|_| ()),
        to_value("meow.mcp.v1.Unknown", &ReadFileRequest::default()).map(|_| ()),
    ] {
        assert!(matches!(
            result,
            Err(ProtoJsonError::UnknownMessage(name)) if name == "meow.mcp.v1.Unknown"
        ));
    }
}

fn assert_local_references(value: &Value) {
    match value {
        Value::Object(properties) => {
            if let Some(reference) = properties.get("$ref") {
                assert!(reference.as_str().unwrap().starts_with("#/$defs/"));
            }
            for value in properties.values() {
                assert_local_references(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                assert_local_references(value);
            }
        }
        _ => {}
    }
}

#[test]
fn mcp_schema_helpers_preserve_object_roots_and_local_definitions() {
    for schema in [
        mcp_files::read_request_schema(),
        mcp_files::read_response_schema(),
        mcp_files::close_request_schema(),
        mcp_files::close_response_schema(),
    ] {
        assert_eq!(schema["type"], "object");
        assert_eq!(
            schema["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        assert!(!schema["$defs"].as_object().unwrap().is_empty());
        assert!(!schema["properties"].as_object().unwrap().is_empty());
        assert_local_references(&schema);
    }
}
