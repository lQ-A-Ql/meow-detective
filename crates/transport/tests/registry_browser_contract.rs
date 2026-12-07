use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    registry_browser as model,
    structure::SourceRevisionRef,
    FileEntryId,
};
use prost::Message;
use transport::{proto::meow::registry::browser::v1 as wire, registry_browser as codec};

fn reference(source_id: &str, revision: u64, generation: &str) -> EvidenceRef {
    EvidenceRef::file(
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: source_id.into(),
                revision,
            },
            generation,
        )
        .unwrap(),
        FileEntryId("42".into()),
    )
    .unwrap()
}

#[test]
fn opening_message_keeps_complete_file_reference() {
    let expected = reference("source", u64::MAX, "catalog");
    let input = wire::OpenHiveRequest {
        case_id: "case".into(),
        file_ref: Some(transport::evidence_reference::to_proto(&expected).unwrap()),
        view: wire::HiveView::Recovered as i32,
    };
    let decoded = wire::OpenHiveRequest::decode(input.encode_to_vec().as_slice()).unwrap();
    let (case_id, request) = codec::open_hive(decoded).unwrap();
    assert_eq!(case_id, "case");
    assert_eq!(request.file_ref, expected);
    assert_eq!(request.view, model::RegistryHiveView::Recovered);
}

#[test]
fn opening_rejects_unknown_views_and_foreign_case_before_service_access() {
    let file_ref =
        transport::evidence_reference::to_proto(&reference("source", 1, "catalog")).unwrap();
    for view in [0, -1, i32::MAX] {
        assert!(codec::open_hive(wire::OpenHiveRequest {
            case_id: "case".into(),
            file_ref: Some(file_ref.clone()),
            view,
        })
        .is_err());
    }
    assert!(codec::open_hive(wire::OpenHiveRequest {
        case_id: "other-case".into(),
        file_ref: Some(file_ref),
        view: wire::HiveView::Base as i32,
    })
    .is_err());
}

#[test]
fn session_round_trip_keeps_revision_fingerprint_and_both_file_references() {
    let expected = reference("source", u64::MAX, "catalog");
    let response = model::RegistryHiveSession {
        file_ref: expected.clone(),
        session_id: "session".into(),
        source: model::RegistryBrowserSource {
            case_id: "case".into(),
            data_source_id: "source".into(),
            file_id: "ds:source:42".into(),
            source_revision: expected.source().unwrap().clone(),
            input_fingerprint: "input-fingerprint".into(),
            view: model::RegistryHiveView::Base,
        },
        hive: model::RegistryHiveDescriptor {
            file_ref: expected.clone(),
            file_id: "ds:source:42".into(),
            data_source_id: "source".into(),
            name: "SOFTWARE".into(),
            evidence_path: "Windows/System32/config/SOFTWARE".into(),
            byte_length: u64::MAX,
            read_state: model::RegistryHiveReadState::Readable,
            partition_index: Some(0),
            profile_label: None,
        },
        root_key: model::RegistryKeyMetadata {
            key_id: "root".into(),
            path: String::new(),
            name: "ROOT".into(),
            cell_offset: 0,
            subkey_count: 0,
            value_count: 1,
            read_state: model::RegistryItemReadState::Readable,
            overlay_source: model::RegistryOverlaySource::Base,
            last_write_filetime: Some(u64::MAX.to_string()),
        },
        expires_at: "2026-12-07T12:00:00Z".into(),
        diagnostics: Vec::new(),
        recovery: None,
    };
    let decoded =
        wire::OpenHiveResponse::decode(codec::session_response(Ok(response)).as_slice()).unwrap();
    let Some(wire::open_hive_response::Result::Value(session)) = decoded.result else {
        panic!("registry session response value");
    };
    assert_eq!(
        transport::evidence_reference::from_proto(session.file_ref.as_ref().unwrap()).unwrap(),
        expected
    );
    let source = session.source.unwrap();
    assert_eq!(source.source_revision.unwrap().revision, u64::MAX);
    assert_eq!(source.input_fingerprint, "input-fingerprint");
    let hive = session.hive.unwrap();
    assert_eq!(hive.byte_length, u64::MAX);
    assert_eq!(
        transport::evidence_reference::from_proto(hive.file_ref.as_ref().unwrap()).unwrap(),
        expected
    );
}

#[test]
fn range_codec_keeps_u64_offsets_and_raw_bytes() {
    let input = wire::ReadValueRangeRequest {
        case_id: "case".into(),
        session_id: "session".into(),
        key_id: "key".into(),
        value_id: "value".into(),
        offset: u64::MAX - 1,
        length: 1,
    };
    assert_eq!(codec::range(input).unwrap().1.offset, u64::MAX - 1);
    let bytes = codec::range_response(Ok(model::RegistryValueRange {
        value_id: "value".into(),
        offset: u64::MAX - 1,
        total_length: u64::MAX,
        bytes: vec![255],
        eof: true,
        decode_status: model::RegistryValueDecodeStatus::RawOnly,
        overlay_source: model::RegistryOverlaySource::Base,
        diagnostics: Vec::new(),
        decoded_text: None,
    }));
    let decoded = wire::ReadValueRangeResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::read_value_range_response::Result::Value(range)) = decoded.result else {
        panic!("registry value range");
    };
    assert_eq!(range.offset, u64::MAX - 1);
    assert_eq!(range.total_length, u64::MAX);
    assert_eq!(range.bytes, [255]);
}

#[test]
fn list_and_range_limits_reject_out_of_range_values() {
    for limit in [0, 201, u32::MAX] {
        assert!(codec::list_hives(wire::ListHivesRequest {
            case_id: "case".into(),
            source: Some(transport::proto::meow::common::v1::SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: 1,
            }),
            limit,
            cursor: None,
        })
        .is_err());
    }
    for length in [0, 65_537, u32::MAX] {
        assert!(codec::range(wire::ReadValueRangeRequest {
            case_id: "case".into(),
            session_id: "session".into(),
            key_id: "key".into(),
            value_id: "value".into(),
            offset: 0,
            length,
        })
        .is_err());
    }
}
