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

#[test]
fn page_sizing_matches_encoded_responses_with_unicode_diagnostics_and_cursors() {
    let sizing = codec::sizing();
    let diagnostic = model::RegistryBrowserDiagnostic {
        code: "corruptValue".into(),
        recoverable: true,
        item_id: Some("损坏值".into()),
    };
    let coverage = model::RegistryBrowserCoverage {
        declared_count: u64::MAX,
        returned_count: 1,
        skipped_count: 3,
        status: model::RegistryBrowserCoverageStatus::Partial,
    };
    let key = model::RegistryKeyMetadata {
        key_id: "key".into(),
        path: "路径\\名称".repeat(31),
        name: "注册表项".repeat(63),
        cell_offset: u32::MAX,
        subkey_count: 128,
        value_count: 256,
        read_state: model::RegistryItemReadState::Readable,
        overlay_source: model::RegistryOverlaySource::Recovered,
        last_write_filetime: Some(u64::MAX.to_string()),
    };
    let keys = model::RegistrySubkeyPage {
        keys: vec![key],
        coverage: coverage.clone(),
        diagnostics: vec![diagnostic.clone()],
        next_cursor: Some("00000000-0000-0000-0000-000000000000".into()),
    };
    let key_bytes = keys.keys.iter().map(sizing.key_bytes).sum::<usize>()
        + keys
            .diagnostics
            .iter()
            .map(sizing.diagnostic_bytes)
            .sum::<usize>();
    assert_eq!(
        (sizing.keys_response_bytes)(&keys, key_bytes),
        codec::subkeys_response(Ok(keys)).len()
    );
    let values = model::RegistryValuePage {
        values: vec![model::RegistryValueMetadata {
            value_id: "value".into(),
            name: "值名称".repeat(80),
            type_code: 1,
            type_name: "REG_SZ".into(),
            byte_length: u64::MAX,
            preview: "内容".repeat(128),
            cell_offset: u32::MAX,
            read_state: model::RegistryItemReadState::Deferred,
            overlay_source: model::RegistryOverlaySource::Base,
            data_overlay_source: model::RegistryOverlaySource::Recovered,
        }],
        coverage,
        diagnostics: vec![diagnostic],
        next_cursor: Some("cursor".repeat(7)),
    };
    let value_bytes = values.values.iter().map(sizing.value_bytes).sum::<usize>()
        + values
            .diagnostics
            .iter()
            .map(sizing.diagnostic_bytes)
            .sum::<usize>();
    assert_eq!(
        (sizing.values_response_bytes)(&values, value_bytes),
        codec::values_response(Ok(values)).len()
    );
    let search = model::RegistrySearchPage {
        hits: vec![model::RegistrySearchHit {
            kind: "value".into(),
            path: "路径".repeat(128),
            name: "结果".repeat(127),
            cell_offset: u32::MAX,
            matched_field: "valueName".into(),
            preview: "内容".repeat(64),
            key_cell_offset: u32::MAX,
            value_index: Some(0),
            data_offset: Some(u64::MAX),
            overlay_source: model::RegistryOverlaySource::Base,
            data_overlay_source: model::RegistryOverlaySource::Merged,
        }],
        scanned_keys: u32::MAX,
        scanned_values: u32::MAX,
        skipped_count: 128,
        truncated: true,
        total_matches: u64::MAX,
        complete: false,
    };
    let search_bytes = search.hits.iter().map(sizing.hit_bytes).sum();
    assert_eq!(
        (sizing.search_response_bytes)(&search, search_bytes),
        codec::search_response(Ok(search)).len()
    );
    let hives = model::RegistryHivePage {
        source_revision: SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: u64::MAX,
        },
        input_fingerprint: "fingerprint".repeat(64),
        hives: vec![model::RegistryHiveDescriptor {
            file_ref: reference("source", u64::MAX, "generation"),
            file_id: "ds:source:42".into(),
            data_source_id: "source".into(),
            name: "SOFTWARE".into(),
            evidence_path: "目录".repeat(4096),
            byte_length: u64::MAX,
            read_state: model::RegistryHiveReadState::Readable,
            partition_index: Some(0),
            profile_label: None,
        }],
        coverage: model::RegistryBrowserCoverage {
            declared_count: 1,
            returned_count: 1,
            skipped_count: 0,
            status: model::RegistryBrowserCoverageStatus::Complete,
        },
        diagnostics: Vec::new(),
        next_cursor: Some("cursor".into()),
    };
    assert_eq!(
        (sizing.hives_response_bytes)(&hives).unwrap(),
        codec::hives_response(Ok(hives)).len()
    );
}
