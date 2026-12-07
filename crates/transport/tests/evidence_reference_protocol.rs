use domain::{
    evidence_lineage::{AssertionIdentity, EvidenceRef, GenerationRef, ReceiptKind, ReceiptRef},
    structure::SourceRevisionRef,
    ArtifactId, FileEntryId, TimelineEventId,
};
use prost::Message;
use transport::{evidence_reference, proto::meow::evidence::v1 as wire};

#[test]
fn all_record_references_preserve_kind_source_revision_generation_and_local_id() {
    let generation = GenerationRef::new(
        SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: u64::MAX,
        },
        "generation",
    )
    .unwrap();
    for reference in [
        EvidenceRef::file(generation.clone(), FileEntryId("42".into())).unwrap(),
        EvidenceRef::artifact(generation.clone(), ArtifactId("42".into())).unwrap(),
        EvidenceRef::timeline(generation.clone(), TimelineEventId("42".into())).unwrap(),
        EvidenceRef::target(generation.clone(), "42").unwrap(),
        EvidenceRef::source_revision(generation.source_revision().clone()).unwrap(),
        EvidenceRef::finding(generation.clone(), "42").unwrap(),
        EvidenceRef::report(generation.clone(), "42").unwrap(),
        EvidenceRef::observation(
            generation.source_revision().clone(),
            domain::structure::ObservationId("observation".into()),
        )
        .unwrap(),
        EvidenceRef::object_version(
            "case",
            domain::structure::ObjectVersionId("object-version".into()),
        )
        .unwrap(),
        EvidenceRef::assertion(
            AssertionIdentity::new(
                "case",
                "key",
                format!("evidence-assertion-version-v1-{}", "a".repeat(64)),
            )
            .unwrap(),
        )
        .unwrap(),
        EvidenceRef::receipt(
            ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), "receipt").unwrap(),
        )
        .unwrap(),
    ] {
        let value = evidence_reference::to_proto(&reference).unwrap();
        let decoded = wire::EvidenceRef::decode(value.encode_to_vec().as_slice()).unwrap();
        assert_eq!(evidence_reference::from_proto(&decoded).unwrap(), reference);
        assert_eq!(
            evidence_reference::file_from_proto(&decoded).is_ok(),
            reference.kind() == domain::evidence_lineage::EvidenceKind::File
        );
    }
}

#[test]
fn incomplete_reference_cannot_be_accepted_as_a_file_or_record() {
    let empty = wire::EvidenceRef::default();
    assert!(evidence_reference::from_proto(&empty).is_err());
    assert!(evidence_reference::file_from_proto(&empty).is_err());
    let missing_generation = wire::EvidenceRef {
        target: Some(wire::evidence_ref::Target::Artifact(
            wire::ArtifactEvidenceRef {
                generation: None,
                artifact_id: "42".into(),
            },
        )),
    };
    assert!(evidence_reference::from_proto(&missing_generation).is_err());
}
