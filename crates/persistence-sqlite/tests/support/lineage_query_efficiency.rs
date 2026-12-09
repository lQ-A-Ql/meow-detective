use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use super::*;

#[test]
fn assertion_availability_queries_only_its_own_required_inputs() {
    let mut fixture = Fixture::new();
    let selected = fixture.fact("selected-assertion", Confidence::Candidate);
    fixture.publish(&selected);
    let reference = EvidenceRef::assertion(selected.identity().clone()).unwrap();
    let (available, initial_operations) = availability_operations(&mut fixture, &reference);
    assert!(available.is_available());
    for position in 0..160 {
        fixture.publish(&fixture.fact(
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
        &EvidenceRef::source_revision(fixture.parent.clone()).unwrap()
    );
}

fn availability_operations(
    fixture: &mut Fixture,
    reference: &EvidenceRef,
) -> (domain::evidence_lineage::EvidenceAvailability, u64) {
    let operations = Arc::new(AtomicU64::new(0));
    let counter = operations.clone();
    fixture
        .connection
        .progress_handler(
            1,
            Some(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
    let available = fixture.repo().availability(reference).unwrap();
    fixture
        .connection
        .progress_handler(0, None::<fn() -> bool>)
        .unwrap();
    (available, operations.load(Ordering::Relaxed))
}
