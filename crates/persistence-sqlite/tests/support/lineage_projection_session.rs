use super::*;
use persistence_sqlite::repositories::evidence_lineage_repo::{
    ProjectionPageCommit, ProjectionSession, SnapshotExecutionEvidence,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

fn evidence(fixture: &Fixture, projection: &ProjectionFixture) -> SnapshotExecutionEvidence {
    let StoredStructureReceipt::Snapshot(receipt) = StructureReceiptRepo::new(&fixture.connection)
        .get_native("case-a", projection.link.verification().receipt().id())
        .unwrap()
        .unwrap()
    else {
        panic!("snapshot receipt");
    };
    let content = SourceRevisionRepo::new(&fixture.connection)
        .find_revision(&fixture.source)
        .unwrap()
        .unwrap();
    SnapshotExecutionEvidence::native(&receipt, "catalog", &serde_json::to_value(content).unwrap())
        .unwrap()
}

fn checkpoint_reads(connection: &mut Connection) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    connection
        .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                rusqlite::hooks::AuthAction::Read {
                    table_name: "structure_run_activity_checkpoints",
                    column_name: "checkpoint_json",
                    ..
                }
            ) {
                counter.fetch_add(1, Ordering::Relaxed);
            }
            rusqlite::hooks::Authorization::Allow
        }))
        .unwrap();
    count
}

fn page<'connection>(
    fixture: &'connection Fixture,
    session: &mut ProjectionSession<'connection>,
    projection: &ProjectionFixture,
    evidence: &SnapshotExecutionEvidence,
    position: u64,
) {
    let (transaction, prepared) = committing_page(fixture, session, projection, evidence, position);
    session.commit(transaction, prepared).unwrap();
}

fn committing_page<'connection>(
    fixture: &'connection Fixture,
    session: &mut ProjectionSession<'connection>,
    projection: &ProjectionFixture,
    evidence: &SnapshotExecutionEvidence,
    position: u64,
) -> (Transaction<'connection>, ProjectionPageCommit<'connection>) {
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let mut authority = session
        .authority(&transaction, &projection.claim, 101 + position)
        .unwrap();
    let version = fixture.fact(
        &format!("committing-{}-{position}", projection.claim.intent_id),
        Confidence::Candidate,
    );
    repository
        .publish_projection_execution_in_transaction(
            &transaction,
            &publication(
                &version,
                LineageRelationKind::Observation,
                HeadExpectation::Absent,
            ),
            &projection.link(&version),
            Some(evidence),
            &mut authority,
        )
        .unwrap();
    let cache = authority
        .complete_page(
            &fixture.connection,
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
    (
        transaction,
        ProjectionPageCommit::Canonical(Box::new(cache)),
    )
}

#[test]
fn alternating_projection_pages_reuse_each_original_checkpoint() {
    let mut fixture = Fixture::new();
    let first =
        ProjectionFixture::with_snapshot_checkpoint(&fixture, "session-first", Some("catalog"));
    let second =
        ProjectionFixture::with_snapshot_checkpoint(&fixture, "session-second", Some("catalog"));
    let first_evidence = evidence(&fixture, &first);
    let second_evidence = evidence(&fixture, &second);
    let reads = checkpoint_reads(&mut fixture.connection);
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    for position in 1..=4 {
        page(&fixture, &mut session, &first, &first_evidence, position);
        page(&fixture, &mut session, &second, &second_evidence, position);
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
        let fixture = Fixture::new();
        let projection = ProjectionFixture::with_snapshot_checkpoint(
            &fixture,
            "session-checkpoint",
            Some("catalog"),
        );
        let evidence = evidence(&fixture, &projection);
        let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
        page(&fixture, &mut session, &projection, &evidence, 1);
        let other = open_existing(&fixture.directory.path().join("app.db")).unwrap();
        let mutation = if external {
            &other
        } else {
            &fixture.connection
        };
        mutation.execute("DELETE FROM structure_run_activity_checkpoints WHERE case_id='case-a' AND checkpoint_id=?1",
            [projection.link.verification().receipt().id()]).unwrap();
        let transaction = begin(&fixture.connection);
        let mut authority = session
            .authority(&transaction, &projection.claim, 102)
            .unwrap();
        let next = fixture.fact("session-after-checkpoint-change", Confidence::Candidate);
        let result = EvidenceLineageRepo::new(&transaction)
            .publish_projection_execution_in_transaction(
                &transaction,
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
        assert!(EvidenceLineageRepo::new(&transaction)
            .version("case-a", next.identity().version_id())
            .unwrap()
            .is_none());
    }
}

#[test]
fn committed_investigation_keeps_an_independent_canonical_cache() {
    let mut fixture = Fixture::new();
    let first = ProjectionFixture::with_snapshot_checkpoint(
        &fixture,
        "session-before-investigation",
        Some("catalog"),
    );
    let second = ProjectionFixture::with_snapshot_checkpoint(
        &fixture,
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
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let published = repository.publish_in_transaction(&transaction, &AssertionPublication {
        version: &root, relation: LineageRelationKind::Observation,
        head: HeadExpectation::Preserve, actor_id: "system",
        projections: &[ProjectionRequest { projection: persistence_sqlite::repositories::evidence_lineage_repo::NATIVE_INVESTIGATION_PROJECTION.into() }],
    }).unwrap();
    let investigation = repository
        .claim_projection_in_transaction(
            &transaction,
            "case-a",
            &published.projection_intent_ids[0],
            "investigation-owner",
            100,
            100_000,
        )
        .unwrap();
    transaction.commit().unwrap();
    let first_evidence = evidence(&fixture, &first);
    let second_evidence = evidence(&fixture, &second);
    let reads = checkpoint_reads(&mut fixture.connection);
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    page(&fixture, &mut session, &first, &first_evidence, 1);
    {
        let transaction = begin(&fixture.connection);
        assert!(matches!(
            session.begin_investigation(&transaction, &investigation, 101),
            Err(LineageRepoError::Binding(
                "investigation canonical projection"
            ))
        ));
    }
    {
        let transaction = begin(&fixture.connection);
        let mut authority = session.authority(&transaction, &second.claim, 102).unwrap();
        let value = fixture.fact("session-canonical-for-investigation", Confidence::Candidate);
        EvidenceLineageRepo::new(&transaction)
            .publish_projection_execution_in_transaction(
                &transaction,
                &publication(
                    &value,
                    LineageRelationKind::Observation,
                    HeadExpectation::Absent,
                ),
                &second.link(&value),
                Some(&second_evidence),
                &mut authority,
            )
            .unwrap();
        let cache = authority
            .complete_page(
                &fixture.connection,
                &second.claim,
                &ProjectionProgress {
                    completed_items: 1,
                    cursor: None,
                },
                1,
                102,
                100_000,
            )
            .unwrap();
        session
            .commit(
                transaction,
                ProjectionPageCommit::Canonical(Box::new(cache)),
            )
            .unwrap();
    }
    let transaction = begin(&fixture.connection);
    let mut writer = session
        .begin_investigation(&transaction, &investigation, 103)
        .unwrap();
    let artifact = EvidenceRef::artifact(
        second.link.verification().receipt().generation().clone(),
        domain::ArtifactId("investigation-artifact".into()),
    )
    .unwrap();
    writer.project_analysis(&artifact).unwrap();
    let completed = session
        .complete_investigation(
            writer,
            &ProjectionProgress {
                completed_items: 1,
                cursor: None,
            },
            1,
            103,
            100_000,
        )
        .unwrap();
    session.commit(transaction, completed).unwrap();
    assert_eq!(count(&fixture.connection, "analysis_object_links"), 1);
    page(&fixture, &mut session, &first, &first_evidence, 2);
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
        &fixture,
        "session-evicted-first",
        Some("catalog"),
    );
    let second = ProjectionFixture::with_snapshot_checkpoint(
        &fixture,
        "session-evicted-second",
        Some("catalog"),
    );
    let first_evidence = evidence(&fixture, &first);
    let second_evidence = evidence(&fixture, &second);
    let reads = checkpoint_reads(&mut fixture.connection);
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 1, 4096).unwrap();
    page(&fixture, &mut session, &first, &first_evidence, 1);
    page(&fixture, &mut session, &second, &second_evidence, 1);
    page(&fixture, &mut session, &first, &first_evidence, 2);
    assert_eq!(reads.load(Ordering::Relaxed), 3);
}

#[test]
fn another_session_cannot_commit_a_prepared_page() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::with_snapshot_checkpoint(
        &fixture,
        "session-page-identity",
        Some("catalog"),
    );
    let evidence = evidence(&fixture, &projection);
    let mut owner = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    let mut other = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    let transaction = begin(&fixture.connection);
    drop(
        other
            .authority(&transaction, &projection.claim, 101)
            .unwrap(),
    );
    transaction.rollback().unwrap();
    let (transaction, prepared) = committing_page(&fixture, &mut owner, &projection, &evidence, 1);
    assert!(matches!(
        other.commit(transaction, prepared),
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
    page(&fixture, &mut owner, &projection, &evidence, 1);
}

#[test]
fn committed_reference_bodies_are_registered_once_per_session() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "session-reference-registration");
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
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&reads);
    let expected = format!(
        "SELECT reference_json FROM lineage_evidence_refs WHERE case_id='case-a' AND ref_id='{}'",
        input.canonical_id().unwrap()
    );
    fixture
        .connection
        .trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE,
            Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                if let rusqlite::trace::TraceEvent::Profile(statement, _) = event {
                    if statement.expanded_sql().as_deref() == Some(expected.as_str()) {
                        counter.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }),
        )
        .unwrap();
    let mut session = ProjectionSession::new(&fixture.connection, "case-a", 2, 4096).unwrap();
    for position in 1..=3 {
        if position == 3 {
            fixture
                .connection
                .execute("UPDATE cases SET name='updated' WHERE id='case-a'", [])
                .unwrap();
        }
        let transaction = begin(&fixture.connection);
        let mut authority = session
            .authority(&transaction, &projection.claim, 100 + position)
            .unwrap();
        let version = fact(
            &format!("session-shared-reference-{position}"),
            EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
            vec![input.clone()],
            Confidence::Candidate,
        );
        projection
            .publish(&transaction, &version, &mut authority)
            .unwrap();
        let cache = authority
            .complete_page(
                &fixture.connection,
                &projection.claim,
                &ProjectionProgress {
                    completed_items: position,
                    cursor: Some(format!("page-{position}")),
                },
                16,
                100 + position,
                100_000,
            )
            .unwrap();
        session
            .commit(
                transaction,
                ProjectionPageCommit::Canonical(Box::new(cache)),
            )
            .unwrap();
        assert_eq!(
            reads.load(Ordering::Relaxed),
            if position == 3 { 2 } else { 1 }
        );
    }
}

#[test]
fn session_does_not_admit_rolled_back_reference_registrations() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "session-rollback");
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
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        vec![input.clone()],
        Confidence::Candidate,
    );
    {
        let transaction = begin(&fixture.connection);
        let mut authority = session
            .authority(&transaction, &projection.claim, 101)
            .unwrap();
        projection
            .publish(&transaction, &version, &mut authority)
            .unwrap();
        let _uncommitted = authority
            .complete_page(
                &fixture.connection,
                &projection.claim,
                &ProjectionProgress {
                    completed_items: 1,
                    cursor: Some("next".into()),
                },
                2,
                101,
                100_000,
            )
            .unwrap();
        transaction.rollback().unwrap();
    }
    assert!(fixture
        .repo()
        .reference("case-a", &input.canonical_id().unwrap())
        .unwrap()
        .is_none());
    let transaction = begin(&fixture.connection);
    let mut authority = session
        .authority(&transaction, &projection.claim, 102)
        .unwrap();
    projection
        .publish(&transaction, &version, &mut authority)
        .unwrap();
    let cache = authority
        .complete_page(
            &fixture.connection,
            &projection.claim,
            &ProjectionProgress {
                completed_items: 1,
                cursor: Some("next".into()),
            },
            2,
            102,
            100_000,
        )
        .unwrap();
    session
        .commit(
            transaction,
            ProjectionPageCommit::Canonical(Box::new(cache)),
        )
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
