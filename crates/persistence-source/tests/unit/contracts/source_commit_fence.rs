use crate::repositories::source_meta_repo::SourceMetaRepo;
use crate::tests::sql_support::SqlTestAccess;
use crate::SourceWriteSession;
use persistence_sqlite::{DbError, DbResult};

#[test]
fn fenced_operation_rolls_back_a_leaked_transaction_and_remains_reusable() {
    let mut session = SourceWriteSession::open_in_memory("source-fence-leak").unwrap();
    let result = session.with_commit_fence(
        || false,
        |session| -> DbResult<()> {
            session.execute_batch("BEGIN IMMEDIATE")?;
            SourceMetaRepo::new(session).write("leaked-transaction", "discard")?;
            Ok(())
        },
    );
    assert!(
        matches!(result, Err(DbError::System(message)) if message.contains("left a transaction open"))
    );
    assert!(!session.in_transaction());
    assert_eq!(
        SourceMetaRepo::new(&session)
            .read("leaked-transaction")
            .unwrap(),
        None
    );
    session
        .with_commit_fence(
            || false,
            |session| {
                session.with_immediate_tx(|transaction| {
                    SourceMetaRepo::new(transaction).write("subsequent", "retained")
                })
            },
        )
        .unwrap();
    assert_eq!(
        SourceMetaRepo::new(&session)
            .read("subsequent")
            .unwrap()
            .as_deref(),
        Some("retained")
    );
}

#[test]
fn commit_fence_rejects_entry_inside_an_existing_owner_transaction() {
    let mut session = SourceWriteSession::open_in_memory("source-fence-boundary").unwrap();
    session.execute_batch("BEGIN IMMEDIATE").unwrap();
    let result = session.with_commit_fence(
        || false,
        |_| -> DbResult<()> { panic!("invalid boundary must not invoke operation") },
    );
    assert!(
        matches!(result, Err(DbError::System(message)) if message.contains("requires an owner transaction boundary"))
    );
    assert!(session.in_transaction());
    session.execute_batch("ROLLBACK").unwrap();
}
