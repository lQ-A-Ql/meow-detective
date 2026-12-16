use std::sync::{atomic::AtomicU64, Arc};

use super::*;

#[test]
fn assertion_availability_queries_only_its_own_required_inputs() {
    let mut fixture = Fixture::new();
    let selected = fixture
        .facts
        .fact("selected-assertion", Confidence::Candidate);
    fixture.publish(&selected);
    let reference = EvidenceRef::assertion(selected.identity().clone()).unwrap();
    let (available, initial_operations) = availability_operations(&mut fixture, &reference);
    assert!(available.is_available());
    for position in 0..160 {
        fixture.publish(&fixture.facts.fact(
            &format!("independent-assertion-{position}"),
            Confidence::Candidate,
        ));
    }
    let (available, later_operations) = availability_operations(&mut fixture, &reference);
    assert!(available.is_available());
    assert!(
        later_operations <= initial_operations + 512,
        "initial={initial_operations}, later={later_operations}"
    );
    SourceRevisionRepo::new(&fixture.connection)
        .bind(
            "case-a",
            "parent-a",
            &content(b"changed required input"),
            true,
        )
        .unwrap();
    let (available, _) = availability_operations(&mut fixture, &reference);
    assert_eq!(available.gaps().len(), 1);
    assert_eq!(
        available.gaps()[0].reason(),
        UnavailableReason::RevisionChanged
    );
    assert_eq!(
        available.gaps()[0].subject(),
        &EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()
    );
}

#[test]
fn necessary_cycle_validation_does_not_scan_unrelated_subject_links() {
    let mut fixture = Fixture::new();
    fixture.publish(
        &fixture
            .facts
            .fact("cycle-check-initialization", Confidence::Candidate),
    );
    let first = fixture
        .facts
        .fact("initial-cycle-check", Confidence::Candidate);
    let initial_operations = publication_operations(&mut fixture, &first);
    for position in 0..256 {
        fixture.publish(&fixture.facts.fact(
            &format!("unrelated-cycle-check-{position}"),
            Confidence::Candidate,
        ));
    }
    let last = fixture
        .facts
        .fact("final-cycle-check", Confidence::Candidate);
    let later_operations = publication_operations(&mut fixture, &last);
    assert!(
        later_operations <= initial_operations + 512,
        "initial={initial_operations}, later={later_operations}"
    );
    let reverse = fact(
        "cycle-back-to-source",
        EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap(),
        vec![EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap()],
        Confidence::Candidate,
    );
    let count_before = count(&fixture.connection, LineageRows::AssertionVersions);
    assert!(matches!(
        fixture.repo().publish(&publication(
            &reverse,
            LineageRelationKind::RequiredInput,
            HeadExpectation::Absent,
        )),
        Err(LineageRepoError::Binding("necessary dependency cycle"))
    ));
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        count_before
    );
    assert!(fixture
        .repo()
        .version("case-a", reverse.identity().version_id())
        .unwrap()
        .is_none());
}

#[test]
fn file_availability_does_not_scan_unrelated_assertion_versions() {
    let mut fixture = Fixture::new();
    let owner = running(&fixture.connection, "file-output-availability");
    let subject = ActivitySubject::Source {
        capture: SourceCaptureRef::new(
            fixture.facts.source.clone(),
            content(b"source").acquisition_id,
        )
        .unwrap(),
    };
    let (receipt, _) = metadata_receipt(&mut fixture, &owner, subject);
    let reference = ReceiptRef::from_snapshot(&receipt).unwrap();
    fixture.repo().record_receipt(&reference).unwrap();
    let file = EvidenceRef::file(
        reference.generation().clone(),
        domain::FileEntryId("source-a.raw".into()),
    )
    .unwrap();
    let selected = fact(
        "selected-file-output",
        file.clone(),
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    fixture.publish(&selected);
    let (available, initial_operations) = availability_operations(&mut fixture, &file);
    assert!(available.is_available());
    for position in 0..160 {
        fixture.publish(&fixture.facts.fact(
            &format!("unrelated-file-history-{position}"),
            Confidence::Candidate,
        ));
    }
    let (available, later_operations) = availability_operations(&mut fixture, &file);
    assert!(available.is_available());
    assert!(
        later_operations <= initial_operations + 512,
        "initial={initial_operations}, later={later_operations}"
    );
    let evaluated = std::cell::Cell::new(0);
    assert!(fixture
        .repo()
        .availability_with(&file, |check| {
            if let domain::evidence_lineage::AvailabilityCheck::Assertion(definition) = check {
                assert_eq!(definition, selected.definition());
                evaluated.set(evaluated.get() + 1);
            }
            None
        })
        .unwrap()
        .is_available());
    assert_eq!(evaluated.get(), 1);
    SourceRevisionRepo::new(&fixture.connection)
        .bind(
            "case-a",
            "parent-a",
            &content(b"changed file dependency"),
            true,
        )
        .unwrap();
    let (available, _) = availability_operations(&mut fixture, &file);
    assert_eq!(available.gaps().len(), 1);
    assert_eq!(
        available.gaps()[0].subject(),
        &EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()
    );
    assert_eq!(
        available.gaps()[0].reason(),
        UnavailableReason::RevisionChanged
    );
}

fn publication_operations(fixture: &mut Fixture, version: &AssertionSemanticVersion) -> u64 {
    let operations = begin_counting(&mut fixture.connection);
    fixture.publish(version);
    finish_counting(&mut fixture.connection, &operations)
}

fn availability_operations(
    fixture: &mut Fixture,
    reference: &EvidenceRef,
) -> (domain::evidence_lineage::EvidenceAvailability, u64) {
    let operations = begin_counting(&mut fixture.connection);
    let available = fixture.repo().availability(reference).unwrap();
    let count = finish_counting(&mut fixture.connection, &operations);
    (available, count)
}

pub(super) fn begin_counting(session: &mut CaseWriteSession) -> Arc<AtomicU64> {
    lineage_fixtures::begin_counting(session)
}

pub(super) fn finish_counting(session: &mut CaseWriteSession, operations: &AtomicU64) -> u64 {
    lineage_fixtures::finish_counting(session, operations)
}
