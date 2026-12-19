use chrono::Utc;
use domain::{CaseId, CaseMeta};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::ReadCancellation;
use persistence_sqlite::ReadOnlyDbPool;
use persistence_sqlite::{runner, CaseReadSession, CaseWriteSession, DbError};
use std::sync::Arc;

fn make_case(id: &str, name: &str) -> CaseMeta {
    CaseMeta {
        id: CaseId(id.to_string()),
        name: name.to_string(),
        number: Some(format!("NUM-{id}")),
        examiner: Some("investigator".to_string()),
        notes: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

fn setup_case_db() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let raw_root = dir.path().join("case");
    std::fs::create_dir_all(&raw_root).unwrap();
    let case_root = std::fs::canonicalize(&raw_root).unwrap();
    let db_path = case_root.join("app.db");
    let writer = CaseWriteSession::open_or_create(&db_path).unwrap();
    writer.run_migrations().unwrap();
    (dir, case_root, db_path)
}

#[test]
fn write_session_opens_migrates_and_resolves_case_root() {
    let (_dir, case_root, db_path) = setup_case_db();
    let writer = CaseWriteSession::open_existing(&db_path).unwrap();
    assert_eq!(
        writer.case_root().unwrap().as_deref(),
        Some(case_root.as_path())
    );
    assert_eq!(
        writer.current_schema_version().unwrap().as_deref(),
        Some(runner::latest_version())
    );
    assert!(!writer.in_transaction());

    let reader = CaseReadSession::open(&db_path).unwrap();
    assert_eq!(
        reader.case_root().unwrap().as_deref(),
        Some(case_root.as_path())
    );
    assert_eq!(
        reader.current_schema_version().unwrap().as_deref(),
        Some(runner::latest_version())
    );
}

#[test]
fn immediate_and_deferred_transactions_commit_and_roll_back_cleanly() {
    let (_dir, _case_root, db_path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&db_path).unwrap();
    let c1 = make_case("case-1", "Committed Immediate");
    let c2 = make_case("case-2", "Rolled Back Immediate");
    let c3 = make_case("case-3", "Committed Deferred");
    let c4 = make_case("case-4", "Rolled Back Deferred");

    writer
        .with_immediate_tx(|tx| CaseRepo::new(tx).create(&c1))
        .unwrap();
    assert!(!writer.in_transaction());

    let err = writer
        .with_immediate_tx::<(), DbError>(|tx| {
            CaseRepo::new(tx).create(&c2)?;
            Err(DbError::System("abort immediate".into()))
        })
        .unwrap_err();
    assert!(matches!(err, DbError::System(_)));
    assert!(!writer.in_transaction());

    writer
        .with_deferred_tx(|tx| CaseRepo::new(tx).create(&c3))
        .unwrap();
    assert!(!writer.in_transaction());

    let err = writer
        .with_deferred_tx::<(), DbError>(|tx| {
            CaseRepo::new(tx).create(&c4)?;
            Err(DbError::System("abort deferred".into()))
        })
        .unwrap_err();
    assert!(matches!(err, DbError::System(_)));
    assert!(!writer.in_transaction());

    let reader = CaseReadSession::open(&db_path).unwrap();
    let pool = ReadOnlyDbPool::open(&db_path).unwrap();
    let pooled = pool.acquire_session().unwrap();
    for handle in [&reader, &pooled] {
        assert_eq!(
            CaseRepo::new(handle)
                .find_by_id(&c1.id)
                .unwrap()
                .unwrap()
                .name,
            "Committed Immediate"
        );
        assert!(CaseRepo::new(handle).find_by_id(&c2.id).unwrap().is_none());
        assert_eq!(
            CaseRepo::new(handle)
                .find_by_id(&c3.id)
                .unwrap()
                .unwrap()
                .name,
            "Committed Deferred"
        );
        assert!(CaseRepo::new(handle).find_by_id(&c4.id).unwrap().is_none());
    }
}

#[test]
fn read_snapshot_isolates_concurrent_commits_and_pool_honors_cancellation() {
    let (_dir, case_root, db_path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&db_path).unwrap();
    let initial = make_case("case-init", "Initial");
    let concurrent = make_case("case-concurrent", "Concurrent");
    writer
        .with_immediate_tx(|tx| CaseRepo::new(tx).create(&initial))
        .unwrap();

    let pool = ReadOnlyDbPool::open(&db_path).unwrap();
    let mut pooled = pool.acquire_session().unwrap();
    pooled
        .with_read_snapshot(|snapshot| -> persistence_sqlite::DbResult<()> {
            assert_eq!(snapshot.case_root()?.as_deref(), Some(case_root.as_path()));
            assert_eq!(
                CaseRepo::new(snapshot)
                    .find_by_id(&initial.id)?
                    .unwrap()
                    .name,
                "Initial"
            );
            assert!(CaseRepo::new(snapshot)
                .find_by_id(&concurrent.id)?
                .is_none());

            writer.with_immediate_tx(|tx| CaseRepo::new(tx).create(&concurrent))?;

            // Snapshot must stay isolated until with_read_snapshot exits.
            assert!(CaseRepo::new(snapshot)
                .find_by_id(&concurrent.id)?
                .is_none());
            Ok(())
        })
        .unwrap();

    assert_eq!(
        CaseRepo::new(&pooled)
            .find_by_id(&concurrent.id)
            .unwrap()
            .unwrap()
            .name,
        "Concurrent"
    );
    drop(pooled);

    let cancellation = Arc::new(ReadCancellation::default());
    cancellation.cancel();
    let guard = cancellation.enter();
    let cancelled = pool.acquire_session().unwrap_err();
    assert!(matches!(cancelled, DbError::ReadCancelled));
    drop(guard);

    assert!(pool.acquire_session().is_ok());
}

#[test]
fn panic_rolls_back_the_write_and_releases_the_scoped_read_transaction() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let case = make_case("panic-case", "Must not commit");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _: Result<(), DbError> = writer.with_immediate_tx(|tx| {
            CaseRepo::new(tx).create(&case)?;
            panic!("abort scoped write");
        });
    }));
    assert!(result.is_err());
    assert!(!writer.in_transaction());
    let mut reader = CaseReadSession::open(&path).unwrap();
    assert!(CaseRepo::new(&reader)
        .find_by_id(&case.id)
        .unwrap()
        .is_none());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _: Result<(), DbError> = reader.with_read_snapshot(|snapshot| {
            assert!(CaseRepo::new(snapshot).find_by_id(&case.id)?.is_none());
            panic!("abort scoped read");
        });
    }));
    assert!(result.is_err());
    reader
        .with_read_snapshot(|snapshot| CaseRepo::new(snapshot).find_by_id(&case.id))
        .unwrap();
    writer
        .with_immediate_tx(|tx| CaseRepo::new(tx).create(&case))
        .unwrap();
}

#[test]
fn commit_fence_false_commits_and_true_rolls_back_without_publishing_the_case() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let committed = make_case("fence-committed", "Allowed by current source");
    let rejected = make_case("fence-rejected", "Rejected by changed source");

    writer
        .with_commit_fence(
            || false,
            |session| session.with_immediate_tx(|tx| CaseRepo::new(tx).create(&committed)),
        )
        .unwrap();
    let error = writer
        .with_commit_fence(
            || true,
            |session| session.with_immediate_tx(|tx| CaseRepo::new(tx).create(&rejected)),
        )
        .unwrap_err();
    assert!(error.is_commit_hook_rejected());
    assert!(!writer.in_transaction());

    let reader = CaseReadSession::open(&path).unwrap();
    let repository = CaseRepo::new(&reader);
    assert!(repository.find_by_id(&committed.id).unwrap().is_some());
    assert!(repository.find_by_id(&rejected.id).unwrap().is_none());
}

#[test]
fn panic_inside_commit_fence_cleans_up_hook_and_allows_the_next_transaction() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let abandoned = make_case("fence-panic", "Abandoned by panic");
    let after_panic = make_case("fence-after-panic", "Committed after panic");

    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _: Result<(), DbError> = writer.with_commit_fence(
            || true,
            |session| {
                session.with_immediate_tx(|tx| {
                    CaseRepo::new(tx).create(&abandoned)?;
                    panic!("abort before fence commit");
                })
            },
        );
    }));
    assert!(panic.is_err());
    assert!(!writer.in_transaction());
    writer
        .with_immediate_tx(|tx| CaseRepo::new(tx).create(&after_panic))
        .unwrap();
    writer
        .with_commit_fence(
            || false,
            |session| {
                session.with_immediate_tx(|tx| {
                    let mut case = CaseRepo::new(tx).find_by_id(&after_panic.id)?.unwrap();
                    case.notes = Some("second fence installed".into());
                    CaseRepo::new(tx).update(&case)
                })
            },
        )
        .unwrap();

    let reader = CaseReadSession::open(&path).unwrap();
    let repository = CaseRepo::new(&reader);
    assert!(repository.find_by_id(&abandoned.id).unwrap().is_none());
    assert_eq!(
        repository
            .find_by_id(&after_panic.id)
            .unwrap()
            .unwrap()
            .notes
            .as_deref(),
        Some("second fence installed")
    );
}

#[test]
fn panic_in_commit_fence_predicate_rejects_commit_and_allows_the_next_fence() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let rejected = make_case("predicate-panic", "Predicate panic must roll back");
    let committed = make_case("predicate-after-panic", "Next fence may commit");

    let error = writer
        .with_commit_fence(
            || panic!("abort validity check"),
            |session| session.with_immediate_tx(|tx| CaseRepo::new(tx).create(&rejected)),
        )
        .unwrap_err();
    assert!(error.is_commit_hook_rejected());
    assert!(!writer.in_transaction());
    writer
        .with_commit_fence(
            || false,
            |session| session.with_immediate_tx(|tx| CaseRepo::new(tx).create(&committed)),
        )
        .unwrap();

    let reader = CaseReadSession::open(&path).unwrap();
    let repository = CaseRepo::new(&reader);
    assert!(repository.find_by_id(&rejected.id).unwrap().is_none());
    assert!(repository.find_by_id(&committed.id).unwrap().is_some());
}

#[test]
fn nested_commit_fences_require_every_active_predicate_to_allow_the_write() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    for (id, outer_abort, inner_abort) in [
        ("nested-inner-rejects", false, true),
        ("nested-outer-rejects", true, false),
        ("nested-both-allow", false, false),
    ] {
        let case = make_case(id, id);
        let result = writer.with_commit_fence(
            move || outer_abort,
            |outer| {
                outer.with_commit_fence(
                    move || inner_abort,
                    |inner| inner.with_immediate_tx(|tx| CaseRepo::new(tx).create(&case)),
                )
            },
        );
        if outer_abort || inner_abort {
            assert!(matches!(result, Err(ref error) if error.is_commit_hook_rejected()));
        } else {
            assert_eq!(result.unwrap(), case.id);
        }
        assert!(!writer.in_transaction());
        let reader = CaseReadSession::open(&path).unwrap();
        assert_eq!(
            CaseRepo::new(&reader)
                .find_by_id(&case.id)
                .unwrap()
                .is_some(),
            !outer_abort && !inner_abort
        );
    }
}

#[test]
fn nested_predicate_panic_rolls_back_and_cleans_up_every_fence_scope() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let rejected = make_case("nested-predicate-panic", "Nested validity check panics");
    let committed = make_case("nested-after-panic", "Fresh nested fence may commit");
    let result = writer.with_commit_fence(
        || false,
        |outer| {
            outer.with_commit_fence(
                || panic!("nested validity panic"),
                |inner| inner.with_immediate_tx(|tx| CaseRepo::new(tx).create(&rejected)),
            )
        },
    );
    assert!(matches!(result, Err(ref error) if error.is_commit_hook_rejected()));
    assert!(!writer.in_transaction());
    writer
        .with_commit_fence(
            || false,
            |outer| {
                outer.with_commit_fence(
                    || false,
                    |inner| inner.with_immediate_tx(|tx| CaseRepo::new(tx).create(&committed)),
                )
            },
        )
        .unwrap();
    let reader = CaseReadSession::open(&path).unwrap();
    assert!(CaseRepo::new(&reader)
        .find_by_id(&rejected.id)
        .unwrap()
        .is_none());
    assert!(CaseRepo::new(&reader)
        .find_by_id(&committed.id)
        .unwrap()
        .is_some());
}

#[test]
fn nested_operation_panic_cleans_up_fences_and_preserves_transaction_reuse() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let abandoned = make_case("nested-operation-panic", "Nested operation panics");
    let committed = make_case("nested-operation-recovered", "Fresh fence after panic");
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _: Result<(), DbError> = writer.with_commit_fence(
            || false,
            |outer| {
                outer.with_commit_fence(
                    || false,
                    |inner| {
                        inner.with_immediate_tx(|tx| {
                            CaseRepo::new(tx).create(&abandoned)?;
                            panic!("nested operation panic");
                        })
                    },
                )
            },
        );
    }));
    assert!(panic.is_err());
    assert!(!writer.in_transaction());
    writer
        .with_commit_fence(
            || false,
            |session| session.with_immediate_tx(|tx| CaseRepo::new(tx).create(&committed)),
        )
        .unwrap();
    let reader = CaseReadSession::open(&path).unwrap();
    assert!(CaseRepo::new(&reader)
        .find_by_id(&abandoned.id)
        .unwrap()
        .is_none());
    assert!(CaseRepo::new(&reader)
        .find_by_id(&committed.id)
        .unwrap()
        .is_some());
}

#[test]
fn catching_an_inner_fence_rejection_cannot_reenable_outer_commits() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let first = make_case("nested-sticky-first", "Inner rejection");
    let second = make_case("nested-sticky-second", "Outer retry must reject");
    let result = writer.with_commit_fence(
        || false,
        |outer| {
            let inner_result = outer.with_commit_fence(
                || true,
                |inner| inner.with_immediate_tx(|tx| CaseRepo::new(tx).create(&first)),
            );
            assert!(matches!(inner_result, Err(ref error) if error.is_commit_hook_rejected()));
            outer.with_immediate_tx(|tx| CaseRepo::new(tx).create(&second))
        },
    );
    assert!(matches!(result, Err(ref error) if error.is_commit_hook_rejected()));
    assert!(!writer.in_transaction());
    let reader = CaseReadSession::open(&path).unwrap();
    assert!(CaseRepo::new(&reader)
        .find_by_id(&first.id)
        .unwrap()
        .is_none());
    assert!(CaseRepo::new(&reader)
        .find_by_id(&second.id)
        .unwrap()
        .is_none());
}

#[test]
fn swallowed_nested_commit_rejections_return_typed_revision_changes() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let rejected = make_case("swallowed-rejection", "Suppressed database error");
    let committed = make_case("after-swallowed-rejection", "Fresh scope succeeds");
    let outcome = writer.with_commit_fence::<(), DbError>(
        || false,
        |outer| {
            let inner = outer.with_commit_fence::<(), DbError>(
                || true,
                |owner| {
                    let error = owner
                        .with_immediate_tx(|tx| CaseRepo::new(tx).create(&rejected))
                        .unwrap_err();
                    assert!(error.is_commit_hook_rejected());
                    Ok(())
                },
            );
            assert!(matches!(inner, Err(DbError::SourceRevisionChanged)));
            Ok(())
        },
    );
    assert!(matches!(outcome, Err(DbError::SourceRevisionChanged)));
    assert!(!writer.in_transaction());
    assert!(CaseRepo::new(&writer)
        .find_by_id(&rejected.id)
        .unwrap()
        .is_none());
    writer
        .with_commit_fence(
            || false,
            |owner| owner.with_immediate_tx(|tx| CaseRepo::new(tx).create(&committed)),
        )
        .unwrap();
    assert!(CaseRepo::new(&writer)
        .find_by_id(&committed.id)
        .unwrap()
        .is_some());
}

#[test]
fn callback_error_after_a_rejected_commit_is_preserved() {
    let (_dir, _root, path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&path).unwrap();
    let rejected = make_case("caller-error-rejection", "Must remain absent");
    let outcome = writer.with_commit_fence::<(), DbError>(
        || false,
        |outer| {
            outer.with_commit_fence(
                || true,
                |owner| {
                    let error = owner
                        .with_immediate_tx(|tx| CaseRepo::new(tx).create(&rejected))
                        .unwrap_err();
                    assert!(error.is_commit_hook_rejected());
                    Err(DbError::System("publication callback failure".into()))
                },
            )
        },
    );
    assert!(matches!(outcome, Err(DbError::System(message))
        if message == "publication callback failure"));
    assert!(!writer.in_transaction());
    assert!(CaseRepo::new(&writer)
        .find_by_id(&rejected.id)
        .unwrap()
        .is_none());
}

#[test]
fn case_read_view_requires_the_original_writer_even_for_the_same_database() {
    use persistence_sqlite::CaseReadAccess;
    let (_dir, _root, path) = setup_case_db();
    let writer = CaseWriteSession::open_existing(&path).unwrap();
    let other = CaseWriteSession::open_existing(&path).unwrap();
    let view = writer.read();
    assert!(view.shares_connection(&writer));
    assert!(!view.shares_connection(&other));
}
