use persistence_source::{repositories::source_meta_repo::SourceMetaRepo, SourceWriteSession};
use persistence_sqlite::{DbError, DbResult};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};

fn commit_value(session: &mut SourceWriteSession, key: &str) -> DbResult<()> {
    session
        .with_immediate_tx(|transaction| SourceMetaRepo::new(transaction).write(key, "committed"))
}

fn assert_value(session: &SourceWriteSession, key: &str, expected: Option<&str>) {
    assert_eq!(
        SourceMetaRepo::new(session).read(key).unwrap().as_deref(),
        expected,
    );
}

#[test]
fn nested_fences_check_each_commit_and_restore_the_outer_scope() {
    let mut session = SourceWriteSession::open_in_memory("source").unwrap();
    let outer_checks = Arc::new(AtomicUsize::new(0));
    let inner_checks = Arc::new(AtomicUsize::new(0));
    let outer_predicate = Arc::clone(&outer_checks);
    let inner_predicate = Arc::clone(&inner_checks);

    session
        .with_commit_fence(
            move || {
                outer_predicate.fetch_add(1, Ordering::SeqCst);
                false
            },
            |owner| -> DbResult<()> {
                assert_eq!(outer_checks.load(Ordering::SeqCst), 0);
                owner.with_commit_fence(
                    move || {
                        inner_predicate.fetch_add(1, Ordering::SeqCst);
                        false
                    },
                    |nested| commit_value(nested, "nested"),
                )?;
                assert_eq!(outer_checks.load(Ordering::SeqCst), 1);
                assert_eq!(inner_checks.load(Ordering::SeqCst), 1);
                commit_value(owner, "outer")?;
                assert_eq!(outer_checks.load(Ordering::SeqCst), 2);
                assert_eq!(inner_checks.load(Ordering::SeqCst), 1);
                Ok(())
            },
        )
        .unwrap();

    commit_value(&mut session, "after-scope").unwrap();
    assert_eq!(outer_checks.load(Ordering::SeqCst), 2);
    assert_eq!(inner_checks.load(Ordering::SeqCst), 1);
    for key in ["nested", "outer", "after-scope"] {
        assert_value(&session, key, Some("committed"));
    }
    assert!(!session.in_transaction());
}

#[test]
fn the_outer_fence_still_rejects_commits_after_an_inner_scope_finishes() {
    let mut session = SourceWriteSession::open_in_memory("source").unwrap();
    let abort = Arc::new(AtomicBool::new(false));
    let predicate = Arc::clone(&abort);

    let outcome = session.with_commit_fence(
        move || predicate.load(Ordering::SeqCst),
        |owner| -> DbResult<()> {
            owner.with_commit_fence(|| false, |nested| commit_value(nested, "before-rejection"))?;
            abort.store(true, Ordering::SeqCst);
            assert!(commit_value(owner, "rejected")
                .unwrap_err()
                .is_commit_hook_rejected());
            Ok(())
        },
    );

    assert!(matches!(outcome, Err(DbError::SourceRevisionChanged)));
    assert_value(&session, "before-rejection", Some("committed"));
    assert_value(&session, "rejected", None);
    assert!(!session.in_transaction());
    commit_value(&mut session, "after-rejection").unwrap();
    assert_value(&session, "after-rejection", Some("committed"));
}

#[test]
fn an_inner_rejection_remains_sticky_across_retries_and_later_nested_scopes() {
    let mut session = SourceWriteSession::open_in_memory("source").unwrap();
    let abort = Arc::new(AtomicBool::new(true));
    let predicate = Arc::clone(&abort);

    let outcome = session.with_commit_fence(
        || false,
        |owner| -> DbResult<()> {
            let inner = owner.with_commit_fence(
                move || predicate.load(Ordering::SeqCst),
                |nested| -> DbResult<()> {
                    assert!(commit_value(nested, "first-rejected")
                        .unwrap_err()
                        .is_commit_hook_rejected());
                    Ok(())
                },
            );
            assert!(matches!(inner, Err(DbError::SourceRevisionChanged)));
            abort.store(false, Ordering::SeqCst);
            assert!(commit_value(owner, "retry-rejected")
                .unwrap_err()
                .is_commit_hook_rejected());
            let later = owner.with_commit_fence(
                || false,
                |nested| -> DbResult<()> {
                    assert!(commit_value(nested, "later-rejected")
                        .unwrap_err()
                        .is_commit_hook_rejected());
                    Ok(())
                },
            );
            assert!(matches!(later, Err(DbError::SourceRevisionChanged)));
            Ok(())
        },
    );

    assert!(matches!(outcome, Err(DbError::SourceRevisionChanged)));
    for key in ["first-rejected", "retry-rejected", "later-rejected"] {
        assert_value(&session, key, None);
    }
    assert!(!session.in_transaction());
    commit_value(&mut session, "after-sticky-scope").unwrap();
    assert_value(&session, "after-sticky-scope", Some("committed"));
}

#[test]
fn a_predicate_panic_rejects_the_commit_without_unwinding_through_sqlite() {
    let mut session = SourceWriteSession::open_in_memory("source").unwrap();
    let checks = Arc::new(AtomicUsize::new(0));
    let predicate_checks = Arc::clone(&checks);

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        session.with_commit_fence(
            move || {
                predicate_checks.fetch_add(1, Ordering::SeqCst);
                panic!("source validity predicate failed");
            },
            |owner| commit_value(owner, "panic-rejected"),
        )
    }));

    let result = outcome.expect("predicate panics must be contained by the source commit fence");
    assert!(result.unwrap_err().is_commit_hook_rejected());
    assert_eq!(checks.load(Ordering::SeqCst), 1);
    assert_value(&session, "panic-rejected", None);
    assert!(!session.in_transaction());
    commit_value(&mut session, "after-predicate-panic").unwrap();
    assert_value(&session, "after-predicate-panic", Some("committed"));
    assert_eq!(checks.load(Ordering::SeqCst), 1);
}

#[test]
fn an_operation_panic_rolls_back_and_removes_the_commit_fence() {
    let mut session = SourceWriteSession::open_in_memory("source").unwrap();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        session.with_commit_fence(
            || false,
            |owner| -> DbResult<()> {
                owner.with_immediate_tx(|transaction| -> DbResult<()> {
                    SourceMetaRepo::new(transaction).write("uncommitted", "must-rollback")?;
                    panic!("source operation failed");
                })
            },
        )
    }));

    assert!(outcome.is_err());
    assert_value(&session, "uncommitted", None);
    assert!(!session.in_transaction());
    let rejected = session.with_commit_fence(|| true, |owner| commit_value(owner, "new-fence"));
    assert!(rejected.unwrap_err().is_commit_hook_rejected());
    assert_value(&session, "new-fence", None);
    commit_value(&mut session, "after-operation-panic").unwrap();
    assert_value(&session, "after-operation-panic", Some("committed"));
}

#[test]
fn a_propagated_commit_rejection_preserves_the_database_error() {
    let mut session = SourceWriteSession::open_in_memory("source-propagated-error").unwrap();
    let error = session
        .with_commit_fence(|| true, |owner| commit_value(owner, "rejected"))
        .unwrap_err();
    assert!(error.is_commit_hook_rejected());
    assert_value(&session, "rejected", None);
    assert!(!session.in_transaction());
    commit_value(&mut session, "after-scope").unwrap();
    assert_value(&session, "after-scope", Some("committed"));
}

#[test]
fn an_operation_error_after_rejection_is_preserved_and_retries_stay_rejected() {
    let mut session = SourceWriteSession::open_in_memory("source-sentinel-error").unwrap();
    let abort = Arc::new(AtomicBool::new(true));
    let predicate = Arc::clone(&abort);
    let error = session
        .with_commit_fence(
            move || predicate.load(Ordering::SeqCst),
            |owner| -> DbResult<()> {
                let rejected = commit_value(owner, "first-rejected").unwrap_err();
                assert!(rejected.is_commit_hook_rejected());
                abort.store(false, Ordering::SeqCst);
                let retry = commit_value(owner, "retry-rejected").unwrap_err();
                assert!(retry.is_commit_hook_rejected());
                Err(DbError::System("source operation sentinel".into()))
            },
        )
        .unwrap_err();
    assert!(matches!(error, DbError::System(message) if message == "source operation sentinel"));
    assert_value(&session, "first-rejected", None);
    assert_value(&session, "retry-rejected", None);
    assert!(!session.in_transaction());
    commit_value(&mut session, "after-sentinel").unwrap();
    assert_value(&session, "after-sentinel", Some("committed"));
}
