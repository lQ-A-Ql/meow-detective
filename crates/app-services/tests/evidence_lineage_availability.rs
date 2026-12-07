#[path = "support/evidence_lineage_query_fixture.rs"]
mod fixture;

use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceRef, ExecutionEvidenceLink, LineageEntry, UnavailableReason,
};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    AssertionPublication, EvidenceLineageRepo, HeadExpectation, LineageRepoError,
};
use persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt;
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use structure_runtime::evidence_lineage_service::EvidenceLineageService;

#[test]
fn actual_read_facts_report_parser_and_policy_changes_without_rewriting_history() {
    let fixture = fixture::Fixture::new();
    let service = EvidenceLineageService::new();
    let original = &fixture.facts[0];
    let StoredStructureReceipt::Range(receipt) = &fixture.receipts[0] else {
        panic!("registered source execution must retain a range receipt");
    };
    assert_eq!(original.definition().policy_version, receipt.policy_version,);
    assert_eq!(
        original.definition().policy_version,
        evidence_access::structure_access::REGISTERED_READ_POLICY,
    );
    let active = fixture.active();
    let original_reference = EvidenceRef::assertion(original.identity().clone()).unwrap();
    let current = service
        .get(
            &active,
            &fixture::request(&original_reference),
            transport::lineage::sizing(),
        )
        .unwrap();
    let availability = current
        .entries
        .iter()
        .find_map(|entry| match entry {
            LineageEntry::Node {
                reference,
                availability,
                ..
            } if reference == &original_reference => Some(availability),
            _ => None,
        })
        .unwrap();
    assert!(availability.is_available(), "{availability:?}");
    for reason in [
        UnavailableReason::ParserChanged,
        UnavailableReason::PolicyChanged,
    ] {
        let mut definition = original.definition().clone();
        definition.logical_key = format!("installed-evaluator-{reason:?}");
        if reason == UnavailableReason::ParserChanged {
            definition.parser_version = "retired-parser-version".into();
        } else {
            definition.policy_version = "retired-policy-version".into();
        }
        let retired = AssertionSemanticVersion::new(definition).unwrap();
        let repo = EvidenceLineageRepo::new(&fixture.runtime.connection);
        repo.publish(&AssertionPublication {
            version: &retired,
            relation: domain::evidence_lineage::LineageRelationKind::Observation,
            head: HeadExpectation::Absent,
            actor_id: "system",
            projections: &[],
        })
        .unwrap();
        let reference = EvidenceRef::assertion(retired.identity().clone()).unwrap();
        let active = fixture.active();
        let page = service
            .get(
                &active,
                &fixture::request(&reference),
                transport::lineage::sizing(),
            )
            .unwrap();
        let available = page
            .entries
            .iter()
            .find_map(|entry| match entry {
                LineageEntry::Node {
                    reference: subject,
                    availability,
                    ..
                } if subject == &reference => Some(availability),
                _ => None,
            })
            .unwrap();
        assert!(available.gaps().iter().any(|gap| gap.reason() == reason));
        assert_eq!(
            repo.version(reference.case_id(), retired.identity().version_id())
                .unwrap()
                .unwrap()
                .version,
            retired
        );
        assert_eq!(
            repo.version(
                original.identity().case_id(),
                original.identity().version_id()
            )
            .unwrap()
            .unwrap()
            .version,
            *original
        );
    }
}

#[test]
fn activity_scheduling_policy_cannot_replace_the_actual_read_proof_policy() {
    let fixture = fixture::Fixture::new();
    let original = &fixture.facts[0];
    let link = &fixture.links[0];
    let activity = StructureRunRepo::new(&fixture.runtime.connection)
        .get_activity(
            &domain::structure::RunKey {
                case_id: link.subject().case_id().into(),
                run_id: link.run_id().into(),
            },
            &link.attempt().attempt_id,
            link.work_key(),
        )
        .unwrap()
        .unwrap();
    let activity: structure_runtime::structure_runtime::ActivityDefinition =
        serde_json::from_value(activity.registration.definition).unwrap();
    let StoredStructureReceipt::Range(receipt) = &fixture.receipts[0] else {
        panic!("registered source execution must retain a range receipt");
    };
    assert_eq!(original.definition().policy_version, receipt.policy_version);
    assert_ne!(activity.work.policy_version, receipt.policy_version);
    let mut definition = original.definition().clone();
    definition.logical_key = "activity-policy-is-not-a-read-policy".into();
    definition.policy_version = activity.work.policy_version;
    let invalid = AssertionSemanticVersion::new(definition).unwrap();
    let repository = EvidenceLineageRepo::new(&fixture.runtime.connection);
    repository
        .publish(&AssertionPublication {
            version: &invalid,
            relation: domain::evidence_lineage::LineageRelationKind::Observation,
            head: HeadExpectation::Absent,
            actor_id: "system",
            projections: &[],
        })
        .unwrap();
    let reference = EvidenceRef::assertion(invalid.identity().clone()).unwrap();
    let invalid_link = ExecutionEvidenceLink::new(
        reference.clone(),
        link.run_id(),
        link.work_key(),
        link.attempt().clone(),
        link.verification().clone(),
    )
    .unwrap();
    assert!(matches!(
        repository.record_execution(&invalid_link, "system"),
        Err(LineageRepoError::Binding(
            "assertion verification scope or policy"
        )),
    ));
    assert!(repository
        .execution_link(reference.case_id(), invalid_link.id())
        .unwrap()
        .is_none());
    let page = EvidenceLineageService::new()
        .get(
            &fixture.active(),
            &fixture::request(&reference),
            transport::lineage::sizing(),
        )
        .unwrap();
    let availability = page
        .entries
        .iter()
        .find_map(|entry| match entry {
            LineageEntry::Node {
                reference: subject,
                availability,
                ..
            } if subject == &reference => Some(availability),
            _ => None,
        })
        .unwrap();
    assert!(availability.gaps().iter().any(|gap| {
        gap.subject() == &reference && gap.reason() == UnavailableReason::PolicyChanged
    }));
    assert_eq!(
        repository
            .version(
                original.identity().case_id(),
                original.identity().version_id()
            )
            .unwrap()
            .unwrap()
            .version,
        *original,
    );
}
