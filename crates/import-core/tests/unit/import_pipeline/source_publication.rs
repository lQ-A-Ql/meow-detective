use super::*;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::repositories::{
    job_repo::JobRepo, storage_object_repo::StorageObjectRepo,
    structure_observation_repo::StructureObservationRepo,
};
use std::{
    sync::{atomic::Ordering, mpsc, Arc},
    time::Duration,
};

#[path = "source_publication_fixture.rs"]
mod fixture;
use fixture::{assert_unpublished, fixture, publish_catalog, Fixture};

#[test]
fn prepared_native_observations_publish_after_a_competing_case_commit() {
    let Fixture {
        root,
        connection,
        source_connection,
        publication,
        reference,
        runtime,
        native,
    } = fixture();
    assert!(connection.is_autocommit());
    assert_unpublished(&connection, &reference);
    let writer =
        persistence_sqlite::connection::open_existing(&root.path().join("app.db")).unwrap();
    JobRepo::new(&writer)
        .update_progress(&publication.job_id, 50, "other writer")
        .unwrap();
    let operation_id = crate::import_pipeline::source_import_operation_id(
        &publication.source_id,
        &publication.job_id,
    );
    let digest = publication.digest.clone();
    publish_catalog(
        publication,
        &connection,
        &runtime,
        &Arc::new(AtomicBool::new(false)),
        &reference,
    )
    .unwrap();
    assert!(connection.is_autocommit());
    let indexes = StructureObservationRepo::new(&connection)
        .list_published(&reference)
        .unwrap();
    assert_eq!(indexes.len(), native.len());
    for index in indexes {
        let detail = persistence_source::repositories::observation_repo::read_observation_detail(
            &source_connection,
            &index,
        )
        .unwrap();
        let expected = native
            .iter()
            .find(|observation| observation.native_identity == index.native_identity)
            .unwrap();
        assert_eq!(detail.details, expected.details);
        assert_eq!(index.receipt, digest);
        assert_eq!(index.version, expected.version);
    }
    assert_eq!(
        StorageObjectRepo::new(&connection)
            .versions_for_source(&reference.case_id, &reference.source_id)
            .unwrap()
            .len(),
        3
    );
    let operation = StorageControlRepo::new(&connection)
        .find_operation(&operation_id)
        .unwrap()
        .unwrap();
    assert_eq!(operation.state, StorageOperationState::Published);
    assert_eq!(
        operation.expected_batch_digest.as_deref(),
        Some(digest.as_str())
    );
}

fn publish_while_writer_is_active(cancel_after_wait: bool) {
    let Fixture {
        root,
        connection,
        publication,
        reference,
        runtime,
        ..
    } = fixture();
    let transaction = connection.unchecked_transaction().unwrap();
    JobRepo::new(&transaction)
        .update_progress(&publication.job_id, 20, "active writer")
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let path = root.path().join("app.db");
    let (started_tx, started_rx) = mpsc::channel();
    let (result_tx, result_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let cancel_ref = &cancel;
        let runtime_ref = &runtime;
        let expected = &reference;
        scope.spawn(move || {
            let mut worker = persistence_sqlite::connection::open_existing(&path).unwrap();
            worker
                .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
                    if matches!(
                        context.action,
                        rusqlite::hooks::AuthAction::Transaction { .. }
                    ) {
                        let _ = started_tx.send(());
                    }
                    rusqlite::hooks::Authorization::Allow
                }))
                .unwrap();
            result_tx
                .send(publish_catalog(
                    publication,
                    &worker,
                    runtime_ref,
                    cancel_ref,
                    expected,
                ))
                .unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            result_rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        cancel.store(cancel_after_wait, Ordering::Release);
        transaction.commit().unwrap();
        let result = result_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if cancel_after_wait {
            assert_eq!(result.unwrap_err().category(), ErrorCategory::Cancelled);
            assert_unpublished(&connection, &reference);
        } else {
            result.unwrap();
            assert_eq!(
                StructureObservationRepo::new(&connection)
                    .count_published(&reference)
                    .unwrap(),
                2
            );
        }
    });
}

#[test]
fn publication_waits_for_the_writer_before_revision_validation() {
    publish_while_writer_is_active(false);
}

#[test]
fn cancellation_during_writer_admission_prevents_publication() {
    publish_while_writer_is_active(true);
}

#[test]
fn a_stale_revision_after_preparation_cannot_publish_observations_or_receipt() {
    let Fixture {
        root: _root,
        connection,
        publication,
        reference,
        runtime,
        ..
    } = fixture();
    let (_, mut content) = SourceRevisionRepo::new(&connection)
        .current(&reference.case_id, &reference.source_id)
        .unwrap();
    content.acquisition_id = AcquisitionId("replacement-acquisition".into());
    SourceRevisionRepo::new(&connection)
        .bind(&reference.case_id, &reference.source_id, &content, true)
        .unwrap();
    let error = publish_catalog(
        publication,
        &connection,
        &runtime,
        &Arc::new(AtomicBool::new(false)),
        &reference,
    )
    .unwrap_err();
    assert_eq!(error.code(), Some("SOURCE_REVISION_CHANGED"));
    assert_unpublished(&connection, &reference);
}

#[test]
fn missing_operation_rejects_and_rolls_back_observations_and_object_versions() {
    let Fixture {
        root: _root,
        connection,
        publication,
        reference,
        runtime,
        ..
    } = fixture();
    connection
        .execute(
            "DELETE FROM storage_operations WHERE source_id=?1",
            [&reference.source_id],
        )
        .unwrap();
    assert!(publish_catalog(
        publication,
        &connection,
        &runtime,
        &Arc::new(AtomicBool::new(false)),
        &reference,
    )
    .is_err());
    assert_unpublished(&connection, &reference);
}

#[test]
fn revoked_source_cannot_publish_prepared_observations_or_receipt() {
    let Fixture {
        root: _root,
        connection,
        publication,
        reference,
        runtime,
        ..
    } = fixture();
    source_kernel::source_runtime::invalidate_source(&reference.case_id, &reference.source_id);
    assert!(publish_catalog(
        publication,
        &connection,
        &runtime,
        &Arc::new(AtomicBool::new(false)),
        &reference,
    )
    .is_err());
    assert_unpublished(&connection, &reference);
}

#[test]
fn source_revocation_after_index_writes_rejects_the_transaction_commit() {
    let Fixture {
        root: _root,
        mut connection,
        publication,
        reference,
        runtime,
        ..
    } = fixture();
    let case_id = reference.case_id.clone();
    let source_id = reference.source_id.clone();
    connection
        .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                rusqlite::hooks::AuthAction::Update {
                    table_name: "storage_operations",
                    column_name: "expected_batch_digest"
                }
            ) {
                source_kernel::source_runtime::invalidate_source(&case_id, &source_id);
            }
            rusqlite::hooks::Authorization::Allow
        }))
        .unwrap();
    assert!(publish_catalog(
        publication,
        &connection,
        &runtime,
        &Arc::new(AtomicBool::new(false)),
        &reference,
    )
    .is_err());
    assert_unpublished(&connection, &reference);
}

#[test]
fn a_busy_publication_preserves_the_database_error_code() {
    let Fixture {
        root,
        connection,
        publication,
        reference,
        runtime,
        ..
    } = fixture();
    let writer =
        persistence_sqlite::connection::open_existing(&root.path().join("app.db")).unwrap();
    let transaction = writer.unchecked_transaction().unwrap();
    JobRepo::new(&transaction)
        .update_progress(&publication.job_id, 20, "active writer")
        .unwrap();
    connection.busy_timeout(Duration::from_millis(50)).unwrap();
    let error = publish_catalog(
        publication,
        &connection,
        &runtime,
        &Arc::new(AtomicBool::new(false)),
        &reference,
    )
    .unwrap_err();
    assert_eq!(error.code(), Some("DB_BUSY"));
    assert_eq!(error.category(), ErrorCategory::Io);
    assert_eq!(error.recoverable(), Some(true));
    transaction.rollback().unwrap();
    assert_unpublished(&connection, &reference);
}
