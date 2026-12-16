use domain::structure::RunOwner;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;

pub(super) fn emit(conn: &(impl CaseReadAccess + ?Sized), case: &domain::CaseId, owner: &RunOwner) {
    assert_eq!(owner.key.case_id, case.0);
    let runs = StructureRunRepo::new(conn);
    let mut cursor = None;
    loop {
        let page = runs
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    cursor,
                    limit: 128,
                    max_bytes: 4 * 1024 * 1024,
                },
            )
            .expect("query actual import activity evidence");
        for row in page.entries {
            let activity = row.registration.activity;
            eprintln!(
                "[storage-import][activity] {}",
                serde_json::json!({
                    "runId": owner.key.run_id,
                    "attemptId": owner.attempt_id,
                    "workKey": activity.work_key,
                    "state": activity.state,
                    "failure": activity.failure,
                    "receipt": activity.output_receipt,
                    "subject": row.registration.definition["subject"],
                    "work": row.registration.definition["work"],
                    "checkpoint": row.checkpoint.map(|checkpoint| serde_json::json!({
                        "id": checkpoint.checkpoint_id,
                        "payload": checkpoint.payload,
                    })),
                })
            );
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
}
