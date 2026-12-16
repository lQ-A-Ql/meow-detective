use domain::structure::{AcquisitionId, SourceRevisionContent};
use persistence_sqlite::{
    repositories::{job_repo::JobRepo, source_revision_repo::SourceRevisionRepo},
    test_fixtures::{concurrency::on_next_transaction_start, insert_case, insert_source},
    CaseReadSession, CaseWriteSession, DbError,
};
use std::{path::PathBuf, sync::mpsc, time::Duration};

fn write_revision_while_another_writer_is_active(bind_inputs: bool) {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/source-revision-concurrency");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(workspace)
        .unwrap();
    let path = root.path().join("app.db");
    let mut connection = CaseWriteSession::open_or_create(&path).unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Revision admission").unwrap();
    insert_source(&connection, "case", "parent", "Parent", "raw", "tiny.raw").unwrap();
    insert_source(&connection, "case", "source", "Source", "raw", "tiny.raw").unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/raw/tiny.raw");
    let content = SourceRevisionContent::observed(
        AcquisitionId("native-tiny".into()),
        std::fs::metadata(&fixture).unwrap().len(),
        None,
    );
    let parent = SourceRevisionRepo::new(&connection)
        .bind("case", "parent", &content, true)
        .unwrap();
    if bind_inputs {
        SourceRevisionRepo::new(&connection)
            .bind("case", "source", &content, true)
            .unwrap();
    }
    let job = JobRepo::new(&connection)
        .create("case", "Concurrent case writer")
        .unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (result_tx, result_rx) = mpsc::channel();
    let worker_path = path.clone();
    std::thread::scope(|scope| {
        connection
            .with_immediate_tx::<_, DbError>(|writer| {
                JobRepo::new(writer).update_progress(&job, 25, "active writer")?;
                scope.spawn(move || {
                    let mut session = CaseWriteSession::open_existing(&worker_path).unwrap();
                    on_next_transaction_start(&mut session, move || {
                        let _ = started_tx.send(());
                    })
                    .unwrap();
                    let repo = SourceRevisionRepo::new(&session);
                    let result = if bind_inputs {
                        repo.bind_inputs("case", "source", &[parent])
                    } else {
                        repo.bind("case", "source", &content, true).map(|_| ())
                    };
                    result_tx.send(result).unwrap();
                });
                started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(matches!(
                    result_rx.recv_timeout(Duration::from_millis(100)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ));
                Ok(())
            })
            .unwrap();
        result_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
    });
    let reader = CaseReadSession::open(&path).unwrap();
    let repo = SourceRevisionRepo::new(&reader);
    let (reference, _) = repo.current("case", "source").unwrap();
    repo.require_current(&reference).unwrap();
    if bind_inputs {
        assert_eq!(repo.inputs("case", "source").unwrap().len(), 1);
    }
}

#[test]
fn revision_binding_waits_for_writer_admission_before_reading() {
    write_revision_while_another_writer_is_active(false);
}

#[test]
fn input_binding_waits_for_writer_admission_before_reading() {
    write_revision_while_another_writer_is_active(true);
}
