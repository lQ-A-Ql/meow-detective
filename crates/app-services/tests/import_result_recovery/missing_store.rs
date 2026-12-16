use super::*;
use persistence_sqlite::repositories::{
    RunPageRequest, StoredStructureReceipt, StructureReceiptRepo,
};

#[test]
fn missing_result_store_version_keeps_receipts_and_does_not_block_case_or_other_run() {
    check_result_store_version(false, RunRecoveryCode::ResultMissing);
}

#[test]
fn malformed_result_store_version_keeps_receipts_and_does_not_block_case_or_other_run() {
    check_result_store_version(true, RunRecoveryCode::ResultInvalid);
}

fn check_result_store_version(malformed: bool, expected: RunRecoveryCode) {
    let mut f = fixture::Fixture::new();
    let a = f
        .submit_single("missing-store-a")
        .unwrap()
        .run
        .registration
        .owner;
    let b = f
        .submit_single("missing-store-b")
        .unwrap()
        .run
        .registration
        .owner;
    execute_unpublished(&mut f, &a);
    execute_unpublished(&mut f, &b);
    let before = saved_outputs(&f, &a);
    assert!(
        !before.is_empty(),
        "the real output checkpoints and receipts must already exist"
    );
    let StoredStructureReceipt::Snapshot(receipt) = &before[0].2 else {
        panic!("catalog output must retain its actual snapshot receipt");
    };
    let database = persistence_source::control::registered_source_db_path(
        &f.connection,
        &f.active.case_root,
        &domain::DataSourceId(receipt.source_revision.source_id.clone()),
    )
    .unwrap();
    let store = database
        .parent()
        .unwrap()
        .join("analysis-results")
        .join("publication-pages");
    assert!(store.is_dir());
    let version = store.join("version");
    let original_version =
        std::fs::read(&version).expect("the real result store has its Fjall version marker");
    assert_eq!(
        persistence_source::analysis_results::read_analysis_result_with_scope(
            &f.active.case_root,
            &receipt.source_revision,
            &receipt.id,
            persistence_source::analysis_results::AnalysisResultScope::VerifiedPhysical,
        )
        .unwrap()
        .receipt,
        *receipt
    );
    // Clear both shared store caches so opening the case reads the on-disk header.
    drop(
        persistence_source::runtime::close_source_store_at_path(&store)
            .unwrap()
            .expect("result store must not have active readers"),
    );
    if malformed {
        std::fs::write(&version, b"not a Fjall header").unwrap();
    } else {
        std::fs::remove_file(&version).unwrap();
    }
    assert!(store.is_dir());
    assert_eq!(version.exists(), malformed);
    assert_eq!(
        saved_outputs(&f, &a),
        before,
        "do not substitute a deleted checkpoint or receipt for a missing result store"
    );

    let reopened = cases::open_case(&f.active.case_root)
        .expect("an unreadable result-store version must not reject the entire case");
    let lifecycle = StructureLifecycleRepo::new(&f.connection);
    assert!(lifecycle.get_outcome(&a).unwrap().is_none());
    assert!(lifecycle.get_publication(&a).unwrap().is_none());
    assert_eq!(
        lifecycle.get_publication(&b).unwrap().unwrap().status,
        "published"
    );
    let issue = StructureRunRepo::new(&f.connection)
        .recovery_failure(&a)
        .unwrap()
        .unwrap();
    assert_eq!(issue.stage, RunRecoveryStage::Publication);
    assert_eq!(issue.code, expected);
    let job = f.job(&a);
    let a_job = JobRepo::new(&f.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(a_job.status, "failed");
    assert_eq!(a_job.detail, issue.message());
    assert_eq!(
        JobRepo::new(&f.connection)
            .find_by_id(&f.job(&b))
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    assert_eq!(saved_outputs(&f, &a), before);
    assert_catalog_bytes(&f, &b);

    std::fs::write(&version, original_version).unwrap();
    let service = StructureRunControlService::new(
        Arc::new(TaskManager::new()),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let request = RetryRunRequest {
        case_id: a.key.case_id.clone(),
        run_id: a.key.run_id.clone(),
        client_request_key: "restore-missing-result-store".into(),
        scope: RunScope::Run,
    };
    let recovered = service.retry(&reopened, &request).unwrap();
    assert_eq!(recovered.run_id, a.key.run_id);
    assert_eq!(recovered.attempt_id, a.attempt_id);
    assert_eq!(recovered.state, RunState::Succeeded);
    assert_eq!(f.job(&a), job);
    assert_eq!(
        persistence_sqlite::test_fixtures::run_job_binding_count(&f.connection).unwrap(),
        (2, 2)
    );
    assert!(StructureRunRepo::new(&f.connection)
        .recovery_failure(&a)
        .unwrap()
        .is_none());
    assert_eq!(saved_outputs(&f, &a), before);
    assert_catalog_bytes(&f, &a);
}

fn saved_outputs(
    f: &fixture::Fixture,
    owner: &domain::structure::RunOwner,
) -> Vec<(
    String,
    persistence_sqlite::repositories::RunCheckpoint,
    StoredStructureReceipt,
)> {
    let runs = StructureRunRepo::new(&f.connection);
    let mut cursor = None;
    let mut outputs = Vec::new();
    loop {
        let page = runs
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 128,
                    max_bytes: 4 * 1024 * 1024,
                    cursor,
                },
            )
            .unwrap();
        for row in page.entries {
            if row.registration.definition["work"]["adapterId"] != "native-catalog" {
                continue;
            }
            let activity = row.registration.activity;
            if let Some(id) = activity.output_receipt {
                let checkpoint = runs
                    .get_checkpoint(&owner.key, &owner.attempt_id, &activity.work_key, &id)
                    .unwrap()
                    .unwrap();
                if checkpoint.payload["nativeKind"] != "catalog" {
                    continue;
                }
                let receipt = StructureReceiptRepo::new(&f.connection)
                    .get_for_run(owner, &id)
                    .unwrap()
                    .unwrap();
                outputs.push((activity.work_key, checkpoint, receipt));
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return outputs;
        }
    }
}
