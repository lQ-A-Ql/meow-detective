use domain::{
    carving::{CarvedArtifactPage, CarvedRange},
    digest::DigestResult,
    evidence_task::{CarvedArtifact, DigestAlgorithm, DigestScope, DigestStatus, EvidenceDigest},
    structure::SourceRevisionRef,
};
use prost::Message;
use transport::proto::meow::{carving::actions::v1 as carving, digest::v1 as digest};

#[test]
fn carved_ranges_keep_exact_bytes_and_full_width_addresses() {
    let bytes = (0..=255).collect::<Vec<u8>>();
    let encoded = transport::carving_actions::range_response(Ok(CarvedRange {
        artifact_id: "ds:source:carved-png:artifact".into(),
        offset: u64::MAX,
        bytes: bytes.clone(),
        eof: true,
    }));
    assert!(encoded.len() < bytes.len() + 64);
    let response = carving::ReadCarvedArtifactRangeResponse::decode(encoded.as_slice()).unwrap();
    let Some(carving::read_carved_artifact_range_response::Result::Value(range)) = response.result
    else {
        panic!("expected carved bytes");
    };
    assert_eq!(range.offset, u64::MAX);
    assert_eq!(range.bytes, bytes);
    assert!(range.eof);
}

#[test]
fn carving_pages_reuse_the_task_artifact_with_source_identity_and_binary_digest() {
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    let artifact = CarvedArtifact {
        artifact_id: "ds:source:carved-png:artifact".into(),
        source_revision: source,
        input_fingerprint: "png-validator:metadata-fingerprint".into(),
        view: "logicalDisk".into(),
        offset: 9_007_199_254_740_993,
        length: u64::MAX,
        sha256: hex::encode([0x9c; 32]),
        validator_version: "png-validator".into(),
    };
    let encoded = transport::carving_actions::search_response(Ok(CarvedArtifactPage {
        items: vec![artifact],
        next_cursor: Some("cursor".into()),
    }));
    let response = carving::SearchCarvedArtifactsResponse::decode(encoded.as_slice()).unwrap();
    let Some(carving::search_carved_artifacts_response::Result::Value(page)) = response.result
    else {
        panic!("expected carved artifact page");
    };
    let artifact = &page.items[0];
    let source = artifact.source_revision.as_ref().unwrap();
    assert_eq!((&*source.case_id, &*source.source_id), ("case", "source"));
    assert_eq!(source.revision, u64::MAX);
    assert_eq!(artifact.offset, 9_007_199_254_740_993);
    assert_eq!(artifact.length, u64::MAX);
    assert_eq!(artifact.sha256, [0x9c; 32]);
    assert_eq!(
        artifact.input_fingerprint,
        "png-validator:metadata-fingerprint"
    );
    assert_eq!(page.next_cursor.as_deref(), Some("cursor"));
}

#[test]
fn digest_history_preserves_a_nonnumeric_input_fingerprint_and_native_byte_length() {
    let fingerprint = "b0c19076499f87a6".repeat(4);
    let encoded = transport::digest_results::response(Ok(vec![DigestResult {
        digest: EvidenceDigest {
            scope: DigestScope::File,
            algorithm: DigestAlgorithm::Sha256,
            value: "f".repeat(64),
            byte_length: u64::MAX,
            status: DigestStatus::Completed,
        },
        input_fingerprint: fingerprint.clone(),
        stale: true,
    }]));
    let response = digest::ListDigestResultsResponse::decode(encoded.as_slice()).unwrap();
    let Some(digest::list_digest_results_response::Result::Value(values)) = response.result else {
        panic!("expected digest history");
    };
    let result = &values.results[0];
    assert_eq!(result.input_fingerprint, fingerprint);
    assert!(result.stale);
    let digest = result.digest.as_ref().unwrap();
    assert_eq!(digest.byte_length, u64::MAX);
    assert_eq!(digest.scope, digest::DigestScope::File as i32);
    assert_eq!(digest.algorithm, digest::DigestAlgorithm::Sha256 as i32);
}

#[test]
fn carving_and_digest_requests_reject_another_case() {
    assert!(transport::carving_actions::range_request(
        carving::ReadCarvedArtifactRangeRequest {
            case_id: "other".into(),
            artifact_id: "ds:source:artifact".into(),
            offset: u64::MAX,
            length: 1,
        },
        "case",
    )
    .is_err());
    assert!(transport::digest_results::request(
        digest::ListDigestResultsRequest {
            case_id: "other".into(),
            data_source_id: "source".into(),
            file_ref: None,
            partition_index: None,
        },
        "case",
    )
    .is_err());
}
