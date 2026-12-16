use super::*;

#[test]
fn historical_batch_counts_preserve_states_and_case_isolation() {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    for id in ["case-1", "case-2"] {
        crate::repositories::case_repo::CaseRepo::new(&conn)
            .create(&domain::CaseMeta {
                id: domain::CaseId(id.into()),
                name: id.into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            })
            .unwrap();
    }
    let repo = BatchRepo::new(&conn);
    assert_eq!(
        repo.count_jobs_by_status("case-1").unwrap(),
        Default::default()
    );
    for status in [
        "running",
        "starting",
        "completed",
        "failed",
        "queued",
        "cancelled",
    ] {
        crate::session::write_conn(&conn)
            .execute(
                "INSERT INTO batch_jobs(id, case_id, status) VALUES(?1, 'case-1', ?1)",
                [status],
            )
            .unwrap();
    }
    crate::session::write_conn(&conn)
        .execute(
            "INSERT INTO batch_jobs(id, case_id, status) VALUES('other', 'case-2', 'queued')",
            [],
        )
        .unwrap();
    assert_eq!(
        repo.count_jobs_by_status("case-1").unwrap(),
        BatchJobStatusCounts {
            active_jobs: 2,
            completed_jobs: 1,
            failed_jobs: 1,
            queued_jobs: 1,
            total_jobs: 6,
        }
    );
    assert_eq!(repo.count_jobs_by_status("case-2").unwrap().total_jobs, 1);
    assert_eq!(
        repo.count_jobs_by_status("missing").unwrap(),
        Default::default()
    );
}

#[test]
fn batch_count_query_propagates_storage_failure() {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    assert!(BatchRepo::new(&conn).count_jobs_by_status("case").is_err());
}
