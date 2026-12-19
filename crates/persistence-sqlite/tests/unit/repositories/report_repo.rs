use super::*;
use crate::session::write_conn;

fn setup() -> crate::CaseWriteSession {
    let connection = crate::CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    write_conn(&connection).execute("INSERT INTO cases (id, name, created_at, updated_at) VALUES ('case-1', 'Report case', datetime('now'), datetime('now'))", []).unwrap();
    connection
}

fn record() -> ReportRecord {
    ReportRecord {
        id: "report-1".into(), case_id: "case-1".into(), template_id: "structured-summary".into(), file_name: "report.html".into(),
        created_by: "examiner".into(), status: "running".into(), progress: Some(0), created_at: "2026-11-26T00:00:00Z".into(),
        request_json: serde_json::json!({"caseId":"case-1","format":"html","scope":{"operatingSystem":true,"hardware":true,"browsers":true,"email":true}}).to_string(),
        error_code: None, error_message: None, file_size: None, sha256: None,
    }
}

#[test]
fn completed_report_preserves_size_hash_and_case_scope() {
    let connection = setup();
    let repo = ReportRepo::new(&connection);
    repo.insert(&record()).unwrap();
    repo.update_status("report-1", "running", Some(50)).unwrap();
    repo.complete("report-1", 123, &"a".repeat(64)).unwrap();
    let saved = repo.find_by_id("case-1", "report-1").unwrap().unwrap();
    assert_eq!(repo.count_by_case("case-1").unwrap(), 1);
    assert_eq!(repo.count_by_case("other-case").unwrap(), 0);
    assert_eq!(saved.status, "completed");
    assert_eq!(saved.progress, Some(100));
    assert_eq!(saved.file_size, Some(123));
    assert_eq!(saved.sha256.as_deref(), Some("a".repeat(64).as_str()));
    assert!(repo.find_by_id("other-case", "report-1").unwrap().is_none());
    assert!(repo.complete("report-1", 321, &"b".repeat(64)).is_err());
    assert!(repo.complete("missing", 321, &"b".repeat(64)).is_err());
    assert!(repo.update_status("report-1", "running", Some(50)).is_err());
    assert!(repo
        .fail("report-1", "failed", "REPORT_IO", "failure")
        .is_err());
    assert_eq!(
        repo.find_by_id("case-1", "report-1")
            .unwrap()
            .unwrap()
            .file_size,
        Some(123)
    );
}

#[test]
fn report_completion_uses_the_callers_transaction() {
    let mut connection = setup();
    ReportRepo::new(&connection).insert(&record()).unwrap();
    let rollback: crate::DbResult<()> = connection.with_deferred_tx(|tx| {
        ReportRepo::new(tx)
            .complete("report-1", 123, &"a".repeat(64))
            .unwrap();
        Err(crate::DbError::System("rollback test transaction".into()))
    });
    assert!(matches!(
        rollback,
        Err(crate::DbError::System(message)) if message == "rollback test transaction"
    ));
    assert_eq!(
        ReportRepo::new(&connection)
            .find_by_id("case-1", "report-1")
            .unwrap()
            .unwrap()
            .status,
        "running"
    );
}

#[test]
fn failed_report_retains_failure_progress_and_diagnostic() {
    let connection = setup();
    let repo = ReportRepo::new(&connection);
    repo.insert(&record()).unwrap();
    repo.update_status("report-1", "running", Some(50)).unwrap();
    repo.fail("report-1", "failed", "REPORT_IO", "报告文件写入失败")
        .unwrap();
    let records = repo.list_by_case("case-1").unwrap();
    assert_eq!(records[0].status, "failed");
    assert_eq!(records[0].progress, Some(50));
    assert_eq!(records[0].error_code.as_deref(), Some("REPORT_IO"));
    assert!(records[0].file_size.is_none());
    assert!(repo.list_by_case("other-case").unwrap().is_empty());
}

#[test]
fn cleanup_retries_are_case_scoped_and_cannot_reopen_terminal_reports() {
    let connection = setup();
    let repo = ReportRepo::new(&connection);
    repo.insert(&record()).unwrap();
    assert!(repo
        .record_interruption("other-case", "report-1", true)
        .is_err());
    repo.record_interruption("case-1", "report-1", true)
        .unwrap();
    assert!(repo
        .recovery_candidates("other-case", "")
        .unwrap()
        .is_empty());
    assert!(repo
        .recovery_candidates("case-1", "report-1")
        .unwrap()
        .is_empty());
    assert_eq!(
        repo.recovery_candidates("case-1", "").unwrap(),
        vec![(String::from("report-1"), String::from("report.html"))]
    );
    repo.record_interruption("case-1", "report-1", true)
        .unwrap();
    repo.record_interruption("case-1", "report-1", false)
        .unwrap();
    assert!(repo
        .record_interruption("case-1", "report-1", true)
        .is_err());
    assert!(repo.recovery_candidates("case-1", "").unwrap().is_empty());
}
