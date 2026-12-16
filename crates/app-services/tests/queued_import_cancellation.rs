#[path = "support/queued_import_cancellation.rs"]
mod support;

use app_services::cases;
use domain::structure::RunState;
use persistence_sqlite::repositories::{JobRepo, StructureLifecycleRepo, StructureRunRepo};
use source_kernel::task_runtime::TaskManager;
use std::sync::Arc;
use support::{
    assert_cancelled, blocked, content_counts, persist_cancellation, request, service, BadManifest,
    Fixture, BAD_MANIFESTS,
};

#[test]
fn queued_run_cancellation_ignores_its_unavailable_manifest_without_publishing_evidence() {
    for fault in BAD_MANIFESTS {
        let mut fixture = Fixture::new();
        let owner = blocked(&mut fixture, fault);
        let job = fixture.job(&owner);
        let before_content = content_counts(&fixture.connection, &owner);
        assert_eq!(before_content, (0, 0, 0));
        let before_bindings =
            persistence_sqlite::test_fixtures::authorized_import_counts(&fixture.connection)
                .unwrap();
        let handoff = StructureLifecycleRepo::new(&fixture.connection)
            .find_manifest(&owner.key.case_id, &owner.key.run_id)
            .unwrap();
        let conflict = handoff
            .as_ref()
            .filter(|_| matches!(fault, BadManifest::Conflict))
            .map(|value| fixture.manifest_path(&value.import_set_id));
        let tasks = Arc::new(TaskManager::new());
        let controls = service(&tasks);
        let result = controls.cancel(&fixture.active, &request(&owner));
        assert!(
            result.is_ok(),
            "queued cancellation must not read the manifest: {result:?}"
        );
        assert_eq!(result.unwrap().reference.state, RunState::Cancelled);
        assert_eq!(tasks.task_count(), 0);
        assert_cancelled(&fixture.connection, &owner, &job, before_content);
        assert_eq!(
            StructureLifecycleRepo::new(&fixture.connection)
                .find_manifest(&owner.key.case_id, &owner.key.run_id)
                .unwrap(),
            handoff
        );
        if let Some(path) = conflict {
            assert_eq!(
                std::fs::read(path).unwrap(),
                b"foreign manifest must survive"
            );
        }
        let repeated = controls.cancel(&fixture.active, &request(&owner)).unwrap();
        assert_eq!(repeated.reference.state, RunState::Cancelled);
        assert_cancelled(&fixture.connection, &owner, &job, before_content);
        assert_eq!(
            persistence_sqlite::test_fixtures::authorized_import_counts(&fixture.connection)
                .unwrap(),
            before_bindings
        );
    }
}

#[test]
fn reopening_a_queued_run_with_persisted_cancel_intent_does_not_require_its_manifest() {
    for fault in BAD_MANIFESTS {
        let mut fixture = Fixture::new();
        let owner = blocked(&mut fixture, fault);
        let job = fixture.job(&owner);
        let before_content = content_counts(&fixture.connection, &owner);
        let handoff = StructureLifecycleRepo::new(&fixture.connection)
            .find_manifest(&owner.key.case_id, &owner.key.run_id)
            .unwrap();
        persist_cancellation(&fixture.connection, &owner);
        let record = StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap();
        assert_eq!(record.state, RunState::Queued);
        assert_eq!(
            JobRepo::new(&fixture.connection)
                .find_by_id(&job)
                .unwrap()
                .unwrap()
                .status,
            "pending"
        );
        let root = fixture.active.case_root.clone();
        let Fixture {
            connection,
            active,
            root: workspace,
        } = fixture;
        drop(connection);
        drop(active);
        for _ in 0..2 {
            let reopened = cases::open_case(&root).expect("cancellation must permit case recovery");
            {
                let connection = reopened.write_session().unwrap();
                app_services::tasks::recover_interrupted_jobs(&*connection).unwrap();
                assert_cancelled(&*connection, &owner, &job, before_content);
                assert_eq!(
                    StructureLifecycleRepo::new(&*connection)
                        .find_manifest(&owner.key.case_id, &owner.key.run_id)
                        .unwrap(),
                    handoff
                );
            }
            let tasks = Arc::new(TaskManager::new());
            let repeated = service(&tasks).cancel(&reopened, &request(&owner)).unwrap();
            assert_eq!(repeated.reference.state, RunState::Cancelled);
            assert_eq!(tasks.task_count(), 0);
            drop(reopened);
        }
        drop(workspace);
    }
}

#[test]
fn cancelling_an_already_published_valid_run_preserves_its_original_results() {
    let mut fixture = Fixture::new();
    let created = fixture.submit_single("published-before-cancel").unwrap();
    let owner = created.run.registration.owner;
    fixture.execute_and_check_catalog(&owner);
    let publication = StructureLifecycleRepo::new(&fixture.connection)
        .get_publication(&owner)
        .unwrap()
        .unwrap();
    assert_eq!(publication.status, "published");
    let queried = structure_runtime::runs::StructureRunQueryService::new()
        .get_run(
            &fixture.active,
            &domain::structure_query::RunRequest {
                case_id: owner.key.case_id.clone(),
                run_id: owner.key.run_id.clone(),
            },
        )
        .unwrap();
    assert!(!queried.can_cancel);
    let before_content = content_counts(&fixture.connection, &owner);
    assert!(before_content.0 > 0);
    let job = fixture.job(&owner);
    let tasks = Arc::new(TaskManager::new());
    let cancelled = service(&tasks)
        .cancel(&fixture.active, &request(&owner))
        .unwrap();
    assert_eq!(cancelled.reference.state, RunState::Succeeded);
    assert_eq!(tasks.task_count(), 0);
    assert_eq!(content_counts(&fixture.connection, &owner), before_content);
    assert_eq!(
        StructureLifecycleRepo::new(&fixture.connection)
            .get_publication(&owner)
            .unwrap()
            .unwrap(),
        publication
    );
    assert_eq!(fixture.job(&owner), job);
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
}
