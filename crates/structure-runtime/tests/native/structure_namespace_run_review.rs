use crate::{fixture, layers, namespace_processing};

use std::{collections::BTreeSet, sync::atomic::AtomicBool};

use domain::structure::{
    NamespaceOrdering, NamespaceQuery, SourceCaptureRef, SourceRevisionRef, StructureAttemptRef,
};
use persistence_source::analysis_results::read_analysis_result;
use persistence_sqlite::repositories::NamespaceCheckpointRecord;
use persistence_sqlite::repositories::NamespacePageCommit;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureNamespaceCheckpointRepo;
use source_kernel::source_runtime::FileNamespaceSnapshot;
use source_kernel::source_runtime::SourcePublicationLease;
use source_kernel::source_runtime::SourceReadScope;
use source_kernel::source_runtime::FILE_NAMESPACE_ORDERING_ID;
use source_kernel::source_runtime::FILE_NAMESPACE_PROJECTION;
use structure_runtime::structure_runtime::{
    NamespaceRun, NamespaceRunError, NamespaceRunMode, NamespaceRunRequest,
};

use fixture::Fixture;
use namespace_processing::validate_namespace_for_processing;

fn request(
    fixture: &Fixture,
    source: &SourceRevisionRef,
    mode: NamespaceRunMode,
    run_id: &str,
) -> NamespaceRunRequest {
    let (_, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&source.case_id, &source.source_id)
        .unwrap();
    let capture = SourceCaptureRef::new(source.clone(), content.acquisition_id).unwrap();
    NamespaceRunRequest {
        source: source.clone(),
        query: NamespaceQuery {
            filters: BTreeSet::new(),
            fields: BTreeSet::from([FILE_NAMESPACE_PROJECTION.into()]),
            ordering: NamespaceOrdering::Native {
                ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
            },
            page_size: 1,
            cursor: None,
        },
        root_id: None,
        mode,
        policy: fixture.request(vec![capture]).resource_policy,
        run_id: run_id.into(),
        attempt: StructureAttemptRef {
            attempt_id: "namespace-review-attempt".into(),
            owner: "namespace-review-owner".into(),
        },
    }
}

fn stored_checkpoint(
    fixture: &Fixture,
    expected: &NamespaceCheckpointRecord,
) -> NamespaceCheckpointRecord {
    StructureNamespaceCheckpointRepo::new(&fixture.connection)
        .get(&expected.case_id, &expected.run_id, &expected.target_id)
        .unwrap()
        .unwrap()
}

fn commit_reference(
    fixture: &Fixture,
    pending: &NamespaceCheckpointRecord,
    actual: &NamespaceCheckpointRecord,
) {
    assert_eq!(pending.next_page, 0);
    assert_eq!(actual.next_page, 1);
    assert_eq!(pending.snapshot_id, actual.snapshot_id);
    assert_eq!(pending.query_sha256, actual.query_sha256);
    let page = NamespacePageCommit {
        first_ordinal: 0,
        object_count: actual.next_ordinal,
        page_sha256: actual.last_page_sha256.clone().unwrap(),
        next_cursor: actual.next_cursor.clone(),
        eof: actual.eof,
        output_receipt: actual.output_receipt.clone().unwrap(),
    };
    let committed = StructureNamespaceCheckpointRepo::new(&fixture.connection)
        .commit_page(pending, &page)
        .unwrap()
        .unwrap();
    assert_eq!(committed, stored_checkpoint(fixture, pending));
}

#[test]
fn snapshot_fence_keeps_its_scope_after_proof_drop_and_rejects_revoked_sqlite_commits() {
    for revoke_generation in [false, true] {
        let mut fixture = Fixture::new();
        let unrelated = fixture.source("unrelated-hook", b"unrelated acquired evidence");
        let capture =
            layers::logical_source(&fixture, "hook-source", &[("evidence/a.txt", b"file a")]);
        let publication = SourcePublicationLease::acquire_verified_scope(
            SourceReadScope::acquire(fixture.root.path(), &capture.source).unwrap(),
        )
        .unwrap();
        let proof = validate_namespace_for_processing(
            fixture.root.path(),
            &capture.source,
            &AtomicBool::new(false),
        )
        .unwrap();
        proof.validate().unwrap();
        let guards = vec![proof.publication_guard()];
        let mut original = None;
        let error = source_kernel::source_runtime::SourcePublicationFence::with_case_guards(
            &mut fixture.connection,
            guards,
            |connection| {
                SourceRevisionRepo::new(&*connection)
                    .require_current(&unrelated.source)
                    .unwrap();
                assert!(publication.owns_failure_state());
                publication.validate().unwrap();
                connection.with_immediate_tx(|transaction| {
                    assert_eq!(
                        persistence_sqlite::test_fixtures::set_case_notes(
                            transaction,
                            &fixture.case_id.0,
                            "namespace hook valid"
                        )?,
                        1
                    );
                    Ok::<_, structure_runtime::structure_runtime::RuntimeError>(())
                })?;
                proof.validate().unwrap();
                publication.validate().unwrap();
                original =
                    persistence_sqlite::test_fixtures::case_notes(&*connection, &fixture.case_id.0)
                        .unwrap();
                assert_eq!(original.as_deref(), Some("namespace hook valid"));
                drop(proof);
                connection.with_immediate_tx(|transaction| {
                    assert_eq!(
                        persistence_sqlite::test_fixtures::set_case_notes(
                            transaction,
                            &fixture.case_id.0,
                            "namespace review pending"
                        )?,
                        1
                    );
                    if revoke_generation {
                        domain::structure::revoke_source_generation(
                            &capture.source.case_id,
                            &capture.source.source_id,
                        );
                    } else {
                        source_kernel::source_runtime::invalidate_source(
                            &capture.source.case_id,
                            &capture.source.source_id,
                        );
                    }
                    Ok::<_, structure_runtime::structure_runtime::RuntimeError>(())
                })
            },
        )
        .unwrap_err();
        let structure_runtime::structure_runtime::RuntimeError::Database(error) = error else {
            panic!("expected rejected commit")
        };
        assert!(persistence_sqlite::test_fixtures::is_commit_rejected(
            &error
        ));
        assert!(!fixture.connection.in_transaction());
        let after =
            persistence_sqlite::test_fixtures::case_notes(&fixture.connection, &fixture.case_id.0)
                .unwrap();
        assert_eq!(after, original);
        assert_eq!(
            persistence_sqlite::test_fixtures::set_case_notes(
                &fixture.connection,
                &fixture.case_id.0,
                "namespace hook released"
            )
            .unwrap(),
            1
        );
    }
}

#[test]
fn inventory_receipt_cannot_resume_a_content_target_including_at_eof() {
    for file_count in [1, 2] {
        let mut fixture = Fixture::new();
        let files: Vec<(&str, &[u8])> = vec![
            ("evidence/a.txt", b"actual file a"),
            ("evidence/b.txt", b"actual file b"),
        ];
        let capture = layers::logical_source(&fixture, "mode-source", &files[..file_count]);
        let inventory_input = request(
            &fixture,
            &capture.source,
            NamespaceRunMode::Inventory,
            "mode-review",
        );
        let mut inventory = NamespaceRun::open(
            &mut fixture.connection,
            fixture.root.path(),
            inventory_input,
        )
        .unwrap();
        assert!(inventory
            .advance(
                &mut fixture.connection,
                fixture.root.path(),
                &AtomicBool::new(false),
            )
            .unwrap());
        let inventory_report = inventory.report();
        let inventory_result = read_analysis_result(
            fixture.root.path(),
            &capture.source,
            inventory_report
                .checkpoint
                .output_receipt
                .as_deref()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            inventory_result.receipt.target_id,
            inventory_report.checkpoint.target_id
        );
        assert_eq!(
            inventory_result.output["fileReceipts"],
            serde_json::json!([])
        );
        assert_eq!(inventory_report.checkpoint.eof, file_count == 1);
        drop(inventory);
        let content_request = request(
            &fixture,
            &capture.source,
            NamespaceRunMode::VerifyContent { ranges: None },
            "mode-review",
        );
        let content = NamespaceRun::open(
            &mut fixture.connection,
            fixture.root.path(),
            content_request,
        )
        .unwrap();
        let pending = content.report().checkpoint;
        assert_ne!(pending.target_id, inventory_result.receipt.target_id);
        drop(content);
        // Exercise restore with an incorrect control reference to a real sealed Inventory result.
        commit_reference(&fixture, &pending, &inventory_report.checkpoint);
        let committed = stored_checkpoint(&fixture, &pending);
        assert_eq!(
            committed.verified_objects,
            inventory_report.checkpoint.verified_objects
        );
        let rejected_content_request = request(
            &fixture,
            &capture.source,
            NamespaceRunMode::VerifyContent { ranges: None },
            "mode-review",
        );
        assert!(matches!(
            NamespaceRun::open(
                &mut fixture.connection,
                fixture.root.path(),
                rejected_content_request
            ),
            Err(NamespaceRunError::InvalidCheckpoint)
        ));
        assert_eq!(stored_checkpoint(&fixture, &pending), committed);
    }
}

#[test]
fn real_inventory_receipt_from_another_attempt_cannot_authorize_checkpoint_restore() {
    let mut fixture = Fixture::new();
    let capture =
        layers::logical_source(&fixture, "attempt-source", &[("evidence/a.txt", b"file a")]);
    let completed_input = request(
        &fixture,
        &capture.source,
        NamespaceRunMode::Inventory,
        "completed-review",
    );
    let mut completed = NamespaceRun::open(
        &mut fixture.connection,
        fixture.root.path(),
        completed_input,
    )
    .unwrap();
    completed
        .advance(
            &mut fixture.connection,
            fixture.root.path(),
            &AtomicBool::new(false),
        )
        .unwrap();
    let completed_checkpoint = completed.report().checkpoint;
    drop(completed);
    let original_request = request(
        &fixture,
        &capture.source,
        NamespaceRunMode::Inventory,
        "completed-review",
    );
    let restored = NamespaceRun::open(
        &mut fixture.connection,
        fixture.root.path(),
        original_request,
    )
    .unwrap()
    .report();
    assert_eq!(restored.checkpoint, completed_checkpoint);
    assert_eq!(
        restored.last_output.unwrap().receipt_id,
        completed_checkpoint.output_receipt.clone().unwrap()
    );

    let mut other_request = request(
        &fixture,
        &capture.source,
        NamespaceRunMode::Inventory,
        "other-attempt",
    );
    other_request.attempt.attempt_id = "other-actual-attempt".into();
    other_request.attempt.owner = "other-actual-owner".into();
    let pending = NamespaceRun::open(&mut fixture.connection, fixture.root.path(), other_request)
        .unwrap()
        .report()
        .checkpoint;
    assert_eq!(pending.target_id, completed_checkpoint.target_id);
    assert_ne!(pending.attempt_id, completed_checkpoint.attempt_id);
    assert_ne!(pending.owner_id, completed_checkpoint.owner_id);
    commit_reference(&fixture, &pending, &completed_checkpoint);
    let mut rejected_other_request = request(
        &fixture,
        &capture.source,
        NamespaceRunMode::Inventory,
        "other-attempt",
    );
    rejected_other_request.attempt.attempt_id = "other-actual-attempt".into();
    rejected_other_request.attempt.owner = "other-actual-owner".into();
    let committed = stored_checkpoint(&fixture, &pending);
    let error = NamespaceRun::open(
        &mut fixture.connection,
        fixture.root.path(),
        rejected_other_request,
    )
    .err();
    assert!(
        matches!(error, Some(NamespaceRunError::InvalidCheckpoint)),
        "expected attempt-mismatched checkpoint rejection, got {error:?}"
    );
    assert_eq!(stored_checkpoint(&fixture, &pending), committed);
}

#[test]
fn complete_output_byte_limit_rejects_a_fitting_catalog_page_without_checkpoint_progress() {
    let mut fixture = Fixture::new();
    let capture =
        layers::logical_source(&fixture, "budget-source", &[("evidence/a.txt", b"file a")]);
    let mut input = request(
        &fixture,
        &capture.source,
        NamespaceRunMode::Inventory,
        "output-budget",
    );
    let mut probe = FileNamespaceSnapshot::open(
        fixture.root.path(),
        capture.source.clone(),
        input.query.clone(),
        None,
        input.policy.page_bytes,
    )
    .unwrap();
    let page = probe.page(None).unwrap();
    assert!(page.eof_witness.is_some());
    input.policy.page_bytes = serde_json::to_vec(&page).unwrap().len() as u64;
    let limit = input.policy.page_bytes;
    drop(probe);
    let mut run = NamespaceRun::open(&mut fixture.connection, fixture.root.path(), input).unwrap();
    let pending = run.report().checkpoint;
    for _ in 0..2 {
        let error = run
            .advance(
                &mut fixture.connection,
                fixture.root.path(),
                &AtomicBool::new(false),
            )
            .unwrap_err();
        assert!(matches!(
            error,
            NamespaceRunError::OutputBytes { required, limit: actual_limit }
                if actual_limit == limit && required > limit
        ));
        let report = run.report();
        assert_eq!(report.checkpoint, pending);
        assert_eq!(report.checkpoint.next_page, 0);
        assert_eq!(report.checkpoint.next_ordinal, 0);
        assert_eq!(report.checkpoint.verified_objects, 0);
        assert!(report.last_output.is_none());
        assert_eq!(stored_checkpoint(&fixture, &pending), pending);
    }
    assert!(!fixture
        .root
        .path()
        .join("sources")
        .join(&capture.source.source_id)
        .join("analysis-results")
        .exists());
}
