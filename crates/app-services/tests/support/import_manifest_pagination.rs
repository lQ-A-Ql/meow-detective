use persistence_sqlite::repositories::{
    JobRepo, ManifestHandoff, RunRecord, StructureLifecycleRepo, StructureRunRepo,
};
use structure_runtime::intake::recover_pending_manifests;
use structure_runtime::intake::ManifestRecoveryFailure;
use structure_runtime::intake::ManifestRecoveryState;

use super::support::Fixture;

#[test]
fn manifest_recovery_crosses_a_failed_first_page_and_keeps_each_runs_outcome() {
    let mut fixture = Fixture::new();
    let blocked_owner = fixture.failed_collection(true);
    let blocked = fixture.handoff(&blocked_owner);
    let blocked_run = StructureRunRepo::new(&fixture.connection)
        .get(&blocked_owner.key)
        .unwrap()
        .unwrap();
    let single = fixture.submit_single("pagination-single-template").unwrap();
    let mut failures = vec![(blocked_run, ManifestRecoveryFailure::DestinationConflict)];
    for index in 0..128 {
        let run = clone_handoff(
            &mut fixture.connection,
            &single.run,
            &blocked,
            &format!("page-failure-{index:03}"),
        );
        failures.push((run, ManifestRecoveryFailure::InvalidMembership));
    }
    let mut successes = Vec::new();
    for index in 0..2 {
        let owner = fixture.failed_collection_named(&format!("pagination-set-{index}"), true);
        let handoff = fixture.handoff(&owner);
        let template = StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap();
        persistence_sqlite::test_fixtures::corrupt_manifest_handoff(
            &fixture.connection,
            &owner.key,
            persistence_sqlite::test_fixtures::ManifestHandoffFault::Missing,
        )
        .unwrap();
        std::fs::remove_file(fixture.manifest_path(&handoff.import_set_id)).unwrap();
        let run = clone_handoff(
            &mut fixture.connection,
            &template,
            &handoff,
            &format!("page-recovered-{index:03}"),
        );
        successes.push((run, handoff));
    }
    let repository = StructureLifecycleRepo::new(&fixture.connection);
    let first = repository
        .list_pending_manifests(&fixture.active.meta.id.0, "")
        .unwrap();
    assert_eq!(first.len(), 128);
    assert!(first.iter().all(|handoff| failures
        .iter()
        .any(|(run, _)| run.key().run_id == handoff.run_id)));
    let second = repository
        .list_pending_manifests(&fixture.active.meta.id.0, &first.last().unwrap().run_id)
        .unwrap();
    assert_eq!(second.len(), 3);
    assert!(successes.iter().all(|(run, _)| second
        .iter()
        .any(|handoff| handoff.run_id == run.key().run_id)));
    let report = recover_pending_manifests(
        &fixture.connection,
        &fixture.active.case_root,
        &fixture.active.meta.id.0,
    )
    .unwrap();
    assert_eq!(
        (report.failed, report.recovered, report.by_run.len()),
        (129, 2, 131)
    );
    for (run, failure) in &failures {
        assert_eq!(report.by_run[&run.key().run_id], Err(*failure));
        let handoff = fixture.handoff(&run.registration.owner);
        assert_eq!(handoff.status, "failed");
        assert_eq!(handoff.run_id, run.key().run_id);
        assert_eq!(handoff.manifest_payload, blocked.manifest_payload);
        assert_eq!(handoff.manifest_sha256, blocked.manifest_sha256);
        assert_eq!(handoff.import_set_id, blocked.import_set_id);
        assert_eq!(
            persistence_sqlite::test_fixtures::manifest_handoff_error(
                &fixture.connection,
                run.key()
            )
            .unwrap(),
            Some(failure.to_string())
        );
        assert_eq!(
            StructureRunRepo::new(&fixture.connection)
                .get(run.key())
                .unwrap()
                .as_ref(),
            Some(run)
        );
        assert_eq!(
            JobRepo::new(&fixture.connection)
                .find_by_id(&fixture.job(&run.registration.owner))
                .unwrap()
                .unwrap()
                .status,
            "pending"
        );
    }
    for (run, before) in &successes {
        assert_eq!(
            report.by_run[&run.key().run_id],
            Ok(ManifestRecoveryState::Recovered)
        );
        let after = fixture.handoff(&run.registration.owner);
        assert_eq!(after.status, "written");
        assert_eq!(after.import_set_id, before.import_set_id);
        assert_eq!(after.manifest_sha256, before.manifest_sha256);
        assert_eq!(after.manifest_payload, before.manifest_payload);
        assert_eq!(
            std::fs::read(fixture.manifest_path(&before.import_set_id)).unwrap(),
            before.manifest_payload.as_bytes()
        );
    }
    assert_eq!(
        std::fs::read(fixture.manifest_path(&blocked.import_set_id)).unwrap(),
        b"foreign manifest must survive"
    );
    let repeated = recover_pending_manifests(
        &fixture.connection,
        &fixture.active.case_root,
        &fixture.active.meta.id.0,
    )
    .unwrap();
    assert_eq!(
        (repeated.failed, repeated.recovered, repeated.by_run.len()),
        (129, 0, 129)
    );
    for (run, failure) in failures {
        assert_eq!(repeated.by_run[&run.key().run_id], Err(failure));
    }
    for (run, _) in successes {
        assert!(!repeated.by_run.contains_key(&run.key().run_id));
    }
}

fn clone_handoff(
    connection: &mut persistence_sqlite::CaseWriteSession,
    template: &RunRecord,
    handoff: &ManifestHandoff,
    run_id: &str,
) -> RunRecord {
    connection
        .with_immediate_tx(|transaction| {
            let mut registration = template.registration.clone();
            registration.owner.key.run_id = run_id.into();
            registration.owner.attempt_id = format!("{run_id}-attempt");
            registration.owner.owner_id = format!("{run_id}-owner");
            registration.client_request_key = run_id.into();
            registration.job_id = Some(
                JobRepo::new(transaction)
                    .create(&registration.owner.key.case_id, "Manifest recovery page")?
                    .0,
            );
            let created =
                StructureRunRepo::new(transaction).create_in_transaction(&registration)?;
            assert!(created.created);
            StructureLifecycleRepo::new(transaction).insert_manifest(
                &registration.owner.key.case_id,
                run_id,
                &handoff.import_set_id,
                "linux-evidence-set-manifest-v2",
                &handoff.manifest_payload,
                &handoff.manifest_sha256,
            )?;
            Ok::<_, persistence_sqlite::repositories::RunRepoError>(created.run)
        })
        .unwrap()
}
