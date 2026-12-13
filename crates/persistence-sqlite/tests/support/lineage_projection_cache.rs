use super::*;
use persistence_sqlite::repositories::evidence_lineage_repo::ProjectionExecutionCache;
use persistence_sqlite::repositories::evidence_lineage_repo::SealedLineageFact;
use persistence_sqlite::repositories::evidence_lineage_repo::SnapshotExecutionEvidence;

#[test]
fn projection_reuses_snapshot_checkpoint_until_local_or_external_changes() {
    for external in [false, true] {
        let mut fixture = Fixture::new();
        let projection = ProjectionFixture::with_snapshot_checkpoint(
            &fixture,
            "snapshot-checkpoint",
            Some("catalog"),
        );
        let StoredStructureReceipt::Snapshot(receipt) =
            StructureReceiptRepo::new(&fixture.connection)
                .get_native("case-a", projection.link.verification().receipt().id())
                .unwrap()
                .unwrap()
        else {
            panic!("snapshot receipt required");
        };
        let payload: String = fixture
            .connection
            .query_row(
                "SELECT content_json FROM source_revisions WHERE source_id=?1 AND revision=?2",
                params![fixture.source.source_id, fixture.source.revision],
                |row| row.get(0),
            )
            .unwrap();
        let evidence = SnapshotExecutionEvidence::native(
            &receipt,
            "catalog",
            &serde_json::from_str(&payload).unwrap(),
        )
        .unwrap();
        let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = reads.clone();
        fixture
            .connection
            .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
                if matches!(
                    context.action,
                    rusqlite::hooks::AuthAction::Read {
                        table_name: "structure_run_activity_checkpoints",
                        column_name: "checkpoint_json",
                        ..
                    }
                ) {
                    observed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                rusqlite::hooks::Authorization::Allow
            }))
            .unwrap();
        let transaction = begin(&fixture.connection);
        let repository = EvidenceLineageRepo::new(&transaction);
        let mut authority = repository
            .projection_execution_authority(&transaction, &projection.claim, 101, None)
            .unwrap();
        for position in 0..8 {
            let version = fixture.fact(&format!("snapshot-fact-{position}"), Confidence::Candidate);
            repository
                .publish_projection_execution_in_transaction(
                    &transaction,
                    &publication(
                        &version,
                        LineageRelationKind::Observation,
                        HeadExpectation::Absent,
                    ),
                    &projection.link(&version),
                    Some(&evidence),
                    &mut authority,
                )
                .unwrap();
        }
        assert_eq!(reads.load(std::sync::atomic::Ordering::Relaxed), 1);
        let cache = authority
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
        transaction.commit().unwrap();
        let other = open_existing(&fixture.directory.path().join("app.db")).unwrap();
        let mutation = if external {
            &other
        } else {
            &fixture.connection
        };
        mutation
            .execute(
                "DELETE FROM structure_run_activity_checkpoints
             WHERE case_id='case-a' AND checkpoint_id=?1",
                [&receipt.id],
            )
            .unwrap();
        let transaction = begin(&fixture.connection);
        let repository = EvidenceLineageRepo::new(&transaction);
        let mut authority = repository
            .projection_execution_authority(&transaction, &projection.claim, 102, Some(cache))
            .unwrap();
        let version = fixture.fact("snapshot-checkpoint-removed", Confidence::Candidate);
        assert!(matches!(
            repository.publish_projection_execution_in_transaction(
                &transaction,
                &publication(
                    &version,
                    LineageRelationKind::Observation,
                    HeadExpectation::Absent
                ),
                &projection.link(&version),
                Some(&evidence),
                &mut authority,
            ),
            Err(LineageRepoError::NotFound("snapshot output checkpoint")),
        ));
        assert!(repository
            .version("case-a", version.identity().version_id())
            .unwrap()
            .is_none());
    }
}

#[test]
fn projection_page_failure_reverts_earlier_facts_even_if_the_caller_commits() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "atomic-projection-page");
    let valid = fixture.fact("valid-page-fact", Confidence::Candidate);
    let foreign = SourceRevisionRepo::new(&fixture.connection)
        .current("case-a", "alternate-a")
        .unwrap()
        .0;
    let invalid = fact(
        "foreign-page-fact",
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        vec![EvidenceRef::source_revision(foreign).unwrap()],
        Confidence::Candidate,
    );
    let page = [invalid, valid]
        .into_iter()
        .map(|version| SealedLineageFact {
            version,
            relation: LineageRelationKind::ContentDependency,
            verification: projection.link.verification().kind(),
            coverage: None,
            record: None,
        })
        .collect::<Vec<_>>();
    let tables = [
        "provenance_assertion_versions",
        "evidence_support_links",
        "execution_evidence_links",
        "provenance_assertion_heads",
        "forensic_ledger",
        "audit_log",
    ];
    let before = tables.map(|table| count(&fixture.connection, table));
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let mut authority = repository
        .projection_execution_authority(&transaction, &projection.claim, 101, None)
        .unwrap();
    assert!(matches!(
        repository.publish_projection_page_in_transaction(
            &transaction,
            &page,
            "system",
            None,
            &mut authority,
        ),
        Err(LineageRepoError::Binding("execution fixed source inputs")),
    ));
    drop(authority);
    transaction.commit().unwrap();
    assert_eq!(
        tables.map(|table| count(&fixture.connection, table)),
        before
    );
    for fact in &page {
        assert!(fixture
            .repo()
            .version("case-a", fact.version.identity().version_id())
            .unwrap()
            .is_none());
    }
}

fn prepared_page<'connection>(
    fixture: &'connection Fixture,
    projection: &ProjectionFixture,
    original: &AssertionSemanticVersion,
    commit: bool,
) -> (
    AssertionSemanticVersion,
    ProjectionExecutionCache<'connection>,
) {
    let transaction = begin(&fixture.connection);
    let mut authority = EvidenceLineageRepo::new(&transaction)
        .projection_execution_authority(&transaction, &projection.claim, 101, None)
        .unwrap();
    let consumer = fact(
        "cached-page-consumer",
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        vec![EvidenceRef::assertion(original.identity().clone()).unwrap()],
        Confidence::Candidate,
    );
    projection
        .publish(&transaction, &consumer, &mut authority)
        .unwrap();
    let cache = authority
        .complete_page(
            &fixture.connection,
            &projection.claim,
            &ProjectionProgress {
                completed_items: 1,
                cursor: Some("next-page".into()),
            },
            2,
            101,
            100_000,
        )
        .unwrap();
    if commit {
        transaction.commit().unwrap();
    } else {
        transaction.rollback().unwrap();
    }
    (consumer, cache)
}

#[test]
fn committed_projection_cache_rechecks_local_and_external_required_link_changes() {
    for external in [false, true] {
        let fixture = Fixture::new();
        let projection = ProjectionFixture::new(&fixture, "cached-output-links");
        let output = EvidenceRef::file(
            projection
                .link
                .verification()
                .receipt()
                .generation()
                .clone(),
            domain::FileEntryId("cached-output".into()),
        )
        .unwrap();
        let original = fact(
            "original-output",
            output.clone(),
            vec![EvidenceRef::source_revision(fixture.parent.clone()).unwrap()],
            Confidence::Candidate,
        );
        fixture.publish(&original);
        let (consumer, cache) = prepared_page(&fixture, &projection, &original, true);
        let other = open_existing(&fixture.directory.path().join("app.db")).unwrap();
        let mutation = if external {
            &other
        } else {
            &fixture.connection
        };
        let foreign = SourceRevisionRepo::new(mutation)
            .current("case-a", "alternate-a")
            .unwrap()
            .0;
        let additional = fact(
            "additional-output-input",
            output,
            vec![EvidenceRef::source_revision(foreign).unwrap()],
            Confidence::Candidate,
        );
        EvidenceLineageRepo::new(mutation)
            .publish(&publication(
                &additional,
                LineageRelationKind::RequiredInput,
                HeadExpectation::Absent,
            ))
            .unwrap();
        SourceRevisionRepo::new(mutation)
            .bind(
                "case-a",
                "alternate-a",
                &content(b"updated required output source"),
                true,
            )
            .unwrap();
        let transaction = begin(&fixture.connection);
        let repository = EvidenceLineageRepo::new(&transaction);
        let mut authority = repository
            .projection_execution_authority(&transaction, &projection.claim, 102, Some(cache))
            .unwrap();
        let next = fact(
            "consumer-after-page-change",
            EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
            vec![EvidenceRef::assertion(consumer.identity().clone()).unwrap()],
            Confidence::Candidate,
        );
        assert!(matches!(
            projection.publish(&transaction, &next, &mut authority),
            Err(LineageRepoError::StaleRevision),
        ));
        assert!(repository
            .version("case-a", next.identity().version_id())
            .unwrap()
            .is_none());
    }
}

#[test]
fn rolled_back_projection_page_cannot_reuse_its_validation_cache() {
    let fixture = Fixture::new();
    let projection = ProjectionFixture::new(&fixture, "rolled-back-page");
    let original = fixture.fact("original-page-input", Confidence::Candidate);
    fixture.publish(&original);
    let (consumer, cache) = prepared_page(&fixture, &projection, &original, false);
    let transaction = begin(&fixture.connection);
    let repository = EvidenceLineageRepo::new(&transaction);
    let mut authority = repository
        .projection_execution_authority(&transaction, &projection.claim, 102, Some(cache))
        .unwrap();
    let next = fact(
        "consumer-after-rollback",
        EvidenceRef::source_revision(fixture.source.clone()).unwrap(),
        vec![EvidenceRef::assertion(consumer.identity().clone()).unwrap()],
        Confidence::Candidate,
    );
    assert!(projection
        .publish(&transaction, &next, &mut authority)
        .is_err());
    assert!(repository
        .version("case-a", next.identity().version_id())
        .unwrap()
        .is_none());
}

#[test]
fn committed_projection_cache_rechecks_local_and_external_projection_owner_changes() {
    for external in [false, true] {
        let fixture = Fixture::new();
        let projection = ProjectionFixture::new(&fixture, "cached-projection-owner");
        let original = fixture.fact("projection-owner-input", Confidence::Candidate);
        fixture.publish(&original);
        let (_, cache) = prepared_page(&fixture, &projection, &original, true);
        let other = open_existing(&fixture.directory.path().join("app.db")).unwrap();
        let connection = if external {
            &other
        } else {
            &fixture.connection
        };
        assert_eq!(
            connection
                .execute(
                    "UPDATE lineage_projection_intents SET lease_until_ms=101
                     WHERE case_id=?1 AND intent_id=?2",
                    params!["case-a", projection.claim.intent_id],
                )
                .unwrap(),
            1
        );
        let transaction = begin(&fixture.connection);
        assert!(EvidenceLineageRepo::new(&transaction)
            .projection_execution_authority(&transaction, &projection.claim, 102, Some(cache))
            .is_err());
    }
}
