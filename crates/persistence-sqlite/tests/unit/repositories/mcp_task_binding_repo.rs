use super::*;

fn setup() -> rusqlite::Connection {
    let connection = crate::connection::open_in_memory().unwrap();
    crate::runner::run_all(&connection).unwrap();
    connection
        .execute(
            "INSERT INTO cases(id,name,number,examiner) VALUES ('case-1','Case','1','qa')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO jobs(id,case_id,kind,status,progress,detail)
             VALUES ('job-1','case-1','contentIndex','pending',0,'')",
            [],
        )
        .unwrap();
    connection
}

#[test]
fn binding_is_idempotent_and_scoped_to_the_case_and_entry_point() {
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

    assert_eq!(repo.insert_or_get(&binding).unwrap(), binding);
    assert_eq!(repo.insert_or_get(&binding).unwrap(), binding);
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
