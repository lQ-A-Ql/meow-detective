use super::{cancel_job, get_job_activity_from_db, get_jobs_from_db, recover_interrupted_jobs};
use crate::tasks::{start_evidence_job, start_report_job, JobAdmission};
use persistence_sqlite::repositories::{
    EvidenceTaskRecord, EvidenceTaskRepo, JobRepo, McpTaskBindingRepo,
};

#[test]
fn maps_job_partial_counts_from_repository() {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();

    let repo = JobRepo::new(&conn);
    let job_id = repo.create("case-1", "Import data source").unwrap();
    repo.update_outcome_counts(&job_id, 2, 3, 0, true).unwrap();
    repo.complete(&job_id, "Completed with warnings").unwrap();

    let jobs = get_jobs_from_db(&conn).unwrap();
    let snapshot = jobs.iter().find(|job| job.id == job_id.0).unwrap();

    assert_eq!(snapshot.warning_count, 2);
    assert_eq!(snapshot.skipped_count, 3);
    assert_eq!(snapshot.failed_count, 0);
    assert!(snapshot.partial);
    assert_eq!(snapshot.status, domain::job_query::JobStatus::Completed);
}

#[test]
fn derives_partial_when_counts_are_non_zero() {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();

    let repo = JobRepo::new(&conn);
    let job_id = repo.create("case-1", "Search index").unwrap();
    repo.update_outcome_counts(&job_id, 1, 0, 0, false).unwrap();
    repo.complete(&job_id, "Completed with one warning")
        .unwrap();

    let jobs = get_jobs_from_db(&conn).unwrap();
    let snapshot = jobs.iter().find(|job| job.id == job_id.0).unwrap();

    assert!(snapshot.partial);
    assert_eq!(snapshot.warning_count, 1);
}

#[test]
fn cancel_job_sets_status_to_cancelled() {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();

    let repo = JobRepo::new(&conn);
    let job_id = repo.create("case-1", "Import data source").unwrap();

    cancel_job(&conn, &job_id, "Import cancelled by user").unwrap();

    let jobs = get_jobs_from_db(&conn).unwrap();
    let snapshot = jobs.iter().find(|job| job.id == job_id.0).unwrap();
    assert_eq!(snapshot.status, domain::job_query::JobStatus::Cancelled);
}

#[test]
fn recover_interrupted_jobs_marks_running_and_cancelling_as_failed() {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();

    let repo = JobRepo::new(&conn);

    // Create a running job (simulates interrupted import)
    let running_id = repo.create("case-1", "Import data source").unwrap();

    // Create a cancelling job (simulates interrupted cancel)
    let cancelling_id = repo.create("case-1", "Import data source").unwrap();
    repo.mark_cancelling(&cancelling_id, "Cancel requested by user")
        .unwrap();

    // Create a completed job (should not be touched)
    let completed_id = repo.create("case-1", "Import data source").unwrap();
    repo.complete(&completed_id, "Done").unwrap();

    // Create a failed job (should remain failed)
    let already_failed_id = repo.create("case-1", "Index rebuild").unwrap();
    repo.fail(&already_failed_id, "disk full").unwrap();

    let result = recover_interrupted_jobs(&conn).unwrap();

    // Only running + cancelling should be recovered
    assert_eq!(result.recovered_job_ids.len(), 2);
    assert!(result.recovered_job_ids.contains(&running_id.0));
    assert!(result.recovered_job_ids.contains(&cancelling_id.0));

    // Verify status changes
    let jobs = get_jobs_from_db(&conn).unwrap();

    let running_snapshot = jobs.iter().find(|job| job.id == running_id.0).unwrap();
    assert_eq!(
        running_snapshot.status,
        domain::job_query::JobStatus::Failed
    );
    assert!(running_snapshot.detail.contains("Interrupted"));

    let cancelling_snapshot = jobs.iter().find(|job| job.id == cancelling_id.0).unwrap();
    assert_eq!(
        cancelling_snapshot.status,
        domain::job_query::JobStatus::Failed
    );
    assert!(cancelling_snapshot.detail.contains("Interrupted"));

    // Completed job unchanged
    let completed_snapshot = jobs.iter().find(|job| job.id == completed_id.0).unwrap();
    assert_eq!(
        completed_snapshot.status,
        domain::job_query::JobStatus::Completed
    );

    // Already-failed job unchanged
    let already_failed_snapshot = jobs
        .iter()
        .find(|job| job.id == already_failed_id.0)
        .unwrap();
    assert_eq!(
        already_failed_snapshot.status,
        domain::job_query::JobStatus::Failed
    );
    assert_eq!(already_failed_snapshot.detail, "disk full");
}

#[test]
fn get_warnings_from_db_surfaces_jobs_with_nonzero_outcome_counts() {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();

    let repo = JobRepo::new(&conn);
    let clean_job = repo.create("case-1", "Search index").unwrap();
    repo.complete(&clean_job, "All good").unwrap();

    let warning_job = repo.create("case-1", "Import data source").unwrap();
    repo.update_outcome_counts(&warning_job, 2, 1, 0, true)
        .unwrap();
    repo.complete(&warning_job, "Completed with warnings")
        .unwrap();

    let warnings = get_job_activity_from_db(&conn)
        .unwrap()
        .into_iter()
        .filter_map(|job| job.warning)
        .collect::<Vec<_>>();

    assert!(warnings.iter().all(|w| w.id != clean_job.0));
    let item = warnings
        .iter()
        .find(|w| w.id == warning_job.0)
        .expect("warning job should produce a warning item");
    assert!(item.title.contains("警告"));
    assert!(item.detail.contains("警告 2"));
    assert!(item.detail.contains("跳过 1"));
    assert!(item.detail.contains("Completed with warnings"));
}

#[test]
fn get_warnings_from_db_surfaces_failed_jobs_even_without_outcome_counts() {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();

    let repo = JobRepo::new(&conn);
    let job_id = repo.create("case-1", "Import data source").unwrap();
    repo.fail(&job_id, "disk full").unwrap();

    let warnings = get_job_activity_from_db(&conn)
        .unwrap()
        .into_iter()
        .filter_map(|job| job.warning)
        .collect::<Vec<_>>();
    let item = warnings
        .iter()
        .find(|w| w.id == job_id.0)
        .expect("failed job should produce a warning item");
    assert!(item.title.contains("失败"));
    assert!(item.detail.contains("disk full"));
}

#[test]
fn get_trace_items_from_db_reports_one_entry_per_recent_job() {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();

    let repo = JobRepo::new(&conn);
    let job_id = repo.create("case-1", "Import data source").unwrap();
    repo.complete(&job_id, "Imported 42 files").unwrap();

    let trace = get_job_activity_from_db(&conn)
        .unwrap()
        .into_iter()
        .map(|job| job.trace)
        .collect::<Vec<_>>();
    let item = trace
        .iter()
        .find(|t| t.id == job_id.0)
        .expect("job should produce a trace item");
    assert!(item.message.contains("Import data source"));
    assert!(item.message.contains("completed"));
    assert!(item.message.contains("Imported 42 files"));
    assert!(!item.ts.is_empty());
}

#[test]
fn analysis_admission_and_terminal_counts_are_consistent() {
    use crate::tasks::{
        admit_analysis_job, queue_analysis_job, resolve_job_owner, settle_analysis_job,
        settle_job_error, JobOwner,
    };
    use domain::job_query::JobStatus;
    let mut conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();
    for (failures, status) in [(0, JobStatus::Completed), (2, JobStatus::Failed)] {
        let job = queue_analysis_job(&mut conn, "case-1", "Analysis").unwrap();
        assert!(matches!(
            resolve_job_owner(&conn, "case-1", &job).unwrap(),
            JobOwner::Other
        ));
        assert!(admit_analysis_job(&mut conn, &job).unwrap());
        assert!(!admit_analysis_job(&mut conn, &job).unwrap());
        settle_analysis_job(&mut conn, &job, "Analysis", 1, failures).unwrap();
        let snapshot = super::get_job_from_db(&conn, &job).unwrap();
        assert_eq!(snapshot.status, status);
        assert_eq!(snapshot.failed_count, failures);
        assert_eq!(snapshot.warning_count, 1);
        assert!(snapshot.partial);
    }
    let job = queue_analysis_job(&mut conn, "case-1", "Analysis").unwrap();
    settle_job_error(&conn, &job, true, "cancelled").unwrap();
    assert!(!admit_analysis_job(&mut conn, &job).unwrap());
    assert_eq!(
        super::get_job_from_db(&conn, &job).unwrap().status,
        JobStatus::Cancelled
    );
}

#[test]
fn report_completion_and_tool_audit_keep_the_case_binding() {
    use crate::cases::{record_audit, AuditAction};
    use crate::tasks::complete_report_job;
    let mut conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::register_examined_case(&conn, "case-1", "Case", "1")
        .unwrap();
    let job = JobRepo::new(&conn)
        .create("case-1", "Report export")
        .unwrap();
    let case = domain::CaseId("case-1".into());
    assert!(start_report_job(&mut conn, &domain::CaseId("other".into()), &job).is_err());
    assert!(start_evidence_job(&mut conn, &case, &job).is_err());
    assert_eq!(
        start_report_job(&mut conn, &case, &job).unwrap(),
        JobAdmission::Started
    );
    assert_eq!(
        start_report_job(&mut conn, &case, &job).unwrap(),
        JobAdmission::AlreadyRunning
    );
    complete_report_job(&conn, &job, &domain::CaseId("case-1".into()), "report.pdf").unwrap();
    assert_eq!(
        super::get_job_from_db(&conn, &job).unwrap().status,
        domain::job_query::JobStatus::Completed
    );
    assert_eq!(
        start_report_job(&mut conn, &case, &job).unwrap(),
        JobAdmission::Terminal
    );
    let details = serde_json::json!({"success":true});
    record_audit(
        &conn,
        Some("case-1"),
        "http",
        &AuditAction::McpToolCall,
        Some("export"),
        &details,
    )
    .unwrap();
    let entries = persistence_sqlite::repositories::AuditRepo::new(&conn)
        .query(
            Some("case-1"),
            Some(AuditAction::McpToolCall.as_str()),
            10,
            0,
        )
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].resource_id.as_deref(), Some("export"));
    assert_eq!(entries[0].details, details.to_string());
}

#[test]
fn cancellation_before_admission_and_failure_during_drain_reach_terminal_states() {
    use crate::tasks::{admit_analysis_job, queue_analysis_job, settle_job_error};
    let mut db = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    db.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::register_examined_case(&db, "case-1", "Case", "1").unwrap();
    for bound in [false, true] {
        let job = queue_analysis_job(&mut db, "case-1", "Report export").unwrap();
        JobRepo::new(&db).mark_cancelling(&job, "cancel").unwrap();
        if bound {
            let case = domain::CaseId("case-1".into());
            assert_eq!(
                start_report_job(&mut db, &case, &job).unwrap(),
                JobAdmission::Cancelled
            );
        } else {
            assert!(!admit_analysis_job(&mut db, &job).unwrap());
        }
        assert_eq!(
            JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
            "cancelled"
        );
        assert!(settle_job_error(&db, &job, false, "late error").is_err());
    }
    let job = queue_analysis_job(&mut db, "case-1", "Report export").unwrap();
    assert!(admit_analysis_job(&mut db, &job).unwrap());
    super::request_cancellation(&db, &job, "cancel").unwrap();
    assert!(!admit_analysis_job(&mut db, &job).unwrap());
    assert_eq!(
        JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
        "cancelling"
    );
    settle_job_error(&db, &job, false, "I/O failure").unwrap();
    assert_eq!(
        JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
        "failed"
    );
}

#[test]
fn evidence_dispatch_is_atomic_and_only_pending_work_can_be_failed() {
    use crate::tasks::fail_pending_dispatch;
    let mut db = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    db.run_migrations().unwrap();
    let case = domain::CaseId("case-1".into());
    persistence_sqlite::test_fixtures::register_examined_case(&db, &case.0, "Case", "1").unwrap();
    for launch in [false, true] {
        let job = JobRepo::new(&db).create(&case.0, "contentIndex").unwrap();
        McpTaskBindingRepo::new(&db)
            .prepare_dispatch(&job.0, "{}")
            .unwrap();
        assert!(start_evidence_job(&mut db, &case, &job).is_err());
        assert!(McpTaskBindingRepo::new(&db)
            .awaiting_dispatch(&job.0)
            .unwrap());
        insert_evidence_task(&db, &case, &job);
        assert!(start_report_job(&mut db, &case, &job).is_err());
        if launch {
            assert_eq!(
                start_evidence_job(&mut db, &case, &job).unwrap(),
                JobAdmission::Started
            );
            assert_eq!(
                start_evidence_job(&mut db, &case, &job).unwrap(),
                JobAdmission::AlreadyRunning
            );
        }
        assert_eq!(
            fail_pending_dispatch(&mut db, &case, &job, "INPUT_CHANGED").unwrap(),
            !launch
        );
        let expected = if launch { "running" } else { "failed" };
        assert_eq!(
            JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
            expected
        );
        let task = EvidenceTaskRepo::new(&db)
            .find(&case.0, &job.0)
            .unwrap()
            .unwrap();
        assert_eq!(task.state, expected);
        assert_eq!(
            task.error_code.as_deref(),
            (!launch).then_some("INPUT_CHANGED")
        );
        assert!(!McpTaskBindingRepo::new(&db)
            .awaiting_dispatch(&job.0)
            .unwrap());
    }
}

fn insert_evidence_task(
    db: &persistence_sqlite::CaseWriteSession,
    case: &domain::CaseId,
    job: &domain::JobId,
) {
    EvidenceTaskRepo::new(db)
        .insert(&EvidenceTaskRecord {
            task_id: job.0.clone(),
            case_id: case.0.clone(),
            kind: "contentIndex".into(),
            state: "queued".into(),
            request_json: "{}".into(),
            fingerprint: job.0.clone(),
            input_json: "{}".into(),
            bytes_processed: 0,
            total_bytes: 0,
            result_json: None,
            error_code: None,
        })
        .unwrap();
}

#[test]
fn queued_cancellation_settles_both_rows_and_active_cancellation_keeps_its_owner() {
    let mut db = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    db.run_migrations().unwrap();
    let case = domain::CaseId("case-1".into());
    persistence_sqlite::test_fixtures::register_examined_case(&db, &case.0, "Case", "1").unwrap();
    for started in [false, true] {
        let job = JobRepo::new(&db).create(&case.0, "contentIndex").unwrap();
        insert_evidence_task(&db, &case, &job);
        assert_eq!(
            crate::tasks::progress(&mut db, &case, &job.0, 10, 100).unwrap(),
            None
        );
        assert_eq!(
            JobRepo::new(&db)
                .find_by_id(&job)
                .unwrap()
                .unwrap()
                .progress,
            0
        );
        if started {
            assert_eq!(
                start_evidence_job(&mut db, &case, &job).unwrap(),
                JobAdmission::Started
            );
            assert_eq!(
                crate::tasks::progress(&mut db, &case, &job.0, 25, 100).unwrap(),
                Some(25)
            );
        }
        McpTaskBindingRepo::new(&db)
            .prepare_dispatch(&job.0, "{}")
            .unwrap();
        JobRepo::new(&db).mark_cancelling(&job, "cancel").unwrap();
        assert!(start_evidence_job(&mut db, &case, &job).is_err());
        EvidenceTaskRepo::new(&db)
            .request_cancel(&case.0, &job.0)
            .unwrap();
        assert_eq!(
            crate::tasks::progress(&mut db, &case, &job.0, 80, 100).unwrap(),
            None
        );
        let decision = start_evidence_job(&mut db, &case, &job).unwrap();
        let row = McpTaskBindingRepo::new(&db)
            .admission(&case.0, &job)
            .unwrap();
        assert_eq!(row.dispatch_started, Some(started));
        assert_eq!(row.started, started);
        assert_eq!(row.evidence_state.as_deref(), Some(row.status.as_str()));
        let task = EvidenceTaskRepo::new(&db)
            .find(&case.0, &job.0)
            .unwrap()
            .unwrap();
        if started {
            assert_eq!(decision, JobAdmission::AlreadyRunning);
            assert_eq!(row.status, "cancelling");
            assert_eq!(task.bytes_processed, 25);
            EvidenceTaskRepo::new(&db)
                .complete(&case.0, &job.0, 100, "{}")
                .unwrap();
            let finished = EvidenceTaskRepo::new(&db)
                .find(&case.0, &job.0)
                .unwrap()
                .unwrap();
            assert_eq!((finished.bytes_processed, finished.total_bytes), (100, 100));
            assert_eq!(finished.state, "completed");
        } else {
            assert_eq!(decision, JobAdmission::Cancelled);
            assert_eq!(row.status, "cancelled");
            assert_eq!(task.error_code.as_deref(), Some("CANCELLED"));
            assert_eq!(task.bytes_processed, 0);
            assert_eq!(
                start_evidence_job(&mut db, &case, &job).unwrap(),
                JobAdmission::Terminal
            );
        }
    }
}
