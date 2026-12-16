use domain::notebook::{InvestigationStep, StepFilters};
use persistence_sqlite::repositories::notebook_repo::NotebookRepo;
use persistence_sqlite::test_fixtures::insert_case;
use persistence_sqlite::{notebook, CaseReadSession, CaseWriteSession, DbResult};

fn step(id: &str) -> InvestigationStep {
    InvestigationStep {
        id: id.into(),
        case_id: "case".into(),
        step_kind: "query".into(),
        params_json: "{}".into(),
        timestamp: "2026-12-15T12:00:00Z".into(),
        duration_ms: Some(0),
        case_state_hash: None,
        success: Some(false),
        error_code: None,
    }
}

#[test]
fn revision_and_rows_share_a_read_snapshot_during_concurrent_step_recording() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("app.db");
    let writer = CaseWriteSession::open_or_create(&path).unwrap();
    writer.run_migrations().unwrap();
    insert_case(&writer, "case", "case").unwrap();
    NotebookRepo::new(&writer).record_step(&step("a")).unwrap();
    let mut reader = CaseReadSession::open(&path).unwrap();
    let revision = notebook::steps_revision(&reader, "case").unwrap();
    reader
        .with_read_snapshot(|snapshot| -> DbResult<()> {
            assert_eq!(notebook::steps_revision(snapshot, "case")?, revision);
            assert_eq!(
                notebook::list_steps(snapshot, "case", &StepFilters::default())?.len(),
                1
            );
            NotebookRepo::new(&writer).record_step(&step("b"))?;
            assert_eq!(notebook::steps_revision(snapshot, "case")?, revision);
            let rows = notebook::list_steps(snapshot, "case", &StepFilters::default())?;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].duration_ms, Some(0));
            assert_eq!(rows[0].success, Some(false));
            Ok(())
        })
        .unwrap();
    assert!(notebook::steps_revision(&reader, "case").unwrap() > revision);
    let rows = notebook::list_steps(&reader, "case", &StepFilters::default()).unwrap();
    assert_eq!(
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        ["b", "a"]
    );
}
