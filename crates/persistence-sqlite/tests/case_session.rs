use chrono::Utc;
use domain::{CaseId, CaseMeta};
use persistence_sqlite::read_operation::ReadCancellation;
use persistence_sqlite::read_pool::ReadOnlyDbPool;
use persistence_sqlite::repositories::case_repo::CaseRepo;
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
        .with_immediate_tx(|tx| CaseRepo::create_in(tx, &c1))
        .unwrap();
    assert!(!writer.in_transaction());

    let err = writer
        .with_immediate_tx::<(), DbError>(|tx| {
            CaseRepo::create_in(tx, &c2)?;
            Err(DbError::System("abort immediate".into()))
        })
        .unwrap_err();
    assert!(matches!(err, DbError::System(_)));
    assert!(!writer.in_transaction());

    writer
        .with_deferred_tx(|tx| CaseRepo::create_in(tx, &c3))
        .unwrap();
    assert!(!writer.in_transaction());

    let err = writer
        .with_deferred_tx::<(), DbError>(|tx| {
            CaseRepo::create_in(tx, &c4)?;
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
            CaseRepo::find_by_id_in(handle, &c1.id)
                .unwrap()
                .unwrap()
                .name,
            "Committed Immediate"
        );
        assert!(CaseRepo::find_by_id_in(handle, &c2.id).unwrap().is_none());
        assert_eq!(
            CaseRepo::find_by_id_in(handle, &c3.id)
                .unwrap()
                .unwrap()
                .name,
            "Committed Deferred"
        );
        assert!(CaseRepo::find_by_id_in(handle, &c4.id).unwrap().is_none());
    }
}

#[test]
fn read_snapshot_isolates_concurrent_commits_and_pool_honors_cancellation() {
    let (_dir, case_root, db_path) = setup_case_db();
    let mut writer = CaseWriteSession::open_existing(&db_path).unwrap();
    let initial = make_case("case-init", "Initial");
    let concurrent = make_case("case-concurrent", "Concurrent");
    writer
        .with_immediate_tx(|tx| CaseRepo::create_in(tx, &initial))
        .unwrap();

    let pool = ReadOnlyDbPool::open(&db_path).unwrap();
    let mut pooled = pool.acquire_session().unwrap();
    pooled
        .with_read_snapshot(|snapshot| -> persistence_sqlite::DbResult<()> {
            assert_eq!(snapshot.case_root()?.as_deref(), Some(case_root.as_path()));
            assert_eq!(
                CaseRepo::find_by_id_in(snapshot, &initial.id)?
                    .unwrap()
                    .name,
                "Initial"
            );
            assert!(CaseRepo::find_by_id_in(snapshot, &concurrent.id)?.is_none());

            writer.with_immediate_tx(|tx| CaseRepo::create_in(tx, &concurrent))?;

            // Snapshot must stay isolated until with_read_snapshot exits.
            assert!(CaseRepo::find_by_id_in(snapshot, &concurrent.id)?.is_none());
            Ok(())
        })
        .unwrap();

    assert_eq!(
        CaseRepo::find_by_id_in(&pooled, &concurrent.id)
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
            CaseRepo::create_in(tx, &case)?;
            panic!("abort scoped write");
        });
    }));
    assert!(result.is_err());
    assert!(!writer.in_transaction());
    let mut reader = CaseReadSession::open(&path).unwrap();
    assert!(CaseRepo::find_by_id_in(&reader, &case.id)
        .unwrap()
        .is_none());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _: Result<(), DbError> = reader.with_read_snapshot(|snapshot| {
            assert!(CaseRepo::find_by_id_in(snapshot, &case.id)?.is_none());
            panic!("abort scoped read");
        });
    }));
    assert!(result.is_err());
    reader
        .with_read_snapshot(|snapshot| CaseRepo::find_by_id_in(snapshot, &case.id))
        .unwrap();
    writer
        .with_immediate_tx(|tx| CaseRepo::create_in(tx, &case))
        .unwrap();
}
