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
