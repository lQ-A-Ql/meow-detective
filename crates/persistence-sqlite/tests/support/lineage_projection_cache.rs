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
            &mut fixture,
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
        let payload =
            lineage_fixtures::source_revision_json(&fixture.connection, &fixture.facts.source)
                .unwrap();
        let evidence = SnapshotExecutionEvidence::native(
            &receipt,
            "catalog",
            &serde_json::from_str(&payload).unwrap(),
        )
        .unwrap();
        let reads = lineage_fixtures::checkpoint_reads(&mut fixture.connection);
        let facts = &fixture.facts;
        let cache = fixture
            .connection
            .with_immediate_tx::<_, LineageRepoError>(|transaction| {
                let repository = EvidenceLineageRepo::new(transaction);
                let mut authority = repository
                    .projection_execution_authority(transaction, &projection.claim, 101, None)
                    .unwrap();
                for position in 0..8 {
                    let version =
                        facts.fact(&format!("snapshot-fact-{position}"), Confidence::Candidate);
                    repository
                        .publish_projection_execution_in_transaction(
                            transaction,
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
                authority.complete_page(
                    transaction,
                    &projection.claim,
                    &ProjectionProgress {
                        completed_items: 1,
                        cursor: Some("next".into()),
                    },
                    2,
                    101,
                    100_000,
                )
            })
            .unwrap();
        let other =
            CaseWriteSession::open_existing(&fixture.directory.path().join("app.db")).unwrap();
        let mutation = if external {
            &other
        } else {
            &fixture.connection
        };
        lineage_fixtures::delete_snapshot_checkpoint(mutation, "case-a", &receipt.id).unwrap();
        with_rollback(&mut fixture.connection, |transaction| {
            let repository = EvidenceLineageRepo::new(transaction);
            let mut authority = repository
                .projection_execution_authority(transaction, &projection.claim, 102, Some(cache))
                .unwrap();
            let version = facts.fact("snapshot-checkpoint-removed", Confidence::Candidate);
            assert!(matches!(
                repository.publish_projection_execution_in_transaction(
                    transaction,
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
            Ok(())
        });
    }
}

#[test]
fn projection_page_failure_reverts_earlier_facts_even_if_the_caller_commits() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "atomic-projection-page");
    let valid = fixture.facts.fact("valid-page-fact", Confidence::Candidate);
    let foreign = SourceRevisionRepo::new(&fixture.connection)
        .current("case-a", "alternate-a")
        .unwrap()
        .0;
    let invalid = fact(
        "foreign-page-fact",
        EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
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
        LineageRows::AssertionVersions,
        LineageRows::SupportLinks,
        LineageRows::ExecutionLinks,
        LineageRows::AssertionHeads,
        LineageRows::Ledger,
        LineageRows::Audit,
    ];
    let before = tables.map(|table| count(&fixture.connection, table));
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|transaction| {
            let repository = EvidenceLineageRepo::new(transaction);
            let mut authority = repository
                .projection_execution_authority(transaction, &projection.claim, 101, None)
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
                    transaction,
                    &batch,
                    "system",
                    None,
                    &mut authority,
                ),
                Err(LineageRepoError::Binding("execution fixed source inputs")),
            ));
            Ok(())
        })
        .unwrap();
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
    let mut fixture_prepared = Fixture::new();
    let projection_prepared = ProjectionFixture::new(&mut fixture_prepared, "prepared-match");
    let mut fixture_ordinary = Fixture::new();
    let projection_ordinary = ProjectionFixture::new(&mut fixture_ordinary, "prepared-match");

    let build_facts = |fixture: &Fixture, projection: &ProjectionFixture| {
        let mut leaf_def = fixture
            .facts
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
                EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap(),
                "primary",
                EvidenceScope::subject(),
                None,
            )
            .unwrap()],
        )
        .unwrap();
        let mut def = fixture
            .facts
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
    let binding = fixture_prepared
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            let mut auth = repo
                .projection_execution_authority(tx, &projection_prepared.claim, 101, None)
                .unwrap();
            let binding = auth.binding().clone();

            // Limit enforcement: max_bytes smaller than batch fails with Limit.
            let batch0 =
                PreparedProjectionBatch::prepare_serial(&verified, &binding, 0..1, 1024 * 1024)
                    .unwrap();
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
            let wrong_batch = PreparedProjectionBatch::prepare_serial(
                &verified,
                &wrong_binding,
                0..1,
                1024 * 1024,
            )
            .unwrap();
            assert!(matches!(
                repo.publish_prepared_projection_batch_in_transaction(
                    tx,
                    &wrong_batch,
                    "system",
                    None,
                    &mut auth,
                ),
                Err(LineageRepoError::Binding("projection execution authority"))
            ));

            let batch1 =
                PreparedProjectionBatch::prepare_serial(&verified, &binding, 1..2, 1024 * 1024)
                    .unwrap();
            assert_eq!(batch0.range(), 0..1);
            assert_eq!(batch1.range(), 1..2);
            repo.publish_prepared_projection_batch_in_transaction(
                tx, &batch0, "system", None, &mut auth,
            )
            .unwrap();
            repo.publish_prepared_projection_batch_in_transaction(
                tx, &batch1, "system", None, &mut auth,
            )
            .unwrap();
            Ok(binding)
        })
        .unwrap();

    // Publish identical facts through single-item ordinary projection path.
    let ordinary_facts = build_facts(&fixture_ordinary, &projection_ordinary);
    fixture_ordinary
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx_ord| {
            let repo_ord = EvidenceLineageRepo::new(tx_ord);
            let mut auth_ord = repo_ord
                .projection_execution_authority(tx_ord, &projection_ordinary.claim, 101, None)
                .unwrap();
            for fact in ordinary_facts.iter().rev() {
                repo_ord
                    .publish_projection_execution_in_transaction(
                        tx_ord,
                        &publication(&fact.version, fact.relation, HeadExpectation::Absent),
                        &projection_ordinary.link(&fact.version),
                        None,
                        &mut auth_ord,
                    )
                    .unwrap();
            }
            Ok(())
        })
        .unwrap();

    // Compare stored version JSON, support groups, and support links.
    assert_eq!(
        lineage_fixtures::assertion_rows(&fixture_prepared.connection)
            .unwrap()
            .len(),
        lineage_fixtures::assertion_rows(&fixture_ordinary.connection)
            .unwrap()
            .len()
    );
    assert_eq!(
        lineage_fixtures::support_group_rows(&fixture_prepared.connection).unwrap(),
        lineage_fixtures::support_group_rows(&fixture_ordinary.connection).unwrap()
    );
    for fact in &verified.page().facts {
        let id = fact.version.identity().version_id();
        let prep_json =
            lineage_fixtures::stored_version(&fixture_prepared.connection, "case-a", id)
                .unwrap()
                .0;
        let ord_json = lineage_fixtures::stored_version(&fixture_ordinary.connection, "case-a", id)
            .unwrap()
            .0;
        assert_eq!(prep_json, ord_json);
    }
    assert_eq!(
        lineage_fixtures::support_link_rows(&fixture_prepared.connection).unwrap(),
        lineage_fixtures::support_link_rows(&fixture_ordinary.connection).unwrap()
    );

    // Single-record limit enforcement during prepare_serial.
    let mut oversized_def = fixture_prepared
        .facts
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

fn prepared_page(
    fixture: &mut Fixture,
    projection: &ProjectionFixture,
    original: &AssertionSemanticVersion,
    commit: bool,
) -> (AssertionSemanticVersion, ProjectionExecutionCache) {
    let consumer = fact(
        "cached-page-consumer",
        EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap(),
        vec![EvidenceRef::assertion(original.identity().clone()).unwrap()],
        Confidence::Candidate,
    );
    let prepare = |transaction: &mut CaseWriteTx<'_>| {
        let mut authority = EvidenceLineageRepo::new(transaction)
            .projection_execution_authority(transaction, &projection.claim, 101, None)
            .unwrap();
        projection
            .publish(transaction, &consumer, &mut authority)
            .unwrap();
        let cache = authority
            .complete_page(
                transaction,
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
        Ok((consumer, cache))
    };
    if commit {
        fixture
            .connection
            .with_immediate_tx::<_, LineageRepoError>(prepare)
            .unwrap()
    } else {
        with_rollback(&mut fixture.connection, prepare)
    }
}

#[test]
fn committed_projection_cache_rechecks_local_and_external_required_link_changes() {
    for external in [false, true] {
        let mut fixture = Fixture::new();
        let projection = ProjectionFixture::new(&mut fixture, "cached-output-links");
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
            vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
            Confidence::Candidate,
        );
        fixture.publish(&original);
        let (consumer, cache) = prepared_page(&mut fixture, &projection, &original, true);
        let other =
            CaseWriteSession::open_existing(&fixture.directory.path().join("app.db")).unwrap();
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
        let facts = &fixture.facts;
        with_rollback(&mut fixture.connection, |transaction| {
            let repository = EvidenceLineageRepo::new(transaction);
            let mut authority = repository
                .projection_execution_authority(transaction, &projection.claim, 102, Some(cache))
                .unwrap();
            let next = fact(
                "consumer-after-page-change",
                EvidenceRef::source_revision(facts.source.clone()).unwrap(),
                vec![EvidenceRef::assertion(consumer.identity().clone()).unwrap()],
                Confidence::Candidate,
            );
            assert!(matches!(
                projection.publish(transaction, &next, &mut authority),
                Err(LineageRepoError::StaleRevision),
            ));
            assert!(repository
                .version("case-a", next.identity().version_id())
                .unwrap()
                .is_none());
            Ok(())
        });
    }
}

#[test]
fn rolled_back_projection_page_cannot_reuse_its_validation_cache() {
    let mut fixture = Fixture::new();
    let projection = ProjectionFixture::new(&mut fixture, "rolled-back-page");
    let original = fixture
        .facts
        .fact("original-page-input", Confidence::Candidate);
    fixture.publish(&original);
    let (consumer, cache) = prepared_page(&mut fixture, &projection, &original, false);
    let facts = &fixture.facts;
    with_rollback(&mut fixture.connection, |transaction| {
        let repository = EvidenceLineageRepo::new(transaction);
        let mut authority = repository
            .projection_execution_authority(transaction, &projection.claim, 102, Some(cache))
            .unwrap();
        let next = fact(
            "consumer-after-rollback",
            EvidenceRef::source_revision(facts.source.clone()).unwrap(),
            vec![EvidenceRef::assertion(consumer.identity().clone()).unwrap()],
            Confidence::Candidate,
        );
        assert!(projection
            .publish(transaction, &next, &mut authority)
            .is_err());
        assert!(repository
            .version("case-a", next.identity().version_id())
            .unwrap()
            .is_none());
        Ok(())
    });
}

#[test]
fn committed_projection_cache_rechecks_local_and_external_projection_owner_changes() {
    for external in [false, true] {
        let mut fixture = Fixture::new();
        let projection = ProjectionFixture::new(&mut fixture, "cached-projection-owner");
        let original = fixture
            .facts
            .fact("projection-owner-input", Confidence::Candidate);
        fixture.publish(&original);
        let (_, cache) = prepared_page(&mut fixture, &projection, &original, true);
        let other =
            CaseWriteSession::open_existing(&fixture.directory.path().join("app.db")).unwrap();
        let connection = if external {
            &other
        } else {
            &fixture.connection
        };
        assert_eq!(
            lineage_fixtures::set_projection_lease(
                connection,
                "case-a",
                &projection.claim.intent_id,
                101,
            )
            .unwrap(),
            1
        );
        with_rollback(&mut fixture.connection, |transaction| {
            assert!(EvidenceLineageRepo::new(transaction)
                .projection_execution_authority(transaction, &projection.claim, 102, Some(cache))
                .is_err());
            Ok(())
        });
    }
}
