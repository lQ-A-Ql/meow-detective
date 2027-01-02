use super::*;

#[test]
fn expanded_history_is_charged_for_every_restored_reference() {
    use domain::{
        evidence_lineage::{GenerationRef, LineageRelationKind},
        structure::SourceRevisionRef,
        FileEntryId,
    };
    let generation = GenerationRef::new(
        SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: 1,
        },
        "a".repeat(64),
    )
    .unwrap();
    let file = EvidenceRef::file(generation, FileEntryId("f".repeat(4096))).unwrap();
    let output = ArchivedOutputAssertion {
        assertion: EvidenceRef::assertion(
            domain::evidence_lineage::AssertionIdentity::new(
                "case",
                "archive",
                format!("evidence-assertion-version-v1-{}", "b".repeat(64)),
            )
            .unwrap(),
        )
        .unwrap(),
        subject: EvidenceRef::artifact(
            file.generation().unwrap().clone(),
            domain::ArtifactId("result".into()),
        )
        .unwrap(),
        fixed_inputs: vec![file],
        relation: LineageRelationKind::ContentDependency,
        ledger_sequence: 1,
    };
    let cost = budget::output(&output);
    assert!(cost > 4096);
    let mut bytes = 0;
    for _ in 0..MAX_ROW_BYTES / cost {
        budget::charge(&mut bytes, cost).unwrap();
    }
    assert!(matches!(
        budget::charge(&mut bytes, cost),
        Err(Error::Limit(budget::EXPANSION_LIMIT))
    ));
}

#[test]
fn registration_replay_rejects_a_truncated_or_extended_spill() {
    let file = tempfile::tempfile().unwrap();
    let mut spill = VerifiedRegistration {
        file: RefCell::new(file),
        count: 1,
        execution: None,
        bytes: 4,
        digest: *blake3::hash(&[]).as_bytes(),
    };
    assert!(matches!(
        spill.visit_batches(&mut |_| panic!("no complete input")),
        Err(Error::Database(DbError::Io(error)))
            if error.kind() == std::io::ErrorKind::UnexpectedEof
    ));
    spill.count = 0;
    spill.file.borrow_mut().write_all(&[1]).unwrap();
    assert!(matches!(
        spill.visit_batches(&mut |_| panic!("empty input")),
        Err(Error::Conflict("archive registration spill"))
    ));
}
