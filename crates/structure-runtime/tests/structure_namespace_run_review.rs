#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_layer_fixture.rs"]
mod layers;

use std::{collections::BTreeSet, sync::atomic::AtomicBool};

use domain::structure::{
    NamespaceOrdering, NamespaceQuery, SourceCaptureRef, SourceRevisionRef, StructureAttemptRef,
};
use persistence_source::analysis_results::read_analysis_result;
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_namespace_checkpoint_repo::{
        NamespaceCheckpointRecord, NamespacePageCommit, StructureNamespaceCheckpointRepo,
    },
};
use source_kernel::source_runtime::{
    namespace_snapshot::{
        FileNamespaceSnapshot, FILE_NAMESPACE_ORDERING_ID, FILE_NAMESPACE_PROJECTION,
    },
    read_scope::SourceReadScope,
    SourcePublicationLease,
};
use structure_runtime::structure_runtime::{
    NamespaceRun, NamespaceRunError, NamespaceRunMode, NamespaceRunRequest,
};

use fixture::Fixture;
#[path = "support/namespace_processing.rs"]
mod namespace_processing;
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
        let fixture = Fixture::new();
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
        let fence = proof.fence_connection(&fixture.connection);
        SourceRevisionRepo::new(&fixture.connection)
            .require_current(&unrelated.source)
            .unwrap();
        assert!(publication.owns_failure_state());
        publication.validate().unwrap();
        let accepted = fixture.connection.unchecked_transaction().unwrap();
        assert_eq!(
            accepted
                .execute(
                    "UPDATE cases SET notes='namespace hook valid' WHERE id=?1",
                    [&fixture.case_id.0],
                )
                .unwrap(),
            1
        );
        accepted.commit().unwrap();
        proof.validate().unwrap();
        publication.validate().unwrap();
        let original: Option<String> = fixture
            .connection
            .query_row(
                "SELECT notes FROM cases WHERE id=?1",
                [&fixture.case_id.0],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(original.as_deref(), Some("namespace hook valid"));
        drop(proof);
        let transaction = fixture.connection.unchecked_transaction().unwrap();
        assert_eq!(
            transaction
                .execute(
                    "UPDATE cases SET notes='namespace review pending' WHERE id=?1",
                    [&fixture.case_id.0],
                )
                .unwrap(),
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
        let error = transaction.commit().unwrap_err();
        assert!(matches!(
            error,
            rusqlite::Error::SqliteFailure(error, _)
                if error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_COMMITHOOK
        ));
        assert!(fixture.connection.is_autocommit());
        let after: Option<String> = fixture
            .connection
            .query_row(
                "SELECT notes FROM cases WHERE id=?1",
                [&fixture.case_id.0],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(after, original);
        drop(fence);
        assert_eq!(
            fixture
                .connection
                .execute(
                    "UPDATE cases SET notes='namespace hook released' WHERE id=?1",
                    [&fixture.case_id.0],
                )
                .unwrap(),
            1
        );
    }
}

#[test]
fn inventory_receipt_cannot_resume_a_content_target_including_at_eof() {
    for file_count in [1, 2] {
        let fixture = Fixture::new();
        let files: Vec<(&str, &[u8])> = vec![
            ("evidence/a.txt", b"actual file a"),
            ("evidence/b.txt", b"actual file b"),
        ];
        let capture = layers::logical_source(&fixture, "mode-source", &files[..file_count]);
        let mut inventory = NamespaceRun::open(
            &fixture.connection,
            fixture.root.path(),
            request(
                &fixture,
                &capture.source,
                NamespaceRunMode::Inventory,
                "mode-review",
            ),
        )
        .unwrap();
        assert!(inventory
            .advance(
                &fixture.connection,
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
        let content_request = || {
            request(
                &fixture,
                &capture.source,
                NamespaceRunMode::VerifyContent { ranges: None },
                "mode-review",
            )
        };
        let content =
            NamespaceRun::open(&fixture.connection, fixture.root.path(), content_request())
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
        assert!(matches!(
            NamespaceRun::open(&fixture.connection, fixture.root.path(), content_request()),
            Err(NamespaceRunError::InvalidCheckpoint)
        ));
        assert_eq!(stored_checkpoint(&fixture, &pending), committed);
    }
}

#[test]
fn real_inventory_receipt_from_another_attempt_cannot_authorize_checkpoint_restore() {
    let fixture = Fixture::new();
    let capture =
        layers::logical_source(&fixture, "attempt-source", &[("evidence/a.txt", b"file a")]);
    let mut completed = NamespaceRun::open(
        &fixture.connection,
        fixture.root.path(),
        request(
            &fixture,
            &capture.source,
            NamespaceRunMode::Inventory,
            "completed-review",
        ),
    )
    .unwrap();
    completed
        .advance(
            &fixture.connection,
            fixture.root.path(),
            &AtomicBool::new(false),
        )
        .unwrap();
    let completed_checkpoint = completed.report().checkpoint;
    drop(completed);
    let other_request = || {
        let mut input = request(
            &fixture,
            &capture.source,
            NamespaceRunMode::Inventory,
            "other-attempt",
        );
        input.attempt.attempt_id = "other-actual-attempt".into();
        input.attempt.owner = "other-actual-owner".into();
        input
    };
    let pending = NamespaceRun::open(&fixture.connection, fixture.root.path(), other_request())
        .unwrap()
        .report()
        .checkpoint;
    assert_eq!(pending.target_id, completed_checkpoint.target_id);
    assert_ne!(pending.attempt_id, completed_checkpoint.attempt_id);
    assert_ne!(pending.owner_id, completed_checkpoint.owner_id);
    commit_reference(&fixture, &pending, &completed_checkpoint);
    assert!(matches!(
        NamespaceRun::open(&fixture.connection, fixture.root.path(), other_request()),
        Err(NamespaceRunError::InvalidCheckpoint)
    ));
}

#[test]
fn complete_output_byte_limit_rejects_a_fitting_catalog_page_without_checkpoint_progress() {
    let fixture = Fixture::new();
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
    let mut run = NamespaceRun::open(&fixture.connection, fixture.root.path(), input).unwrap();
    let pending = run.report().checkpoint;
    for _ in 0..2 {
        let error = run
            .advance(
                &fixture.connection,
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
