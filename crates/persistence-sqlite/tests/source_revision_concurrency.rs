use domain::structure::{AcquisitionId, SourceRevisionContent};
use persistence_sqlite::repositories::{
    job_repo::JobRepo, source_revision_repo::SourceRevisionRepo,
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
    let connection = persistence_sqlite::open_or_create(&path).unwrap();
    persistence_sqlite::runner::run_all(&connection).unwrap();
    connection
        .execute_batch(
            "INSERT INTO cases(id,name) VALUES('case','Revision admission');
         INSERT INTO data_sources(id,case_id,name,kind,source_path) VALUES
         ('parent','case','Parent','raw','tiny.raw'),
         ('source','case','Source','raw','tiny.raw');",
        )
        .unwrap();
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
    let writer = connection.unchecked_transaction().unwrap();
    JobRepo::new(&writer)
        .update_progress(&job, 25, "active writer")
        .unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (result_tx, result_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut connection = persistence_sqlite::connection::open_existing(&path).unwrap();
            connection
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
            let repo = SourceRevisionRepo::new(&connection);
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
        writer.commit().unwrap();
        result_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
    });
    let repo = SourceRevisionRepo::new(&connection);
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
