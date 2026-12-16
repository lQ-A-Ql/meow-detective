use super::*;
use persistence_sqlite::repositories::{
    ProjectionPageCommit, ProjectionSession, SnapshotExecutionEvidence,
};
use std::sync::atomic::Ordering;

fn evidence(fixture: &Fixture, projection: &ProjectionFixture) -> SnapshotExecutionEvidence {
    let StoredStructureReceipt::Snapshot(receipt) = StructureReceiptRepo::new(&fixture.connection)
        .get_native("case-a", projection.link.verification().receipt().id())
        .unwrap()
        .unwrap()
    else {
        panic!("snapshot receipt");
    };
    let content = SourceRevisionRepo::new(&fixture.connection)
        .find_revision(&fixture.facts.source)
        .unwrap()
        .unwrap();
    SnapshotExecutionEvidence::native(&receipt, "catalog", &serde_json::to_value(content).unwrap())
        .unwrap()
}

fn page(
    fixture: &mut Fixture,
    session: &mut ProjectionSession,
    projection: &ProjectionFixture,
    evidence: &SnapshotExecutionEvidence,
    position: u64,
) {
    let version = fixture.facts.fact(
        &format!("committing-{}-{position}", projection.claim.intent_id),
        Confidence::Candidate,
    );
    session
        .commit::<LineageRepoError>(&mut fixture.connection, |session, transaction| {
            Ok(committing_page(
                transaction,
                session,
                &version,
                projection,
                evidence,
                position,
            ))
        })
        .unwrap();
}

fn committing_page(
    transaction: &CaseWriteTx<'_>,
    session: &mut ProjectionSession,
    version: &AssertionSemanticVersion,
    projection: &ProjectionFixture,
    evidence: &SnapshotExecutionEvidence,
    position: u64,
) -> ProjectionPageCommit {
    let repository = EvidenceLineageRepo::new(transaction);
    let mut authority = session
        .authority(transaction, &projection.claim, 101 + position)
        .unwrap();
    repository
        .publish_projection_execution_in_transaction(
            transaction,
            &publication(
                version,
                LineageRelationKind::Observation,
                HeadExpectation::Absent,
            ),
            &projection.link(version),
            Some(evidence),
            &mut authority,
        )
        .unwrap();
    let cache = authority
        .complete_page(
            transaction,
            &projection.claim,
            &ProjectionProgress {
                completed_items: position,
                cursor: Some(format!("page-{position}")),
            },
            16,
            101 + position,
            100_000,
        )
        .unwrap();
    ProjectionPageCommit::Canonical(Box::new(cache))
}

#[test]
fn alternating_projection_pages_reuse_each_original_checkpoint() {
    let mut fixture = Fixture::new();
    let first =
        ProjectionFixture::with_snapshot_checkpoint(&mut fixture, "session-first", Some("catalog"));
    let second = ProjectionFixture::with_snapshot_checkpoint(
        &mut fixture,
        "session-second",
        Some("catalog"),
    );
    let first_evidence = evidence(&fixture, &first);
    let second_evidence = evidence(&fixture, &second);
    let reads = lineage_fixtures::checkpoint_reads(&mut fixture.connection);
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    for position in 1..=4 {
        page(
            &mut fixture,
            &mut session,
            &first,
            &first_evidence,
            position,
        );
        page(
            &mut fixture,
            &mut session,
            &second,
            &second_evidence,
            position,
        );
    }
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    assert!(
        LedgerRepo::new(&fixture.connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

#[test]
fn session_rechecks_checkpoint_after_unknown_local_or_external_commit() {
    for external in [false, true] {
        let mut fixture = Fixture::new();
        let projection = ProjectionFixture::with_snapshot_checkpoint(
            &mut fixture,
            "session-checkpoint",
            Some("catalog"),
        );
        let evidence = evidence(&fixture, &projection);
        let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
        page(&mut fixture, &mut session, &projection, &evidence, 1);
        let other =
            CaseWriteSession::open_existing(&fixture.directory.path().join("app.db")).unwrap();
        let mutation = if external {
            &other
        } else {
            &fixture.connection
        };
        lineage_fixtures::delete_snapshot_checkpoint(
            mutation,
            "case-a",
            projection.link.verification().receipt().id(),
        )
        .unwrap();
        let next = fixture
            .facts
            .fact("session-after-checkpoint-change", Confidence::Candidate);
        with_rollback(&mut fixture.connection, |transaction| {
            let mut authority = session.authority(transaction, &projection.claim, 102)?;
            let result = EvidenceLineageRepo::new(transaction)
                .publish_projection_execution_in_transaction(
                    transaction,
                    &publication(
                        &next,
                        LineageRelationKind::Observation,
                        HeadExpectation::Absent,
                    ),
                    &projection.link(&next),
                    Some(&evidence),
                    &mut authority,
                );
            assert!(matches!(
                result,
                Err(LineageRepoError::NotFound("snapshot output checkpoint"))
            ));
            assert!(EvidenceLineageRepo::new(transaction)
                .version("case-a", next.identity().version_id())?
                .is_none());
            Ok(())
        });
    }
}

#[test]
fn committed_investigation_keeps_an_independent_canonical_cache() {
    let mut fixture = Fixture::new();
    let first = ProjectionFixture::with_snapshot_checkpoint(
        &mut fixture,
        "session-before-investigation",
        Some("catalog"),
    );
    let second = ProjectionFixture::with_snapshot_checkpoint(
        &mut fixture,
        "session-investigation",
        Some("catalog"),
    );
    let root = fixture
        .repo()
        .version(
            "case-a",
            second
                .link
                .subject()
                .assertion_identity()
                .unwrap()
                .version_id(),
        )
        .unwrap()
        .unwrap()
        .version;
    let investigation = fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            let repository = EvidenceLineageRepo::new(transaction);
            let published =
                repository.publish_in_transaction(
                    transaction,
                    &AssertionPublication {
                        version: &root,
                        relation: LineageRelationKind::Observation,
                        head: HeadExpectation::Preserve,
                        actor_id: "system",
                        projections: &[ProjectionRequest {
                            projection:
                                persistence_sqlite::repositories::NATIVE_INVESTIGATION_PROJECTION
                                    .into(),
                        }],
                    },
                )?;
            repository.claim_projection_in_transaction(
                transaction,
                "case-a",
                &published.projection_intent_ids[0],
                "investigation-owner",
                100,
                100_000,
            )
        })
        .unwrap();
    let first_evidence = evidence(&fixture, &first);
    let second_evidence = evidence(&fixture, &second);
    let reads = lineage_fixtures::checkpoint_reads(&mut fixture.connection);
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    page(&mut fixture, &mut session, &first, &first_evidence, 1);
    with_rollback(&mut fixture.connection, |transaction| {
        assert!(matches!(
            session.begin_investigation(transaction, &investigation, 101),
            Err(LineageRepoError::Binding(
                "investigation canonical projection"
            ))
        ));
        Ok(())
    });
    let value = fixture
        .facts
        .fact("session-canonical-for-investigation", Confidence::Candidate);
    session
        .commit::<LineageRepoError>(&mut fixture.connection, |session, transaction| {
            let mut authority = session.authority(transaction, &second.claim, 102)?;
            EvidenceLineageRepo::new(transaction).publish_projection_execution_in_transaction(
                transaction,
                &publication(
                    &value,
                    LineageRelationKind::Observation,
                    HeadExpectation::Absent,
                ),
                &second.link(&value),
                Some(&second_evidence),
                &mut authority,
            )?;
            let cache = authority.complete_page(
                transaction,
                &second.claim,
                &ProjectionProgress {
                    completed_items: 1,
                    cursor: None,
                },
                1,
                102,
                100_000,
            )?;
            Ok(ProjectionPageCommit::Canonical(Box::new(cache)))
        })
        .unwrap();
    let artifact = EvidenceRef::artifact(
        second.link.verification().receipt().generation().clone(),
        domain::ArtifactId("investigation-artifact".into()),
    )
    .unwrap();
    session
        .commit::<LineageRepoError>(&mut fixture.connection, |session, transaction| {
            let mut writer = session.begin_investigation(transaction, &investigation, 103)?;
            writer.project_analysis(&artifact)?;
            session.complete_investigation(
                writer,
                &ProjectionProgress {
                    completed_items: 1,
                    cursor: None,
                },
                1,
                103,
                100_000,
            )
        })
        .unwrap();
    assert_eq!(
        count(&fixture.connection, LineageRows::AnalysisObjectLinks),
        1
    );
    page(&mut fixture, &mut session, &first, &first_evidence, 2);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    assert!(
        LedgerRepo::new(&fixture.connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

#[test]
fn evicted_projection_authority_is_revalidated() {
    let mut fixture = Fixture::new();
    let first = ProjectionFixture::with_snapshot_checkpoint(
        &mut fixture,
        "session-evicted-first",
        Some("catalog"),
    );
    let second = ProjectionFixture::with_snapshot_checkpoint(
        &mut fixture,
        "session-evicted-second",
        Some("catalog"),
    );
    let first_evidence = evidence(&fixture, &first);
    let second_evidence = evidence(&fixture, &second);
    let reads = lineage_fixtures::checkpoint_reads(&mut fixture.connection);
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 1, 4096).unwrap();
    page(&mut fixture, &mut session, &first, &first_evidence, 1);
    page(&mut fixture, &mut session, &second, &second_evidence, 1);
    page(&mut fixture, &mut session, &first, &first_evidence, 2);
    assert_eq!(reads.load(Ordering::Relaxed), 3);
}

#[test]
fn another_session_cannot_commit_a_prepared_page() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::with_snapshot_checkpoint(
        &mut fixture,
        "session-page-identity",
        Some("catalog"),
    );
    let evidence = evidence(&fixture, &projection);
    let mut owner = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    let mut other = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    with_rollback(&mut fixture.connection, |transaction| {
        drop(other.authority(transaction, &projection.claim, 101)?);
        Ok(())
    });
    let version = fixture.facts.fact(
        &format!("committing-{}-1", projection.claim.intent_id),
        Confidence::Candidate,
    );
    assert!(matches!(
        other.commit::<LineageRepoError>(&mut fixture.connection, |_other, transaction| {
            Ok(committing_page(
                transaction,
                &mut owner,
                &version,
                &projection,
                &evidence,
                1,
            ))
        }),
        Err(LineageRepoError::Binding("projection page commit"))
    ));
    assert_eq!(
        EvidenceLineageRepo::new(&fixture.connection)
            .projection_intent("case-a", &projection.claim.intent_id)
            .unwrap()
            .unwrap()
            .progress
            .completed_items,
        0
    );
    page(&mut fixture, &mut owner, &projection, &evidence, 1);
}

#[test]
fn committed_reference_bodies_are_registered_once_per_session() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "session-reference-registration");
    let input = EvidenceRef::file(
        projection
            .link
            .verification()
            .receipt()
            .generation()
            .clone(),
        domain::FileEntryId("shared-page-input".into()),
    )
    .unwrap();
    let reads = lineage_fixtures::reference_body_reads(&mut fixture.connection, &input);
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    for position in 1..=3 {
        if position == 3 {
            let repository = CaseRepo::new(&fixture.connection);
            let mut case = repository
                .find_by_id(&CaseId("case-a".into()))
                .unwrap()
                .unwrap();
            case.name = "updated".into();
            repository.update(&case).unwrap();
        }
        let version = fact(
            &format!("session-shared-reference-{position}"),
            EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
            vec![input.clone()],
            Confidence::Candidate,
        );
        session
            .commit::<LineageRepoError>(&mut fixture.connection, |session, transaction| {
                let mut authority =
                    session.authority(transaction, &projection.claim, 100 + position)?;
                projection.publish(transaction, &version, &mut authority)?;
                let cache = authority.complete_page(
                    transaction,
                    &projection.claim,
                    &ProjectionProgress {
                        completed_items: position,
                        cursor: Some(format!("page-{position}")),
                    },
                    16,
                    100 + position,
                    100_000,
                )?;
                Ok(ProjectionPageCommit::Canonical(Box::new(cache)))
            })
            .unwrap();
        assert_eq!(
            reads.load(Ordering::Relaxed),
            if position == 3 { 2 } else { 1 }
        );
    }
}

#[test]
fn session_does_not_admit_rolled_back_reference_registrations() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "session-rollback");
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    let input = EvidenceRef::file(
        projection
            .link
            .verification()
            .receipt()
            .generation()
            .clone(),
        domain::FileEntryId("page-input".into()),
    )
    .unwrap();
    let version = fact(
        "session-rolled-back-fact",
        EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
        vec![input.clone()],
        Confidence::Candidate,
    );
    with_rollback(&mut fixture.connection, |transaction| {
        let mut authority = session.authority(transaction, &projection.claim, 101)?;
        projection.publish(transaction, &version, &mut authority)?;
        let _uncommitted = authority.complete_page(
            transaction,
            &projection.claim,
            &ProjectionProgress {
                completed_items: 1,
                cursor: Some("next".into()),
            },
            2,
            101,
            100_000,
        )?;
        Ok(())
    });
    assert!(fixture
        .repo()
        .reference("case-a", &input.canonical_id().unwrap())
        .unwrap()
        .is_none());
    session
        .commit::<LineageRepoError>(&mut fixture.connection, |session, transaction| {
            let mut authority = session.authority(transaction, &projection.claim, 102)?;
            projection.publish(transaction, &version, &mut authority)?;
            let cache = authority.complete_page(
                transaction,
                &projection.claim,
                &ProjectionProgress {
                    completed_items: 1,
                    cursor: Some("next".into()),
                },
                2,
                102,
                100_000,
            )?;
            Ok(ProjectionPageCommit::Canonical(Box::new(cache)))
        })
        .unwrap();
    assert_eq!(
        fixture
            .repo()
            .reference("case-a", &input.canonical_id().unwrap())
            .unwrap(),
        Some(input)
    );
    assert!(
        LedgerRepo::new(&fixture.connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}
