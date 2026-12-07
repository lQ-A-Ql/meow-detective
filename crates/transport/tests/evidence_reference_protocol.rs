use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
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
        EvidenceRef::timeline(generation, TimelineEventId("42".into())).unwrap(),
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
