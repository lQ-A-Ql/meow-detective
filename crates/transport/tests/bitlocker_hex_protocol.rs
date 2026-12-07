use domain::bitlocker::{BitLockerCatalogImport, BitLockerVolumeStatus};
use prost::Message;
use transport::proto::meow::{bitlocker::v1 as bitlocker, preview::hex::v1 as hex};

fn binding() -> domain::structure::SourceBinding {
    let source = domain::structure::SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    domain::structure::SourceBinding::new(
        domain::structure::SourceCaptureRef::new(
            source.clone(),
            domain::structure::AcquisitionId("capture".into()),
        )
        .unwrap(),
        "ab".repeat(32),
        "physical",
        vec![source],
    )
    .unwrap()
}

#[test]
fn bitlocker_catalog_response_preserves_exact_counts_without_credentials() {
    let value = BitLockerCatalogImport {
        volume: BitLockerVolumeStatus {
            binding: binding(),
            data_source_id: "source".into(),
            partition_index: 1,
            unlocked: true,
            encryption_method: "AES".into(),
            encryption_method_code: 1,
            decryptable: true,
            bytes_per_sector: 4096,
            metadata_fingerprint: "fingerprint".into(),
            metadata_copy_count: 2,
            protectors: vec![],
            supports_password: true,
            supports_recovery_password: true,
            stored_key_available: true,
            plaintext_filesystem: Some("NTFS".into()),
            recovery_password_reconstruction: None,
        },
        imported: true,
        file_count: Some(u64::MAX),
        directory_count: Some(1),
        total_size: Some(2),
        warnings: vec![],
    };
    let bytes = transport::bitlocker::catalog_response(Ok(value));
    let response = bitlocker::CatalogImportResponse::decode(bytes.as_slice()).unwrap();
    let Some(bitlocker::catalog_import_response::Result::Value(value)) = response.result else {
        panic!("catalog value required")
    };
    assert_eq!(value.file_count, Some(u64::MAX));
    assert!(value
        .volume
        .unwrap()
        .recovery_password_reconstruction
        .is_none());
}

#[test]
fn hex_request_requires_a_complete_file_reference_and_known_mode() {
    for input in [
        hex::StartSearchRequest::default(),
        hex::StartSearchRequest {
            mode: 999,
            ..Default::default()
        },
    ] {
        assert!(transport::hex_search::start_request(input).is_err());
    }
    assert!(transport::hex_search::file_request(hex::SearchFileRequest::default()).is_err());
}

#[test]
fn dictionary_states_preserve_all_phases_and_exact_counters() {
    use domain::bitlocker::{
        BitLockerDictionaryAttack, BitLockerDictionaryBackend, BitLockerDictionaryPhase,
    };
    let phases = [
        (
            BitLockerDictionaryPhase::Queued,
            bitlocker::DictionaryPhase::Queued,
        ),
        (
            BitLockerDictionaryPhase::Running,
            bitlocker::DictionaryPhase::Running,
        ),
        (
            BitLockerDictionaryPhase::Cancelling,
            bitlocker::DictionaryPhase::Cancelling,
        ),
        (
            BitLockerDictionaryPhase::Found,
            bitlocker::DictionaryPhase::Found,
        ),
        (
            BitLockerDictionaryPhase::Exhausted,
            bitlocker::DictionaryPhase::Exhausted,
        ),
        (
            BitLockerDictionaryPhase::Cancelled,
            bitlocker::DictionaryPhase::Cancelled,
        ),
        (
            BitLockerDictionaryPhase::Failed,
            bitlocker::DictionaryPhase::Failed,
        ),
    ];
    for (phase, expected) in phases {
        let bytes = transport::bitlocker::dictionary::response(Ok(BitLockerDictionaryAttack {
            binding: binding(),
            partition_index: 2,
            task_id: "task".into(),
            phase,
            backend: BitLockerDictionaryBackend::Gpu,
            tested_candidates: u64::MAX,
            bytes_processed: u64::MAX - 1,
            total_bytes: u64::MAX,
            error: None,
        }));
        let response = bitlocker::DictionaryResponse::decode(bytes.as_slice()).unwrap();
        let Some(bitlocker::dictionary_response::Result::Value(value)) = response.result else {
            panic!("dictionary state required")
        };
        assert_eq!(value.phase, expected as i32);
        assert_eq!(value.backend, bitlocker::DictionaryBackend::Gpu as i32);
        assert_eq!(value.tested_candidates, u64::MAX);
        assert_eq!(value.bytes_processed, u64::MAX - 1);
        assert_eq!(
            value
                .binding
                .unwrap()
                .capture
                .unwrap()
                .source
                .unwrap()
                .revision,
            u64::MAX
        );
        assert!(value.error.is_none());
    }
    assert!(transport::bitlocker::dictionary::backend(0).is_err());
    assert!(transport::bitlocker::dictionary::backend(999).is_err());
}

#[test]
fn bitlocker_targets_require_complete_source_revisions() {
    use transport::proto::meow::common::v1::SourceRevisionRef;
    for source_revision in [
        None,
        Some(SourceRevisionRef::default()),
        Some(SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: 0,
        }),
    ] {
        assert!(transport::bitlocker::target(bitlocker::VolumeRequest {
            source_revision,
            partition_index: 1
        })
        .is_err());
    }
    let request = bitlocker::VolumeRequest {
        source_revision: Some(SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: u64::MAX,
        }),
        partition_index: 1,
    };
    let decoded = bitlocker::VolumeRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let target = transport::bitlocker::target(decoded).unwrap();
    assert_eq!(target.source_revision.revision, u64::MAX);
}

#[test]
fn dictionary_absence_and_errors_remain_distinct() {
    let bytes = transport::bitlocker::dictionary::optional_response(Ok(None));
    let response = bitlocker::DictionaryOptionalResponse::decode(bytes.as_slice()).unwrap();
    let Some(bitlocker::dictionary_optional_response::Result::Value(value)) = response.result
    else {
        panic!("optional state required")
    };
    assert!(value.value.is_none());
    let bytes = transport::bitlocker::volume_response(Err(transport::CommandError::invalid_input(
        "Volume is required",
    )));
    let response = bitlocker::VolumeResponse::decode(bytes.as_slice()).unwrap();
    assert!(matches!(
        response.result,
        Some(bitlocker::volume_response::Result::Error(_))
    ));
}

#[test]
fn hex_status_keeps_the_catalog_revision_and_full_offset_range() {
    let reference = domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: u64::MAX,
            },
            "catalog",
        )
        .unwrap(),
        domain::FileEntryId("42".into()),
    )
    .unwrap();
    let bytes = transport::hex_search::start_response(Ok(domain::hex_search::HexSearchStatus {
        task_id: "task".into(),
        file_id: "ds:source:42".into(),
        phase: domain::hex_search::HexSearchPhase::Running,
        scanned_bytes: u64::MAX - 1,
        total_bytes: u64::MAX,
        matches: vec![9_007_199_254_740_993],
        truncated: false,
        error: None,
        file_ref: reference.clone(),
    }));
    let response = hex::StartSearchResponse::decode(bytes.as_slice()).unwrap();
    let Some(hex::start_search_response::Result::Value(value)) = response.result else {
        panic!("hex state required")
    };
    assert_eq!(value.matches, [9_007_199_254_740_993]);
    assert_eq!(value.total_bytes - value.scanned_bytes, 1);
    assert_eq!(
        transport::evidence_reference::from_proto(&value.file_ref.unwrap()).unwrap(),
        reference
    );
}
