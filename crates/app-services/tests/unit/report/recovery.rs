use super::{imported_case_with_sources, recover_reports_for_case, ReportError};
use persistence_sqlite::repositories::{ReportRecord, ReportRepo};
use std::fs;

fn running(case: &domain::CaseId, id: &str, file_name: &str) -> ReportRecord {
    ReportRecord {
        id: id.into(),
        case_id: case.0.clone(),
        template_id: "structured-summary".into(),
        file_name: file_name.into(),
        created_by: "examiner".into(),
        status: "running".into(),
        progress: Some(90),
        created_at: "2026-11-26T00:00:00Z".into(),
        request_json: "{}".into(),
        error_code: None,
        error_message: None,
        file_size: None,
        sha256: None,
    }
}

#[test]
fn cleanup_failure_does_not_block_later_reports_and_retries_on_reopen() {
    let (_root, active) = imported_case_with_sources(0);
    let conn = active.write_session().unwrap();
    let repo = ReportRepo::new(&*conn);
    let case = &active.meta.id;
    let dir = active.case_root.join("reports");
    fs::create_dir_all(&dir).unwrap();
    let blocked = dir.join(".report-a-blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(dir.join(".report-other-keep"), b"keep").unwrap();
    for id in ["a", "b"] {
        let file = format!("report-{id}.html");
        repo.insert(&running(case, id, &file)).unwrap();
        fs::write(dir.join(file), b"partial").unwrap();
    }
    let recover = || recover_reports_for_case(&*conn, &active.case_root, case).unwrap();
    assert_eq!(recover(), 1);
    let pending = repo.find_by_id(&case.0, "a").unwrap().unwrap();
    assert_eq!(pending.status, "failed");
    assert_eq!(pending.progress, Some(90));
    assert_eq!(
        pending.error_code.as_deref(),
        Some("REPORT_INTERRUPTED_CLEANUP_PENDING")
    );
    assert!(!dir.join("report-b.html").exists());
    assert_eq!(recover(), 0);
    fs::remove_dir(blocked).unwrap();
    assert_eq!(recover(), 1);
    assert_eq!(recover(), 0);
    assert!(dir.join(".report-other-keep").is_file());
    for row in repo.list_by_case(&case.0).unwrap() {
        assert_eq!(row.error_code.as_deref(), Some("REPORT_INTERRUPTED"));
    }
}

#[test]
fn missing_report_directory_is_clean_but_unsafe_names_and_database_errors_propagate() {
    let (_root, active) = imported_case_with_sources(0);
    let conn = active.write_session().unwrap();
    let repo = ReportRepo::new(&*conn);
    let case = &active.meta.id;
    let root = tempfile::tempdir().unwrap();
    repo.insert(&running(case, "a", "report-a.html")).unwrap();
    assert_eq!(
        recover_reports_for_case(&*conn, root.path(), case).unwrap(),
        1
    );
    repo.insert(&running(case, "b", "../outside.html")).unwrap();
    assert!(matches!(
        recover_reports_for_case(&*conn, root.path(), case),
        Err(ReportError::Other(_))
    ));
    let unmigrated = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    assert!(matches!(
        recover_reports_for_case(&unmigrated, root.path(), case),
        Err(ReportError::Db(_))
    ));
}

#[test]
fn failed_rollback_cleanup_retries_without_replacing_the_original_failure() {
    let (_root, active) = imported_case_with_sources(0);
    let conn = active.write_session().unwrap();
    let repo = ReportRepo::new(&*conn);
    let case = &active.meta.id;
    let directory = active.case_root.join("reports");
    fs::create_dir_all(&directory).unwrap();
    let output = directory.join("report-cancel.html");
    // A directory at the final path deterministically makes remove_file fail.
    fs::create_dir(&output).unwrap();
    repo.insert(&running(case, "cancel", "report-cancel.html"))
        .unwrap();
    let error = super::super::export::settle_failure(
        &conn,
        "cancel",
        Some(&output),
        ReportError::Cancelled,
    );
    assert!(matches!(error, ReportError::Cancelled));
    assert!(output.is_dir());
    let recover = || recover_reports_for_case(&*conn, &active.case_root, case).unwrap();
    assert_eq!(recover(), 0);
    assert_eq!(repo.recovery_candidates(&case.0, "").unwrap().len(), 1);
    let pending = repo.find_by_id(&case.0, "cancel").unwrap().unwrap();
    assert_eq!(pending.public_error_code(), Some("REPORT_CANCELLED"));
    fs::remove_dir(&output).unwrap();
    fs::write(&output, b"uncommitted").unwrap();
    assert_eq!(recover(), 1);
    assert!(!output.exists());
    assert_eq!(recover(), 0);
    let row = repo.find_by_id(&case.0, "cancel").unwrap().unwrap();
    assert_eq!(row.status, "cancelled");
    assert_eq!(row.error_code.as_deref(), Some("REPORT_CANCELLED"));
    assert_eq!(row.error_message, pending.error_message);
}
