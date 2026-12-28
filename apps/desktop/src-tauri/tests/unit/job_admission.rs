#![cfg(feature = "mcp")]

use super::*;
use persistence_sqlite::repositories::{JobRepo, McpTaskBindingRepo};

#[test]
fn committed_admission_ack_precedes_work_and_duplicate_cannot_run() {
    let temp = tempfile::tempdir().unwrap();
    let active = app_services::cases::create_case(temp.path(), "Admission", None).unwrap();
    let db = CaseWriteSession::open_existing(&active.db_path()).unwrap();
    let manager = TaskManager::new();
    let job = JobRepo::new(&db)
        .create(&active.meta.id.0, "Report export")
        .unwrap();
    McpTaskBindingRepo::new(&db)
        .prepare_dispatch(&job.0, "{}")
        .unwrap();
    let admission = Admission {
        job: job.clone(),
        case: active.meta.id.clone(),
        origin: Origin::Direct,
        kind: Kind::Report,
        events: None,
    };
    let scope = || TaskScope::case(active.meta.id.0.clone(), job.0.clone());
    let (release, gate) = mpsc::channel();
    admission
        .spawn(
            &manager,
            scope(),
            open(&active.db_path()).unwrap(),
            move |_, _| {
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(())
            },
        )
        .unwrap();
    let row = McpTaskBindingRepo::new(&db)
        .admission(&active.meta.id.0, &job)
        .unwrap();
    assert_eq!(row.status, "running");
    assert_eq!(row.dispatch_started, Some(true));
    admission
        .spawn(
            &manager,
            scope(),
            open(&active.db_path()).unwrap(),
            |_, _| panic!("duplicate worker"),
        )
        .unwrap();
    release.send(()).unwrap();
    assert_eq!(
        manager.wait_task(&job.0, Duration::from_secs(5)),
        Some(Ok(()))
    );
    admission
        .spawn(
            &manager,
            scope(),
            open(&active.db_path()).unwrap(),
            |_, _| panic!("non-owner executed"),
        )
        .unwrap();
    assert_eq!(
        manager.wait_task(&job.0, Duration::from_secs(5)),
        Some(Ok(()))
    );
    assert_eq!(
        JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
        "running"
    );
}

#[test]
fn unavailable_direct_settlement_preserves_original_id_and_dispatch() {
    let temp = tempfile::tempdir().unwrap();
    let active = app_services::cases::create_case(temp.path(), "Pending", None).unwrap();
    let mut db = open(&active.db_path()).unwrap();
    let mut lock = open(&active.db_path()).unwrap();
    let job = JobRepo::new(&db)
        .create(&active.meta.id.0, "Report export")
        .unwrap();
    McpTaskBindingRepo::new(&db)
        .prepare_dispatch(&job.0, "{}")
        .unwrap();
    let admission = Admission {
        job: job.clone(),
        case: active.meta.id.clone(),
        origin: Origin::Direct,
        kind: Kind::Report,
        events: None,
    };
    lock.with_immediate_tx(|tx| -> persistence_sqlite::DbResult<()> {
        let error = admission.reject(&mut db, CommandError::internal("launch failed"));
        assert_eq!(error.code, "DISPATCH_SETTLEMENT_PENDING");
        assert_eq!(error.details.unwrap()["jobId"], job.0);
        assert!(McpTaskBindingRepo::new(tx).awaiting_dispatch(&job.0)?);
        Ok(())
    })
    .unwrap();
    assert!(record_failure(&mut db, &active.meta.id, &job, "LAUNCH_FAILED").unwrap());
    assert_eq!(
        JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
        "failed"
    );
}
