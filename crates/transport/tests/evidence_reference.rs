use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};
use prost::Message;
use transport::{
    evidence_reference::{
        file_from_proto, from_proto, to_proto, EvidenceReferenceDecodeError,
        EvidenceReferenceEncodeError,
    },
    proto::meow::{common::v1 as common, evidence::v1 as wire},
};

fn reference(revision: u64) -> EvidenceRef {
    EvidenceRef::file(
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "reference-case".into(),
                source_id: "reference-source".into(),
                revision,
            },
            "verified-catalog-identity",
        )
        .unwrap(),
        FileEntryId("local-file".into()),
    )
    .unwrap()
}

#[test]
fn file_reference_binary_round_trip_preserves_complete_identity() {
    for revision in [1, 9_007_199_254_740_993, u64::MAX] {
        let expected = reference(revision);
        let message = to_proto(&expected).unwrap();
        let decoded = wire::EvidenceRef::decode(message.encode_to_vec().as_slice()).unwrap();
        assert_eq!(from_proto(&decoded).unwrap(), expected);
        let json =
            transport::proto_json::to_value("meow.evidence.v1.EvidenceRef", &decoded).unwrap();
        assert_eq!(
            json["file"]["generation"]["sourceRevision"]["revision"],
            revision.to_string()
        );
        let decoded: wire::EvidenceRef =
            transport::proto_json::from_value("meow.evidence.v1.EvidenceRef", json).unwrap();
        assert_eq!(from_proto(&decoded).unwrap(), expected);
    }
}

#[test]
fn file_reference_rejects_missing_nested_identity() {
    let messages = [
        wire::EvidenceRef::default(),
        wire::EvidenceRef {
            target: Some(wire::evidence_ref::Target::File(
                wire::FileEvidenceRef::default(),
            )),
        },
        wire::EvidenceRef {
            target: Some(wire::evidence_ref::Target::File(wire::FileEvidenceRef {
                generation: Some(wire::GenerationRef {
                    source_revision: None,
                    generation: "catalog".into(),
                }),
                file_entry_id: "file".into(),
            })),
        },
    ];
    for message in messages {
        assert!(matches!(
            from_proto(&message),
            Err(EvidenceReferenceDecodeError::Incomplete)
        ));
    }
}

#[test]
fn file_reference_rejects_invalid_domain_identity() {
    for (case_id, source_id, revision, generation, local_id) in [
        ("", "source", 1, "catalog", "file"),
        ("case", "", 1, "catalog", "file"),
        ("case", "source", 0, "catalog", "file"),
        ("case", "source", 1, "", "file"),
        ("case", "source", 1, "catalog", ""),
    ] {
        let message = wire::EvidenceRef {
            target: Some(wire::evidence_ref::Target::File(wire::FileEvidenceRef {
                generation: Some(wire::GenerationRef {
                    source_revision: Some(common::SourceRevisionRef {
                        case_id: case_id.into(),
                        source_id: source_id.into(),
                        revision,
                    }),
                    generation: generation.into(),
                }),
                file_entry_id: local_id.into(),
            })),
        };
        assert!(matches!(
            from_proto(&message),
            Err(EvidenceReferenceDecodeError::Identity(_))
        ));
    }
}

#[test]
fn file_reference_adapter_rejects_other_evidence_kinds() {
    let source = EvidenceRef::source_revision(reference(1).source().unwrap().clone()).unwrap();
    let encoded = to_proto(&source).unwrap();
    assert_eq!(from_proto(&encoded).unwrap(), source);
    assert!(matches!(
        file_from_proto(&encoded),
        Err(EvidenceReferenceDecodeError::NotFile)
    ));
}

#[test]
fn conversion_direction_controls_the_error_category() {
    use domain::error::{ErrorCategory, ServiceErrorCategory};
    assert_eq!(
        EvidenceReferenceDecodeError::Incomplete.category(),
        ErrorCategory::Validation,
    );
    assert_eq!(
        EvidenceReferenceEncodeError::Incomplete.category(),
        ErrorCategory::Internal,
    );
    assert_eq!(
        EvidenceReferenceEncodeError::UnsupportedKind.category(),
        ErrorCategory::Internal,
    );
}
