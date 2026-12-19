use super::*;
use crate::session::write_conn;

fn setup() -> crate::CaseWriteSession {
    let connection = crate::CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    write_conn(&connection)
        .execute(
            "INSERT INTO cases(id,name,number,examiner) VALUES ('case-1','Case','1','qa')",
            [],
        )
        .unwrap();
    write_conn(&connection)
        .execute(
            "INSERT INTO jobs(id,case_id,kind,status,progress,detail)
             VALUES ('job-1','case-1','contentIndex','pending',0,'')",
            [],
        )
        .unwrap();
    connection
}

#[test]
fn binding_is_unique_and_scoped_to_the_case_and_entry_point() {
    let connection = setup();
    let repo = McpTaskBindingRepo::new(&connection);
    let binding = McpTaskBinding {
        case_id: "case-1".into(),
        case_session_id: "session-1".into(),
        principal_id: "http".into(),
        operation: "start_content_index".into(),
        idempotency_key: "request-1".into(),
        arguments_sha256: "hash-1".into(),
        task_id: "job-1".into(),
    };

    repo.insert(&binding).unwrap();
    assert!(repo.insert(&binding).is_err());
    assert_eq!(
        repo.find("case-1", "http", "start_content_index", "request-1")
            .unwrap(),
        Some(binding)
    );
    assert!(repo
        .find("case-1", "desktop", "start_content_index", "request-1")
        .unwrap()
        .is_none());
    assert!(repo
        .find("case-2", "http", "start_content_index", "request-1")
        .unwrap()
        .is_none());
}

#[test]
fn ignored_dispatch_update_rolls_back_the_job_start() {
    let connection = setup();
    let repo = McpTaskBindingRepo::new(&connection);
    let job = domain::JobId("job-1".into());
    repo.prepare_dispatch(&job.0, "{}").unwrap();
    write_conn(&connection)
        .execute_batch(
            "CREATE TEMP TRIGGER block_dispatch BEFORE UPDATE OF started ON mcp_task_dispatch
         BEGIN SELECT RAISE(IGNORE); END;",
        )
        .unwrap();
    assert!(repo.start_job(&job).is_err());
    let row = repo.admission("case-1", &job).unwrap();
    assert_eq!(row.status, "pending");
    assert!(!row.started);
    assert_eq!(row.dispatch_started, Some(false));
    assert!(repo.awaiting_dispatch(&job.0).unwrap());
}
