#[path = "support/evidence_lineage_query_fixture.rs"]
mod fixture;

use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceAvailability, EvidenceRef, UnavailableReason,
};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    AssertionPublication, EvidenceLineageRepo, HeadExpectation,
};
use structure_runtime::evidence_lineage_service::EvidenceLineageService;
use transport::dto::evidence_lineage::EvidenceLineageEntryDto;

#[test]
fn actual_read_facts_report_parser_and_policy_changes_without_rewriting_history() {
    let fixture = fixture::Fixture::new();
    let service = EvidenceLineageService::new();
    let original = &fixture.facts[0];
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
        let page = service.get(&active, &fixture::request(&reference)).unwrap();
        let available = page
            .entries
            .iter()
            .find_map(|entry| match entry {
                EvidenceLineageEntryDto::Node {
                    reference_json,
                    availability_json,
                    ..
                } if *reference_json == serde_json::to_string(&reference).unwrap() => {
                    Some(serde_json::from_str::<EvidenceAvailability>(availability_json).unwrap())
                }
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
