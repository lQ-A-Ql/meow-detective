use super::*;
#[path = "lineage_projection_cache.rs"]
mod cache_tests;
#[path = "lineage_projection_recovery_efficiency.rs"]
mod recovery_efficiency;
#[path = "lineage_projection_session.rs"]
mod session_tests;
use persistence_sqlite::{
    repositories::{
        ExecutionBinding, PreparedProjectionBatch, ProjectionClaim, ProjectionExecutionAuthority,
        SealedLineageCursor, SealedLineageFact, SealedLineagePage, SnapshotExecutionEvidence,
        StructureActivityRepo, VerifiedLineagePage, NATIVE_EXECUTION_PROJECTION,
    },
    CaseWriteTx,
};

struct ProjectionFixture {
    claim: ProjectionClaim,
    link: ExecutionEvidenceLink,
    binding: ExecutionBinding,
}

impl ProjectionFixture {
    fn new(fixture: &mut Fixture, name: &str) -> Self {
        Self::with_snapshot_checkpoint(fixture, name, None)
    }

    fn with_snapshot_checkpoint(
        fixture: &mut Fixture,
        name: &str,
        native_kind: Option<&str>,
    ) -> Self {
        let owner = running(&fixture.connection, name);
        let source = SourceRevisionRepo::new(&fixture.connection)
            .find_revision(&fixture.facts.source)
            .unwrap()
            .unwrap();
        let capture =
            SourceCaptureRef::new(fixture.facts.source.clone(), source.acquisition_id).unwrap();
        let (receipt, work_key) = metadata_receipt_with_checkpoint(
            fixture,
            &owner,
            ActivitySubject::Source { capture },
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
        let base = fixture
            .facts
            .fact(&format!("{name}-manifest"), Confidence::Candidate);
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
        let claim = fixture
            .connection
            .with_immediate_tx::<_, LineageRepoError>(|transaction| {
                let repository = EvidenceLineageRepo::new(transaction);
                let published = repository.publish_in_transaction(
                    transaction,
                    &AssertionPublication {
                        version: &version,
                        relation: LineageRelationKind::Observation,
                        head: HeadExpectation::Absent,
                        actor_id: "system",
                        projections: &[ProjectionRequest {
                            projection: NATIVE_EXECUTION_PROJECTION.into(),
                        }],
                    },
                )?;
                repository.record_execution_in_transaction(transaction, &link, "system")?;
                repository.claim_projection_in_transaction(
                    transaction,
                    "case-a",
                    &published.projection_intent_ids[0],
                    "projection-validator",
                    100,
                    100_000,
                )
            })
            .unwrap();
        let binding = ExecutionBinding::new(
            owner,
            work_key,
            activity.definition_sha256,
            link.verification().receipt().clone(),
        );
        Self {
            claim,
            link,
            binding,
        }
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

    fn batch(
        &self,
        facts: Vec<(AssertionSemanticVersion, LineageRelationKind)>,
    ) -> PreparedProjectionBatch {
        let len = facts.len();
        let page = facts
            .into_iter()
            .map(|(version, relation)| SealedLineageFact {
                version,
                relation,
                verification: self.link.verification().kind(),
                coverage: None,
                record: None,
            })
            .collect();
        let verified = verified_page(page);
        PreparedProjectionBatch::prepare_serial(&verified, &self.binding, 0..len, 4 * 1024 * 1024)
            .unwrap()
    }

    fn publish(
        &self,
        transaction: &CaseWriteTx<'_>,
        version: &AssertionSemanticVersion,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> Result<(), LineageRepoError> {
        self.publish_batch(
            transaction,
            vec![(version.clone(), LineageRelationKind::ContentDependency)],
            None,
            authority,
        )
    }

    fn publish_batch(
        &self,
        transaction: &CaseWriteTx<'_>,
        facts: Vec<(AssertionSemanticVersion, LineageRelationKind)>,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> Result<(), LineageRepoError> {
        let batch = self.batch(facts);
        EvidenceLineageRepo::new(transaction).publish_prepared_projection_in_page(
            transaction,
            &batch,
            "system",
            evidence,
            authority,
        )
    }
}

fn verified_page(facts: Vec<SealedLineageFact>) -> VerifiedLineagePage {
    let page = SealedLineagePage {
        binding_blake3: "a".repeat(64),
        index: 0,
        previous: None,
        facts,
    };
    let bytes = serde_json::to_vec(&page).unwrap();
    let cursor = SealedLineageCursor {
        index: 0,
        page_blake3: blake3::hash(&bytes).to_hex().to_string(),
    };
    VerifiedLineagePage::decode(
        &bytes,
        &cursor,
        &page.binding_blake3,
        1,
        page.facts.len() as u32,
        bytes.len() as u64,
        std::num::NonZeroUsize::MIN,
    )
    .unwrap()
}

#[test]
fn projection_dependency_validation_streams_more_than_the_public_query_budget() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "wide-projection-validation");
    let branches = fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            let repository = EvidenceLineageRepo::new(transaction);
            let mut branches = Vec::new();
            for branch in 0..33 {
                let mut members = Vec::new();
                for position in 0..128 {
                    let leaf = fixture.facts.fact(
                        &format!("wide-branch-{branch}-leaf-{position}"),
                        Confidence::Candidate,
                    );
                    repository
                        .publish_in_transaction(
                            transaction,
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
                    EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
                    members,
                    Confidence::Candidate,
                );
                repository
                    .publish_in_transaction(
                        transaction,
                        &publication(
                            &version,
                            LineageRelationKind::ContentDependency,
                            HeadExpectation::Preserve,
                        ),
                    )
                    .unwrap();
                branches.push(EvidenceRef::assertion(version.identity().clone()).unwrap());
            }
            Ok(branches)
        })
        .unwrap();
    let version = fact(
        "wide-projection-root",
        EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
        branches,
        Confidence::Candidate,
    );
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            let repository = EvidenceLineageRepo::new(transaction);
            let mut authority = repository
                .projection_execution_authority(transaction, &projection.claim, 101, None)
                .unwrap();
            projection
                .publish(transaction, &version, &mut authority)
                .unwrap();
            let link = projection.link(&version);
            assert_eq!(
                repository.execution_link("case-a", link.id()).unwrap(),
                Some(link)
            );
            drop(authority);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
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
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "transaction-validation");
    let mut latest = None;
    let mut published = 0;
    let mut cache = None;
    for page in 0..3 {
        cache = Some(
            fixture
                .connection
                .with_immediate_tx::<_, LineageRepoError>(|transaction| {
                    let repository = EvidenceLineageRepo::new(transaction);
                    let mut authority = repository
                        .projection_execution_authority(
                            transaction,
                            &projection.claim,
                            101,
                            cache.take(),
                        )
                        .unwrap();
                    for position in 0..12 {
                        let mut inputs =
                            vec![
                                EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()
                            ];
                        inputs.extend(latest.iter().cloned());
                        let version = fact(
                            &format!("page-{page}-assertion-{position}"),
                            EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
                            inputs,
                            Confidence::Candidate,
                        );
                        projection
                            .publish(transaction, &version, &mut authority)
                            .unwrap();
                        latest = Some(EvidenceRef::assertion(version.identity().clone()).unwrap());
                        published += 1;
                    }
                    authority.complete_page(
                        transaction,
                        &projection.claim,
                        &ProjectionProgress {
                            completed_items: page + 1,
                            cursor: Some(format!("page-{}", page + 1)),
                        },
                        4,
                        101,
                        100_000,
                    )
                })
                .unwrap(),
        );
    }
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        published + 1
    );
    assert_eq!(
        count(&fixture.connection, LineageRows::ExecutionLinks),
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
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            assert!(EvidenceLineageRepo::new(transaction)
                .projection_execution_authority(transaction, &projection.claim, 102, cache)
                .is_err());
            Ok(())
        })
        .unwrap();
    assert_eq!(
        fixture.repo().availability(&latest).unwrap().gaps()[0].reason(),
        UnavailableReason::RevisionChanged
    );
}

#[test]
fn projection_dependency_validation_rejects_inputs_outside_its_receipt_atomically() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "foreign-dependency-validation");
    let valid = fixture
        .facts
        .fact("valid-projection-input", Confidence::Candidate);
    let foreign = SourceRevisionRepo::new(&fixture.connection)
        .current("case-a", "alternate-a")
        .unwrap()
        .0;
    let invalid = fact(
        "foreign-projection-input",
        EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
        vec![EvidenceRef::source_revision(foreign).unwrap()],
        Confidence::Candidate,
    );
    let before = count(&fixture.connection, LineageRows::Ledger);
    with_rollback(&mut fixture.connection, |transaction| {
        let repository = EvidenceLineageRepo::new(transaction);
        let mut authority = repository
            .projection_execution_authority(transaction, &projection.claim, 101, None)
            .unwrap();
        projection
            .publish(transaction, &valid, &mut authority)
            .unwrap();
        assert!(matches!(
            projection.publish(transaction, &invalid, &mut authority),
            Err(LineageRepoError::Binding("execution fixed source inputs"))
        ));
        assert!(matches!(
            authority.complete_page(
                transaction,
                &projection.claim,
                &ProjectionProgress {
                    completed_items: 1,
                    cursor: None,
                },
                1,
                101,
                100_000,
            ),
            Err(LineageRepoError::Binding(
                "partial projection write must roll back"
            ))
        ));
        Ok(())
    });
    assert!(fixture
        .repo()
        .version("case-a", valid.identity().version_id())
        .unwrap()
        .is_none());
    assert!(fixture
        .repo()
        .version("case-a", invalid.identity().version_id())
        .unwrap()
        .is_none());
    assert_eq!(count(&fixture.connection, LineageRows::Ledger), before);
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            let repository = EvidenceLineageRepo::new(transaction);
            let mut authority = repository
                .projection_execution_authority(transaction, &projection.claim, 101, None)
                .unwrap();
            projection
                .publish(transaction, &valid, &mut authority)
                .unwrap();
            let next = fact(
                "valid-after-rejection",
                EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
                vec![EvidenceRef::assertion(valid.identity().clone()).unwrap()],
                Confidence::Candidate,
            );
            projection
                .publish(transaction, &next, &mut authority)
                .unwrap();
            drop(authority);
            Ok(())
        })
        .unwrap();
}

#[test]
fn projection_dependency_validation_rejects_receipt_substitution_and_same_transaction_changes() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "bound-projection-validation");
    let independent = ProjectionFixture::new(&mut fixture, "independent-projection-validation");
    let version = fixture
        .facts
        .fact("bound-projection-input", Confidence::Candidate);
    with_rollback(&mut fixture.connection, |transaction| {
        let repository = EvidenceLineageRepo::new(transaction);
        let mut authority = repository
            .projection_execution_authority(transaction, &projection.claim, 101, None)
            .unwrap();
        assert!(matches!(
            independent.publish(transaction, &version, &mut authority),
            Err(LineageRepoError::Binding("projection execution authority"))
        ));
        Ok(())
    });
    with_rollback(&mut fixture.connection, |transaction| {
        let repository = EvidenceLineageRepo::new(transaction);
        let mut authority = repository
            .projection_execution_authority(transaction, &projection.claim, 101, None)
            .unwrap();
        projection
            .publish(transaction, &version, &mut authority)
            .unwrap();
        SourceRevisionRepo::new(transaction)
            .bind(
                "case-a",
                "parent-a",
                &content(b"parent changed in transaction"),
                true,
            )
            .unwrap();
        let next = fact(
            "stale-projection-input",
            EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
            vec![EvidenceRef::assertion(version.identity().clone()).unwrap()],
            Confidence::Candidate,
        );
        assert!(projection
            .publish(transaction, &next, &mut authority)
            .is_err());
        assert!(repository
            .version("case-a", next.identity().version_id())
            .unwrap()
            .is_none());
        drop(authority);
        Ok(())
    });
}

#[test]
fn projection_dependency_validation_rechecks_completed_assertions_after_required_output_links_change(
) {
    for kind in ["file", "artifact"] {
        let mut fixture = Fixture::new();
        let projection = ProjectionFixture::new(&mut fixture, &format!("required-{kind}-links"));
        fixture
            .connection
            .with_immediate_tx::<_, LineageRepoError>(|transaction| {
                let repository = EvidenceLineageRepo::new(transaction);
                let generation = projection
                    .link
                    .verification()
                    .receipt()
                    .generation()
                    .clone();
                let output = match kind {
                    "file" => {
                        EvidenceRef::file(generation, domain::FileEntryId("source-a.raw".into()))
                            .unwrap()
                    }
                    "artifact" => EvidenceRef::artifact(
                        generation,
                        domain::ArtifactId("source-metadata".into()),
                    )
                    .unwrap(),
                    _ => unreachable!(),
                };
                let original = fact(
                    "original-output-input",
                    output.clone(),
                    vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
                    Confidence::Candidate,
                );
                repository
                    .publish_in_transaction(
                        transaction,
                        &publication(
                            &original,
                            LineageRelationKind::ContentDependency,
                            HeadExpectation::Absent,
                        ),
                    )
                    .unwrap();
                let mut authority = repository
                    .projection_execution_authority(transaction, &projection.claim, 101, None)
                    .unwrap();
                let completed = fact(
                    "completed-output-consumer",
                    EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
                    vec![EvidenceRef::assertion(original.identity().clone()).unwrap()],
                    Confidence::Candidate,
                );
                projection
                    .publish(transaction, &completed, &mut authority)
                    .unwrap();
                let completed_ref = EvidenceRef::assertion(completed.identity().clone()).unwrap();
                let completed_link = projection.link(&completed);
                assert_eq!(
                    repository
                        .execution_link("case-a", completed_link.id())
                        .unwrap(),
                    Some(completed_link.clone()),
                );
                let foreign = SourceRevisionRepo::new(transaction)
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
                        transaction,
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
                SourceRevisionRepo::new(transaction)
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
                    count(transaction, LineageRows::AssertionVersions),
                    count(transaction, LineageRows::SupportLinks),
                    count(transaction, LineageRows::ExecutionLinks),
                    count(transaction, LineageRows::Ledger),
                ];
                let next = fact(
                    "consumer-after-required-output-change",
                    EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
                    vec![completed_ref],
                    Confidence::Candidate,
                );
                assert!(matches!(
                    projection.publish(transaction, &next, &mut authority),
                    Err(LineageRepoError::StaleRevision),
                ));
                assert!(matches!(
                    projection.publish(transaction, &completed, &mut authority),
                    Err(LineageRepoError::StaleRevision),
                ));
                assert!(repository
                    .version("case-a", next.identity().version_id())
                    .unwrap()
                    .is_none());
                assert_eq!(
                    [
                        count(transaction, LineageRows::AssertionVersions),
                        count(transaction, LineageRows::SupportLinks),
                        count(transaction, LineageRows::ExecutionLinks),
                        count(transaction, LineageRows::Ledger),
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
                Ok(())
            })
            .unwrap();
    }
}
