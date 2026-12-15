use super::*;
use persistence_sqlite::repositories::evidence_lineage_repo::{
    ExecutionBinding, PreparedProjectionBatch, ProjectionExecutionCache, SealedLineageCursor,
    SealedLineageFact, SealedLineagePage, SnapshotExecutionEvidence, VerifiedLineagePage,
    MAX_LINEAGE_RECORD_BYTES,
};

fn verified_page(facts: Vec<SealedLineageFact>) -> VerifiedLineagePage {
    let page = SealedLineagePage {
        binding_sha256: "a".repeat(64),
        index: 0,
        previous: None,
        facts,
    };
    let bytes = serde_json::to_vec(&page).unwrap();
    let cursor = SealedLineageCursor {
        index: 0,
        page_sha256: hex::encode(Sha256::digest(&bytes)),
    };
    VerifiedLineagePage::decode(
        &bytes,
        &cursor,
        &page.binding_sha256,
        1,
        page.facts.len() as u32,
        bytes.len() as u64,
        std::num::NonZeroUsize::MIN,
    )
    .unwrap()
}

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
    let verified = verified_page(page);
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
    let batch = PreparedProjectionBatch::prepare_serial(
        &verified,
        authority.binding(),
        0..verified.page().facts.len(),
        1024 * 1024,
    )
    .unwrap();
    assert!(matches!(
        repository.publish_prepared_projection_batch_in_transaction(
            &transaction,
            &batch,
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
    for fact in &verified.page().facts {
        assert!(fixture
            .repo()
            .version("case-a", fact.version.identity().version_id())
            .unwrap()
            .is_none());
    }
}

#[test]
fn prepared_projection_batch_matches_ordinary_sql_rows_and_enforces_binding_and_limits() {
    let fixture_prepared = Fixture::new();
    let projection_prepared = ProjectionFixture::new(&fixture_prepared, "prepared-match");
    let fixture_ordinary = Fixture::new();
    let projection_ordinary = ProjectionFixture::new(&fixture_ordinary, "prepared-match");

    let build_facts = |fixture: &Fixture, projection: &ProjectionFixture| {
        let mut leaf_def = fixture
            .fact("leaf-quote-\"\\-中文", Confidence::Candidate)
            .definition()
            .clone();
        leaf_def.payload = json!({
            "text": "quote \" slash \\ newline \n tab \t ctrl \u{0008}\u{001f} 中文日本語"
        });
        let leaf = AssertionSemanticVersion::new(leaf_def).unwrap();
        let group = domain::evidence_lineage::SupportGroup::new(
            EvidenceScope::subject(),
            domain::evidence_lineage::SupportSemantics::AllRequired,
            vec![domain::evidence_lineage::SupportMember::new(
                EvidenceRef::source_revision(fixture.parent.clone()).unwrap(),
                "primary",
                EvidenceScope::subject(),
                None,
            )
            .unwrap()],
        )
        .unwrap();
        let mut def = fixture
            .fact("grouped-quote-\"\\-日本語", Confidence::Candidate)
            .definition()
            .clone();
        def.payload = json!({
            "path": "C:\\Users\\证据\\\"report\"\r\n\t\u{0001}🚀"
        });
        def.support_groups = vec![group];
        let grouped = AssertionSemanticVersion::new(def).unwrap();
        vec![
            SealedLineageFact {
                version: grouped,
                relation: LineageRelationKind::ContentDependency,
                verification: projection.link.verification().kind(),
                coverage: None,
                record: None,
            },
            SealedLineageFact {
                version: leaf,
                relation: LineageRelationKind::Observation,
                verification: projection.link.verification().kind(),
                coverage: None,
                record: None,
            },
        ]
    };

    let verified = verified_page(build_facts(&fixture_prepared, &projection_prepared));
    assert!(verified.fact_byte_len(0).is_some());
    assert!(verified.fact_byte_len(1).is_some());
    assert_eq!(verified.fact_byte_len(2), None);
    let wrong_binding = ExecutionBinding::new(
        running(&fixture_prepared.connection, "wrong-owner"),
        "wrong-work".into(),
        "f".repeat(64),
        projection_prepared.link.verification().receipt().clone(),
    );

    // Publish via PreparedProjectionBatch split into two batches (order: rev -> index 1 then index 0).
    let tx = begin(&fixture_prepared.connection);
    let repo = EvidenceLineageRepo::new(&tx);
    let mut auth = repo
        .projection_execution_authority(&tx, &projection_prepared.claim, 101, None)
        .unwrap();
    let binding = auth.binding().clone();

    // Limit enforcement: max_bytes smaller than batch fails with Limit.
    let batch0 =
        PreparedProjectionBatch::prepare_serial(&verified, &binding, 0..1, 1024 * 1024).unwrap();
    assert!(matches!(
        PreparedProjectionBatch::prepare_serial(
            &verified,
            &binding,
            0..1,
            batch0.encoded_bytes().saturating_sub(1),
        ),
        Err(LineageRepoError::Limit("prepared projection batch bytes"))
    ));

    // Binding mismatch enforcement: wrong ExecutionBinding rejected before any SQL write.
    let wrong_batch =
        PreparedProjectionBatch::prepare_serial(&verified, &wrong_binding, 0..1, 1024 * 1024)
            .unwrap();
    assert!(matches!(
        repo.publish_prepared_projection_batch_in_transaction(
            &tx,
            &wrong_batch,
            "system",
            None,
            &mut auth,
        ),
        Err(LineageRepoError::Binding("projection execution authority"))
    ));

    let batch1 =
        PreparedProjectionBatch::prepare_serial(&verified, &binding, 1..2, 1024 * 1024).unwrap();
    assert_eq!(batch0.range(), 0..1);
    assert_eq!(batch1.range(), 1..2);
    repo.publish_prepared_projection_batch_in_transaction(&tx, &batch0, "system", None, &mut auth)
        .unwrap();
    repo.publish_prepared_projection_batch_in_transaction(&tx, &batch1, "system", None, &mut auth)
        .unwrap();
    drop(auth);
    tx.commit().unwrap();

    // Publish identical facts through single-item ordinary projection path.
    let ordinary_facts = build_facts(&fixture_ordinary, &projection_ordinary);
    let tx_ord = begin(&fixture_ordinary.connection);
    let repo_ord = EvidenceLineageRepo::new(&tx_ord);
    let mut auth_ord = repo_ord
        .projection_execution_authority(&tx_ord, &projection_ordinary.claim, 101, None)
        .unwrap();
    for fact in ordinary_facts.iter().rev() {
        repo_ord
            .publish_projection_execution_in_transaction(
                &tx_ord,
                &publication(&fact.version, fact.relation, HeadExpectation::Absent),
                &projection_ordinary.link(&fact.version),
                None,
                &mut auth_ord,
            )
            .unwrap();
    }
    drop(auth_ord);
    tx_ord.commit().unwrap();

    // Compare stored version_json, support_groups, support_links, and execution link JSON.
    let fetch_rows = |conn: &Connection, sql: &str| -> Vec<(String, String)> {
        let mut stmt = conn.prepare(sql).unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let versions_sql =
        "SELECT version_id, version_json FROM provenance_assertion_versions ORDER BY version_id";
    let groups_sql = "SELECT group_id, group_json FROM evidence_support_groups ORDER BY group_id";
    let supports_sql = "SELECT link_id, link_json FROM evidence_support_links ORDER BY link_id";
    assert_eq!(
        fetch_rows(&fixture_prepared.connection, versions_sql).len(),
        fetch_rows(&fixture_ordinary.connection, versions_sql).len()
    );
    assert_eq!(
        fetch_rows(&fixture_prepared.connection, groups_sql),
        fetch_rows(&fixture_ordinary.connection, groups_sql)
    );
    for fact in &verified.page().facts {
        let id = fact.version.identity().version_id();
        let prep_json: String = fixture_prepared
            .connection
            .query_row(
                "SELECT version_json FROM provenance_assertion_versions WHERE version_id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        let ord_json: String = fixture_ordinary
            .connection
            .query_row(
                "SELECT version_json FROM provenance_assertion_versions WHERE version_id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(prep_json, ord_json);
    }
    assert_eq!(
        fetch_rows(&fixture_prepared.connection, supports_sql),
        fetch_rows(&fixture_ordinary.connection, supports_sql)
    );

    // Single-record limit enforcement during prepare_serial.
    let mut oversized_def = fixture_prepared
        .fact("oversized", Confidence::Candidate)
        .definition()
        .clone();
    oversized_def.payload = json!({ "blob": "x".repeat(MAX_LINEAGE_RECORD_BYTES) });
    let oversized_page = verified_page(vec![SealedLineageFact {
        version: AssertionSemanticVersion::new(oversized_def).unwrap(),
        relation: LineageRelationKind::Observation,
        verification: projection_prepared.link.verification().kind(),
        coverage: None,
        record: None,
    }]);
    assert!(matches!(
        PreparedProjectionBatch::prepare_serial(
            &oversized_page,
            &binding,
            0..1,
            MAX_LINEAGE_RECORD_BYTES * 8,
        ),
        Err(LineageRepoError::Limit("record bytes"))
    ));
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
