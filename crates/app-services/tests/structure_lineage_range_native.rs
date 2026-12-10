#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod structure_runtime_fixture;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceRef, EvidenceScope, ExecutionEvidenceLink, LineageDirection,
    LineageRelationKind, ReceiptRef, SupportGroup, SupportMember, SupportSemantics,
    VerificationClaim, VerificationKind,
};
use domain::structure::{
    ActivityState, ByteCoverage, ByteRange, ByteRangeSet, RunOwner, RunState, SourceCaptureRef,
    StructureGoal, StructureSubmission, TargetCoverage, TargetSelector, VerificationReceipt,
};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::{
        AdjacencyQuery, AssertionPublication, EvidenceLineageRepo, HeadExpectation,
        LineagePageRequest, LineageRepoError,
    },
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use structure_runtime::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution,
};
use structure_runtime::structure_runtime::{
    registered_source_seed, source_scope_id, ActivityDefinition,
};

use structure_runtime_fixture::Fixture;

struct CompletedActivity {
    work_key: String,
    definition: ActivityDefinition,
    receipt: VerificationReceipt,
}

fn bytes() -> Vec<u8> {
    (0..8192).map(|index| (index % 251) as u8).collect()
}

fn execute(fixture: &Fixture, capture: &SourceCaptureRef) -> (RunOwner, Vec<CompletedActivity>) {
    let mut request = fixture.request(vec![capture.clone()]);
    let seed = registered_source_seed(
        &fixture.connection,
        capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    request.targets = [(512, 1024), (4096, 2048)]
        .into_iter()
        .map(|(start, length)| TargetSelector::Block {
            view_id: seed.capability.view_id.clone(),
            range: ByteRange::new(start, length).unwrap(),
        })
        .collect();
    let created = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        &format!("lineage-native-{}", capture.source.source_id),
        None,
    )
    .unwrap();
    let owner = created.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let activities = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries;
    let receipts = StructureReceiptRepo::new(&fixture.connection);
    let completed = activities
        .into_iter()
        .map(|activity| {
            let registration = activity.registration;
            assert_eq!(registration.activity.state, ActivityState::Succeeded);
            let receipt_id = registration.activity.output_receipt.as_ref().unwrap();
            let StoredStructureReceipt::Range(receipt) =
                receipts.get_for_run(&owner, receipt_id).unwrap().unwrap()
            else {
                panic!("registered RAW execution must produce its native range receipt");
            };
            CompletedActivity {
                work_key: registration.activity.work_key,
                definition: serde_json::from_value(registration.definition).unwrap(),
                receipt,
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(completed.len(), 4);
    (owner, completed)
}

fn published(
    fixture: &Fixture,
    capture: &SourceCaptureRef,
    activity: &CompletedActivity,
) -> AssertionSemanticVersion {
    let reference = ReceiptRef::from_verification(&activity.receipt).unwrap();
    let repository = EvidenceLineageRepo::new(&fixture.connection);
    let subject = EvidenceRef::target(
        reference.generation().clone(),
        activity.definition.subject.identity().unwrap(),
    )
    .unwrap();
    let snapshot = repository.snapshot(&fixture.case_id.0).unwrap();
    let links = repository
        .adjacent(&AdjacencyQuery {
            subject: &subject,
            direction: LineageDirection::Reverse,
            relations: &[],
            snapshot: &snapshot,
            page: LineagePageRequest::default(),
        })
        .unwrap();
    let assertions = links
        .items
        .iter()
        .filter(|link| link.input.source() == Some(&capture.source))
        .map(|link| {
            repository
                .version(&fixture.case_id.0, link.assertion.version_id())
                .unwrap()
                .unwrap()
                .version
        })
        .filter(|version| version.definition().predicate == "verified-range")
        .collect::<Vec<_>>();
    assert_eq!(
        assertions.len(),
        1,
        "the successful activity must publish its verified-range source support"
    );
    let assertion = assertions.into_iter().next().unwrap();
    assert_eq!(assertion.definition().subject, subject);
    assert_eq!(assertion.definition().predicate, "verified-range");
    assertion
}

fn link(
    owner: &RunOwner,
    activity: &CompletedActivity,
    assertion: &AssertionSemanticVersion,
) -> ExecutionEvidenceLink {
    ExecutionEvidenceLink::new(
        EvidenceRef::assertion(assertion.identity().clone()).unwrap(),
        &owner.key.run_id,
        &activity.work_key,
        activity.receipt.attempt.clone(),
        VerificationClaim::new(
            ReceiptRef::from_verification(&activity.receipt).unwrap(),
            VerificationKind::ContentDigest,
            EvidenceScope::bytes(activity.receipt.ranges.clone()).unwrap(),
            None,
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn actual_raw_range_producers_and_completed_targets_automatically_publish_lineage() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let capture = fixture.source("lineage-native-raw", &bytes);
    let (owner, activities) = execute(&fixture, &capture);
    let repository = EvidenceLineageRepo::new(&fixture.connection);
    for activity in &activities {
        let selector_id = activity.definition.subject.identity().unwrap();
        assert_eq!(
            activity.receipt.target_fingerprint,
            format!(
                "source-revision:{}:{}",
                capture.source.source_id, capture.source.revision,
            )
        );
        assert_ne!(activity.receipt.target_fingerprint, selector_id);
        let range = activity.receipt.ranges.ranges()[0];
        assert_eq!(
            activity.receipt.output_sha256,
            infrastructure::hashing::sha256_bytes(
                &bytes[range.start() as usize..range.end() as usize],
            )
        );
        let assertion = published(&fixture, &capture, activity);
        let link = link(&owner, activity, &assertion);
        let stored = repository
            .executions(
                link.subject(),
                &repository.snapshot(&fixture.case_id.0).unwrap(),
                LineagePageRequest::default(),
            )
            .unwrap();
        assert!(stored.items.contains(&link));
        assert!(!repository.record_execution(&link, "system").unwrap());
        assert_eq!(
            repository
                .native_receipt(link.verification().receipt())
                .unwrap(),
            StoredStructureReceipt::Range(activity.receipt.clone())
        );
    }
    assert_eq!(
        fixture
            .connection
            .query_row(
                "SELECT COUNT(*) FROM execution_evidence_links AS link
                 JOIN lineage_evidence_refs AS subject
                    ON subject.case_id=link.case_id AND subject.ref_id=link.subject_ref_id
                 JOIN provenance_assertion_versions AS assertion
                    ON assertion.case_id=link.case_id
                    AND assertion.version_id=json_extract(subject.reference_json,'$.identity.versionId')
                 WHERE json_extract(assertion.version_json,'$.definition.predicate')='verified-range'",
                [],
                |row| row.get::<_, u64>(0),
            )
            .unwrap(),
        4
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Succeeded
    );
}

#[test]
fn actual_range_receipt_cannot_be_attached_to_a_different_successful_selector() {
    let fixture = Fixture::new();
    let capture = fixture.source("lineage-selector-check", &bytes());
    let (owner, activities) = execute(&fixture, &capture);
    let first = &activities[0];
    let different = activities
        .iter()
        .find(|activity| activity.definition.subject != first.definition.subject)
        .unwrap();
    let assertion = published(&fixture, &capture, first);
    let valid = link(&owner, first, &assertion);
    let wrong = ExecutionEvidenceLink::new(
        valid.subject().clone(),
        &owner.key.run_id,
        &different.work_key,
        first.receipt.attempt.clone(),
        valid.verification().clone(),
    )
    .unwrap();
    let repository = EvidenceLineageRepo::new(&fixture.connection);
    assert!(matches!(
        repository.record_execution(&wrong, "system"),
        Err(LineageRepoError::Binding(_))
    ));
    assert!(!repository.record_execution(&valid, "system").unwrap());
}

#[test]
fn actual_range_proof_rejects_unsupported_claim_scope_and_coverage() {
    let fixture = Fixture::new();
    let capture = fixture.source("lineage-range-check", &bytes());
    let (owner, activities) = execute(&fixture, &capture);
    let activity = &activities[0];
    let assertion = published(&fixture, &capture, activity);
    let valid = link(&owner, activity, &assertion);
    let range = activity.receipt.ranges.ranges()[0];
    let half = range.length() / 2;
    let first_half = ByteRange::new(range.start(), half).unwrap();
    let second_half = ByteRange::new(range.start() + half, range.length() - half).unwrap();
    let wrong_scope = VerificationClaim::new(
        valid.verification().receipt().clone(),
        VerificationKind::ContentDigest,
        EvidenceScope::bytes(
            ByteRangeSet::new(activity.receipt.ranges.target_size(), [first_half]).unwrap(),
        )
        .unwrap(),
        None,
    )
    .unwrap();
    let wrong_coverage = VerificationClaim::new(
        valid.verification().receipt().clone(),
        VerificationKind::RangeCoverage,
        valid.verification().scope().clone(),
        Some(TargetCoverage::Bytes(ByteCoverage {
            target_size: activity.receipt.ranges.target_size(),
            requested: vec![range],
            verified: vec![first_half],
            unknown: vec![second_half],
            native_holes: vec![],
            unreadable: vec![],
        })),
    )
    .unwrap();
    let repository = EvidenceLineageRepo::new(&fixture.connection);
    for claim in [wrong_scope, wrong_coverage] {
        let wrong = ExecutionEvidenceLink::new(
            valid.subject().clone(),
            &owner.key.run_id,
            &activity.work_key,
            activity.receipt.attempt.clone(),
            claim,
        )
        .unwrap();
        assert!(matches!(
            repository.record_execution(&wrong, "system"),
            Err(LineageRepoError::Binding(_))
        ));
    }
    assert!(!repository.record_execution(&valid, "system").unwrap());
}

#[test]
fn actual_range_execution_cannot_claim_an_independently_registered_source() {
    let fixture = Fixture::new();
    let first_capture = fixture.source("lineage-source-a", &bytes());
    let other_capture = fixture.source("lineage-source-b", b"independent original evidence");
    let (owner, activities) = execute(&fixture, &first_capture);
    let activity = &activities[0];
    let assertion = published(&fixture, &first_capture, activity);
    let mut definition = assertion.definition().clone();
    definition.logical_key = "unrelated-source-claim".into();
    let source = EvidenceRef::source_revision(other_capture.source.clone()).unwrap();
    definition.fixed_inputs = vec![source.clone()];
    definition.support_groups = vec![SupportGroup::new(
        definition.scope.clone(),
        SupportSemantics::AllRequired,
        vec![
            SupportMember::new(source, "unrelated-input", definition.scope.clone(), None).unwrap(),
        ],
    )
    .unwrap()];
    let unrelated = AssertionSemanticVersion::new(definition).unwrap();
    let repository = EvidenceLineageRepo::new(&fixture.connection);
    repository
        .publish(&AssertionPublication {
            version: &unrelated,
            relation: LineageRelationKind::RequiredInput,
            head: HeadExpectation::Absent,
            actor_id: "system",
            projections: &[],
        })
        .unwrap();
    assert!(matches!(
        repository.record_execution(&link(&owner, activity, &unrelated), "system"),
        Err(LineageRepoError::Binding(_)),
    ));
    assert!(!repository
        .record_execution(&link(&owner, activity, &assertion), "system")
        .unwrap());
}
