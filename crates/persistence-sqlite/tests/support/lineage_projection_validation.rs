use super::*;
#[path = "lineage_projection_cache.rs"]
mod cache_tests;
#[path = "lineage_projection_recovery_efficiency.rs"]
mod recovery_efficiency;
#[path = "lineage_projection_session.rs"]
mod session_tests;
use persistence_sqlite::repositories::{
    evidence_lineage_repo::{
        ProjectionClaim, ProjectionExecutionAuthority, NATIVE_EXECUTION_PROJECTION,
    },
    structure_activity_repo::StructureActivityRepo,
};

struct ProjectionFixture {
    claim: ProjectionClaim,
    link: ExecutionEvidenceLink,
}

impl ProjectionFixture {
    fn new(fixture: &Fixture, name: &str) -> Self {
        Self::with_snapshot_checkpoint(fixture, name, None)
    }

    fn with_snapshot_checkpoint(fixture: &Fixture, name: &str, native_kind: Option<&str>) -> Self {
        let owner = running(&fixture.connection, name);
        let source = SourceRevisionRepo::new(&fixture.connection)
            .find_revision(&fixture.source)
            .unwrap()
            .unwrap();
        let (receipt, work_key) = metadata_receipt_with_checkpoint(
            fixture,
            &owner,
            ActivitySubject::Source {
                capture: SourceCaptureRef::new(fixture.source.clone(), source.acquisition_id)
                    .unwrap(),
            },
            native_kind,
        );
        let activity = StructureActivityRepo::new(&fixture.connection)
            .get("case-a", &owner.activity_run_id().unwrap(), &work_key)
            .unwrap()
            .unwrap();
        let verification = VerificationClaim::new(
            ReceiptRef::from_snapshot(&receipt).unwrap(),
            VerificationKind::MetadataAnalysis,
            EvidenceScope::subject(),
            None,
        )
        .unwrap();
        let base = fixture.fact(&format!("{name}-manifest"), Confidence::Candidate);
        let mut definition = base.definition().clone();
        definition.predicate = "sealed-native-execution-facts".into();
        definition.assessment_rule = "sealed-native-lineage-pages-v1".into();
        definition.payload = json!({
            "manifest":{
                "binding":{
                    "owner":owner,
                    "workKey":work_key,
                    "definitionSha256":activity.definition_sha256,
                    "receipt":verification.receipt(),
                },
                "verification":{
                    "kind":verification.kind(),
                    "scope":verification.scope(),
                    "coverage":null,
                },
            },
        });
        let version = AssertionSemanticVersion::new(definition).unwrap();
        let link = ExecutionEvidenceLink::new(
            EvidenceRef::assertion(version.identity().clone()).unwrap(),
            &owner.key.run_id,
            &work_key,
            receipt.attempt,
            verification,
        )
        .unwrap();
        let transaction = begin(&fixture.connection);
        let repository = EvidenceLineageRepo::new(&transaction);
        let published = repository
            .publish_in_transaction(
                &transaction,
                &AssertionPublication {
                    version: &version,
                    relation: LineageRelationKind::Observation,
                    head: HeadExpectation::Absent,
                    actor_id: "system",
                    projections: &[ProjectionRequest {
                        projection: NATIVE_EXECUTION_PROJECTION.into(),
                    }],
                },
            )
            .unwrap();
        repository
            .record_execution_in_transaction(&transaction, &link, "system")
            .unwrap();
        let claim = repository
            .claim_projection_in_transaction(
                &transaction,
                "case-a",
                &published.projection_intent_ids[0],
                "projection-validator",
                100,
                100_000,
            )
            .unwrap();
        transaction.commit().unwrap();
        Self { claim, link }
    }

    fn link(&self, version: &AssertionSemanticVersion) -> ExecutionEvidenceLink {
        ExecutionEvidenceLink::new(
            EvidenceRef::assertion(version.identity().clone()).unwrap(),
            self.link.run_id(),
            self.link.work_key(),
            self.link.attempt().clone(),
            self.link.verification().clone(),
        )
        .unwrap()
    }

    fn publish(
        &self,
        transaction: &Transaction<'_>,
        version: &AssertionSemanticVersion,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> Result<(), LineageRepoError> {
        EvidenceLineageRepo::new(transaction)
            .publish_projection_execution_in_transaction(
                transaction,
                &publication(
                    version,
                    LineageRelationKind::ContentDependency,
                    HeadExpectation::Absent,
                ),
                &self.link(version),
                None,
                authority,
            )
            .map(|_| ())
    }
}

#[test]
fn projection_dependency_validation_streams_more_than_the_public_query_budget() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "wide-projection-validation");
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let mut branches = Vec::new();
    for branch in 0..33 {
        let mut members = Vec::new();
        for position in 0..128 {
            let leaf = fixture.fact(
                &format!("wide-branch-{branch}-leaf-{position}"),
                Confidence::Candidate,
            );
            repository
                .publish_in_transaction(
                    &transaction,
                    &publication(
                        &leaf,
                        LineageRelationKind::ContentDependency,
                        HeadExpectation::Preserve,
                    ),
                )
                .unwrap();
            members.push(EvidenceRef::assertion(leaf.identity().clone()).unwrap());
        }
        let version = fact(
            &format!("wide-branch-{branch}"),
            EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
            members,
            Confidence::Candidate,
        );
        repository
            .publish_in_transaction(
                &transaction,
                &publication(
                    &version,
                    LineageRelationKind::ContentDependency,
                    HeadExpectation::Preserve,
                ),
            )
            .unwrap();
        branches.push(EvidenceRef::assertion(version.identity().clone()).unwrap());
    }
    transaction.commit().unwrap();
    let version = fact(
        "wide-projection-root",
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        branches,
        Confidence::Candidate,
    );
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let mut authority = repository
        .projection_execution_authority(&transaction, &projection.claim, 101, None)
        .unwrap();
    projection
        .publish(&transaction, &version, &mut authority)
        .unwrap();
    let link = projection.link(&version);
    assert_eq!(
        repository.execution_link("case-a", link.id()).unwrap(),
        Some(link)
    );
    drop(authority);
    transaction.commit().unwrap();
    assert_eq!(
        count(&fixture.connection, "provenance_assertion_versions"),
        33 * 129 + 2
    );
    assert!(matches!(
        fixture
            .repo()
            .availability(&EvidenceRef::assertion(version.identity().clone()).unwrap()),
        Err(LineageRepoError::Limit("availability references"))
    ));
}

#[test]
fn projection_dependency_validation_reuses_committed_pages_and_rechecks_changed_inputs() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "transaction-validation");
    let mut latest = None;
    let mut published = 0;
    let mut cache = None;
    for page in 0..3 {
        let transaction = begin(&fixture.connection);
        let repository = EvidenceLineageRepo::new(&transaction);
        let mut authority = repository
            .projection_execution_authority(&transaction, &projection.claim, 101, cache.take())
            .unwrap();
        for position in 0..12 {
            let mut inputs = vec![EvidenceRef::source_revision(fixture.parent.clone()).unwrap()];
            inputs.extend(latest.iter().cloned());
            let version = fact(
                &format!("page-{page}-assertion-{position}"),
                EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
                inputs,
                Confidence::Candidate,
            );
            projection
                .publish(&transaction, &version, &mut authority)
                .unwrap();
            latest = Some(EvidenceRef::assertion(version.identity().clone()).unwrap());
            published += 1;
        }
        cache = Some(
            authority
                .complete_page(
                    &fixture.connection,
                    &projection.claim,
                    &ProjectionProgress {
                        completed_items: page + 1,
                        cursor: Some(format!("page-{}", page + 1)),
                    },
                    4,
                    101,
                    100_000,
                )
                .unwrap(),
        );
        transaction.commit().unwrap();
    }
    assert_eq!(
        count(&fixture.connection, "provenance_assertion_versions"),
        published + 1
    );
    assert_eq!(
        count(&fixture.connection, "execution_evidence_links"),
        published + 1
    );
    let latest = latest.unwrap();
    assert!(fixture.repo().availability(&latest).unwrap().is_available());
    SourceRevisionRepo::new(&fixture.connection)
        .bind(
            "case-a",
            "parent-a",
            &content(b"replaced projection parent"),
            true,
        )
        .unwrap();
    let transaction = begin(&fixture.connection);
    assert!(EvidenceLineageRepo::new(&transaction)
        .projection_execution_authority(&transaction, &projection.claim, 102, cache)
        .is_err());
    transaction.commit().unwrap();
    assert_eq!(
        fixture.repo().availability(&latest).unwrap().gaps()[0].reason(),
        UnavailableReason::RevisionChanged
    );
}

#[test]
fn projection_dependency_validation_rejects_inputs_outside_its_receipt_atomically() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "foreign-dependency-validation");
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let mut authority = repository
        .projection_execution_authority(&transaction, &projection.claim, 101, None)
        .unwrap();
    let valid = fixture.fact("valid-projection-input", Confidence::Candidate);
    projection
        .publish(&transaction, &valid, &mut authority)
        .unwrap();
    let foreign = SourceRevisionRepo::new(&transaction)
        .current("case-a", "alternate-a")
        .unwrap()
        .0;
    let invalid = fact(
        "foreign-projection-input",
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        vec![EvidenceRef::source_revision(foreign).unwrap()],
        Confidence::Candidate,
    );
    let before = count(&transaction, "forensic_ledger");
    assert!(matches!(
        projection.publish(&transaction, &invalid, &mut authority),
        Err(LineageRepoError::Binding("execution fixed source inputs"))
    ));
    assert!(repository
        .version("case-a", invalid.identity().version_id())
        .unwrap()
        .is_none());
    assert_eq!(count(&transaction, "forensic_ledger"), before);
    let next = fact(
        "valid-after-rejection",
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        vec![EvidenceRef::assertion(valid.identity().clone()).unwrap()],
        Confidence::Candidate,
    );
    projection
        .publish(&transaction, &next, &mut authority)
        .unwrap();
    drop(authority);
    transaction.commit().unwrap();
}

#[test]
fn projection_dependency_validation_rejects_receipt_substitution_and_same_transaction_changes() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "bound-projection-validation");
    let independent = ProjectionFixture::new(&fixture, "independent-projection-validation");
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let mut authority = repository
        .projection_execution_authority(&transaction, &projection.claim, 101, None)
        .unwrap();
    let version = fixture.fact("bound-projection-input", Confidence::Candidate);
    assert!(matches!(
        independent.publish(&transaction, &version, &mut authority),
        Err(LineageRepoError::Binding("projection execution authority"))
    ));
    projection
        .publish(&transaction, &version, &mut authority)
        .unwrap();
    SourceRevisionRepo::new(&transaction)
        .bind(
            "case-a",
            "parent-a",
            &content(b"parent changed in transaction"),
            true,
        )
        .unwrap();
    let next = fact(
        "stale-projection-input",
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        vec![EvidenceRef::assertion(version.identity().clone()).unwrap()],
        Confidence::Candidate,
    );
    assert!(projection
        .publish(&transaction, &next, &mut authority)
        .is_err());
    assert!(repository
        .version("case-a", next.identity().version_id())
        .unwrap()
        .is_none());
    drop(authority);
    transaction.commit().unwrap();
}

#[test]
fn projection_dependency_validation_rechecks_completed_assertions_after_required_output_links_change(
) {
    for kind in ["file", "artifact"] {
        let fixture = Fixture::new();
        let projection = ProjectionFixture::new(&fixture, &format!("required-{kind}-links"));
        let transaction = begin(&fixture.connection);
        let repository = EvidenceLineageRepo::new(&transaction);
        let generation = projection
            .link
            .verification()
            .receipt()
            .generation()
            .clone();
        let output = match kind {
            "file" => {
                EvidenceRef::file(generation, domain::FileEntryId("source-a.raw".into())).unwrap()
            }
            "artifact" => {
                EvidenceRef::artifact(generation, domain::ArtifactId("source-metadata".into()))
                    .unwrap()
            }
            _ => unreachable!(),
        };
        let original = fact(
            "original-output-input",
            output.clone(),
            vec![EvidenceRef::source_revision(fixture.parent.clone()).unwrap()],
            Confidence::Candidate,
        );
        repository
            .publish_in_transaction(
                &transaction,
                &publication(
                    &original,
                    LineageRelationKind::ContentDependency,
                    HeadExpectation::Absent,
                ),
            )
            .unwrap();
        let mut authority = repository
            .projection_execution_authority(&transaction, &projection.claim, 101, None)
            .unwrap();
        let completed = fact(
            "completed-output-consumer",
            EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
            vec![EvidenceRef::assertion(original.identity().clone()).unwrap()],
            Confidence::Candidate,
        );
        projection
            .publish(&transaction, &completed, &mut authority)
            .unwrap();
        let completed_ref = EvidenceRef::assertion(completed.identity().clone()).unwrap();
        let completed_link = projection.link(&completed);
        assert_eq!(
            repository
                .execution_link("case-a", completed_link.id())
                .unwrap(),
            Some(completed_link.clone()),
        );
        let foreign = SourceRevisionRepo::new(&transaction)
            .current("case-a", "alternate-a")
            .unwrap()
            .0;
        let additional = fact(
            "additional-required-output-input",
            output,
            vec![EvidenceRef::source_revision(foreign.clone()).unwrap()],
            Confidence::Candidate,
        );
        repository
            .publish_in_transaction(
                &transaction,
                &publication(
                    &additional,
                    LineageRelationKind::RequiredInput,
                    HeadExpectation::Absent,
                ),
            )
            .unwrap();
        assert!(repository
            .availability(&completed_ref)
            .unwrap()
            .is_available());
        SourceRevisionRepo::new(&transaction)
            .bind(
                "case-a",
                "alternate-a",
                &content(b"changed additional required output input"),
                true,
            )
            .unwrap();
        let available = repository.availability(&completed_ref).unwrap();
        assert_eq!(available.gaps().len(), 1);
        assert_eq!(
            available.gaps()[0].subject(),
            &EvidenceRef::source_revision(foreign).unwrap(),
        );
        assert_eq!(
            available.gaps()[0].reason(),
            UnavailableReason::RevisionChanged,
        );
        let before = [
            count(&transaction, "provenance_assertion_versions"),
            count(&transaction, "evidence_support_links"),
            count(&transaction, "execution_evidence_links"),
            count(&transaction, "forensic_ledger"),
        ];
        let next = fact(
            "consumer-after-required-output-change",
            EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
            vec![completed_ref],
            Confidence::Candidate,
        );
        assert!(matches!(
            projection.publish(&transaction, &next, &mut authority),
            Err(LineageRepoError::StaleRevision),
        ));
        assert!(matches!(
            projection.publish(&transaction, &completed, &mut authority),
            Err(LineageRepoError::StaleRevision),
        ));
        assert!(repository
            .version("case-a", next.identity().version_id())
            .unwrap()
            .is_none());
        assert_eq!(
            [
                count(&transaction, "provenance_assertion_versions"),
                count(&transaction, "evidence_support_links"),
                count(&transaction, "execution_evidence_links"),
                count(&transaction, "forensic_ledger"),
            ],
            before,
        );
        assert_eq!(
            repository
                .execution_link("case-a", completed_link.id())
                .unwrap(),
            Some(completed_link),
        );
        drop(authority);
        transaction.commit().unwrap();
    }
}
