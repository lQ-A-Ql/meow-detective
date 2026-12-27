#[path = "structure_import_outcome/admission.rs"]
mod admission;
#[path = "structure_import_outcome/completion.rs"]
mod completion;
#[path = "support/structure_import_outcome_fixture.rs"]
mod fixture;
#[path = "support/structure_import_outcome_retry.rs"]
mod retry;
#[path = "support/structure_import_outcome_unavailability.rs"]
mod unavailability;

use domain::structure::{
    RunState, StructureBootstrapResult, StructureGoalFailure, StructureInputRef, TargetFailure,
    TargetStatus,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::publish_import_outcome;

use fixture::Fixture;
use persistence_source::analysis_results::analysis_result_read_work;

#[test]
fn actual_parser_diagnostics_and_search_skips_survive_the_final_job_projection() {
    let mut fixture = Fixture::directory(true);
    let state = fixture.execute(false).unwrap();
    assert!(matches!(state, RunState::Succeeded | RunState::Partial));
    let outputs = fixture.saved_outputs();
    let catalog = outputs
        .iter()
        .find(|(kind, _)| kind == "catalog")
        .unwrap()
        .1
        .clone();
    let artifacts = outputs
        .iter()
        .find(|(kind, body)| kind == "processing" && body["kind"] == "artifacts")
        .unwrap();
    assert!(artifacts.1["counts"]["failedInputs"].as_u64().unwrap() > 0);
    assert!(!artifacts.1["diagnostics"].as_array().unwrap().is_empty());
    let search = outputs
        .iter()
        .find(|(kind, body)| kind == "processing" && body["kind"] == "search")
        .unwrap();
    assert!(
        search.1["details"]["content"]["skippedCount"]
            .as_u64()
            .unwrap()
            > 0
    );
    let mut warnings = catalog["counts"]["warnings"].as_u64().unwrap();
    let mut skipped = catalog["counts"]["skipped"].as_u64().unwrap();
    let mut failed = catalog["counts"]["failed"].as_u64().unwrap();
    for (kind, body) in &outputs {
        if kind != "processing" {
            continue;
        }
        warnings += body["diagnostics"].as_array().unwrap().len() as u64;
        skipped += body["counts"]["skippedInputs"].as_u64().unwrap();
        failed += body["counts"]["failedInputs"].as_u64().unwrap();
        if body["kind"] == "artifacts" || body["kind"] == "email" {
            skipped += body["details"]["diagnosticCounts"]["capabilityLimits"]
                .as_u64()
                .unwrap();
            skipped += body["details"]["diagnosticCounts"]["emptyInputs"]
                .as_u64()
                .unwrap();
        }
        if body["kind"] == "search" {
            skipped += body["details"]["content"]["skippedCount"].as_u64().unwrap();
        }
    }
    let before = analysis_result_read_work();
    publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();
    let published = analysis_result_read_work();
    assert_eq!(
        published.payload_reads - before.payload_reads,
        outputs.len() as u64
    );
    assert_eq!(
        published.recorded_store_opens - before.recorded_store_opens,
        1
    );
    let job = fixture.job();
    assert_eq!(job.status, "completed");
    assert_eq!(u64::from(job.warning_count), warnings);
    assert_eq!(u64::from(job.skipped_count), skipped);
    assert_eq!(u64::from(job.failed_count), failed);
    assert_eq!(job.partial, state == RunState::Partial);
    std::fs::remove_file(fixture.input_root.join("var/log/wtmp")).unwrap();
    publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();
    let replay = fixture.job();
    assert_eq!(analysis_result_read_work(), published);
    assert_eq!(
        (
            replay.warning_count,
            replay.skipped_count,
            replay.failed_count
        ),
        (job.warning_count, job.skipped_count, job.failed_count),
    );
}

#[test]
fn successful_run_keeps_binary_search_skips_separate_from_job_partial() {
    let mut fixture = Fixture::directory(false);
    let state = fixture.execute(false).unwrap();
    assert_eq!(state, RunState::Succeeded);
    let outputs = fixture.saved_outputs();
    let search = outputs
        .iter()
        .find(|(kind, output)| kind == "processing" && output["kind"] == "search")
        .unwrap();
    assert!(
        search.1["details"]["content"]["skippedCount"]
            .as_u64()
            .unwrap()
            > 0
    );
    publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();
    let job = fixture.job();
    assert_eq!(job.status, "completed");
    assert!(job.skipped_count > 0);
    assert_eq!(job.failed_count, 0);
    assert!(!job.partial);
}

#[test]
fn a_real_failed_input_keeps_its_reason_while_the_independent_published_member_stays_ready() {
    let mut fixture = Fixture::evidence_set(true);
    std::fs::remove_file(fixture.input_root.join("b-unavailable.raw")).unwrap();
    let state = fixture.execute(false).unwrap();
    assert_eq!(state, RunState::Partial);
    let ready_source = fixture
        .submission
        .import_options
        .as_ref()
        .unwrap()
        .sources
        .iter()
        .find(|source| source.import_set.as_ref().unwrap().index == 0)
        .unwrap();
    assert_eq!(
        DataSourceRepo::new(&fixture.runtime.connection)
            .find_storage(&domain::DataSourceId(ready_source.source_id.clone()))
            .unwrap()
            .unwrap()
            .import_state,
        "ready"
    );
    let outputs = fixture.saved_outputs();
    let catalog = outputs
        .iter()
        .find(|(kind, output)| {
            kind == "catalog" && output["capture"]["source"]["sourceId"] == ready_source.source_id
        })
        .unwrap();
    let catalog: import_core::catalog::CatalogBuildResult =
        serde_json::from_value(catalog.1.clone()).unwrap();
    let publication = StorageControlRepo::new(&fixture.runtime.connection)
        .find_operation(&catalog.publication.operation_id)
        .unwrap()
        .unwrap();
    assert_eq!(publication.state, StorageOperationState::Published);
    assert_eq!(
        publication.expected_batch_digest.as_deref(),
        Some(catalog.publication.batch_receipt.as_str())
    );
    publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();
    let plan = fixture.plan.as_ref().unwrap();
    let members = LinuxImportSetRepo::new(&fixture.runtime.connection)
        .find_members(&plan.import_set_id)
        .unwrap();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].import_state, "ready");
    assert!(members[0].data_source_id.is_some());
    assert_eq!(members[1].import_state, "failed");
    let failure: serde_json::Value =
        serde_json::from_str(members[1].last_error.as_ref().unwrap()).unwrap();
    assert_eq!(failure["kind"], "io_unavailable");
    let source_id = &fixture
        .submission
        .import_options
        .as_ref()
        .unwrap()
        .sources
        .iter()
        .find(|source| source.import_set.as_ref().unwrap().index == members[1].member_index)
        .unwrap()
        .source_id;
    let StructureInputRef::Intake { intake } = fixture
        .submission
        .inputs
        .iter()
        .find(|input| input.source_id() == source_id)
        .unwrap()
    else {
        panic!("evidence-set import must retain its actual input ticket");
    };
    let result = StructureRunInputRepo::new(&fixture.runtime.connection)
        .find(&fixture.owner, &intake.ticket_id)
        .unwrap()
        .unwrap();
    let StructureBootstrapResult::Failed {
        failure: persisted, ..
    } = result.result
    else {
        panic!("unavailable input must persist its actual failure");
    };
    assert_eq!(serde_json::to_value(&persisted).unwrap(), failure);
    let goals = StructureRunRepo::new(&fixture.runtime.connection)
        .goal_results(&fixture.owner.key, &fixture.owner.attempt_id)
        .unwrap();
    let failed = goals
        .iter()
        .filter(|goal| goal.consumer_id == result.definition.input_subject_id)
        .collect::<Vec<_>>();
    assert_eq!(failed.len(), fixture.submission.goals.len());
    for goal in failed {
        assert_eq!(goal.status, TargetStatus::Failed);
        assert_eq!(
            goal.error,
            Some(StructureGoalFailure::Target {
                failure: TargetFailure::IoUnavailable,
            })
        );
        assert_eq!(
            goal.work_keys,
            std::collections::BTreeSet::from([result.work_key.clone()])
        );
        assert!(goal.evidence_ids.is_empty());
    }
    let independent =
        domain::structure::canonical_identity("source-capture-v1", &catalog.capture).unwrap();
    assert!(goals.iter().any(|goal| {
        goal.consumer_id == independent
            && goal.status == TargetStatus::Verified
            && !goal.evidence_ids.is_empty()
    }));
    let stored = persistence_sqlite::test_fixtures::import_set_outcome(
        &fixture.runtime.connection,
        &fixture.runtime.case_id.0,
        &plan.import_set_id,
    )
    .unwrap();
    let totals = (stored.0, stored.1, stored.2);
    assert_eq!(totals, ("partial".into(), 1, 1));
    assert_eq!(fixture.job().status, "completed");
    assert!(fixture.job().failed_count > 0);
    assert!(fixture.job().partial);
}

#[test]
fn interrupted_finalization_projects_the_real_published_member_without_an_invalid_sql_state() {
    let mut fixture = Fixture::evidence_set(false);
    persistence_sqlite::test_fixtures::reject_run_completion(&fixture.runtime.connection).unwrap();
    assert!(fixture.execute(false).is_err());
    assert_eq!(
        StructureRunRepo::new(&fixture.runtime.connection)
            .get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Interrupted,
    );
    let saved = fixture.saved_outputs();
    assert!(!saved.is_empty());
    structure_runtime::runs::recover_case_runs(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.runtime.case_id.0,
    )
    .unwrap();
    assert_eq!(fixture.saved_outputs(), saved);
    let lifecycle =
        persistence_sqlite::repositories::StructureLifecycleRepo::new(&fixture.runtime.connection);
    let outcome = lifecycle.get_outcome(&fixture.owner).unwrap().unwrap();
    let summary: serde_json::Value = serde_json::from_str(&outcome.summary_json).unwrap();
    assert!(summary["sources"]
        .as_object()
        .unwrap()
        .values()
        .all(|source| source["published"].is_object()));
    assert_eq!(
        lifecycle
            .get_publication(&fixture.owner)
            .unwrap()
            .unwrap()
            .status,
        "published"
    );
    assert_eq!(
        structure_runtime::runs::recover_case_runs(
            &mut fixture.runtime.connection,
            fixture.runtime.root.path(),
            &fixture.runtime.case_id.0,
        )
        .unwrap(),
        0
    );
    assert_eq!(
        persistence_sqlite::repositories::StructureLifecycleRepo::new(&fixture.runtime.connection)
            .get_outcome(&fixture.owner)
            .unwrap()
            .unwrap(),
        outcome
    );
    let members = LinuxImportSetRepo::new(&fixture.runtime.connection)
        .find_members(&fixture.plan.as_ref().unwrap().import_set_id)
        .unwrap();
    assert_eq!(members.len(), 2);
    assert!(members.iter().all(|member| member.import_state == "ready"));
    assert_eq!(fixture.job().status, "failed");
    assert_eq!(fixture.job().detail, "Import interrupted");
    let set_state = persistence_sqlite::test_fixtures::import_set_outcome(
        &fixture.runtime.connection,
        &fixture.runtime.case_id.0,
        &fixture.plan.as_ref().unwrap().import_set_id,
    )
    .unwrap()
    .0;
    assert_eq!(set_state, "interrupted");
}

#[test]
fn cancellation_before_bootstrap_preserves_zero_observed_failures_and_cancelled_members() {
    let mut fixture = Fixture::evidence_set(false);
    assert_eq!(fixture.execute(true).unwrap(), RunState::Cancelled);
    publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        RunState::Cancelled,
    )
    .unwrap();
    let job = fixture.job();
    assert_eq!(job.status, "cancelled");
    assert_eq!(
        (job.warning_count, job.skipped_count, job.failed_count),
        (0, 0, 0)
    );
    let members = LinuxImportSetRepo::new(&fixture.runtime.connection)
        .find_members(&fixture.plan.as_ref().unwrap().import_set_id)
        .unwrap();
    assert_eq!(members.len(), 2);
    assert!(members
        .iter()
        .all(|member| member.import_state == "cancelled" && member.data_source_id.is_none()));
}

#[test]
fn rejected_job_completion_rolls_back_member_and_job_projection_together() {
    let mut fixture = Fixture::evidence_set(false);
    let state = fixture.execute(false).unwrap();
    let original = fixture.job();
    let sets = LinuxImportSetRepo::new(&fixture.runtime.connection);
    let set_id = &fixture.plan.as_ref().unwrap().import_set_id;
    let members = sets.find_members(set_id).unwrap();
    persistence_sqlite::test_fixtures::reject_job_completion(&fixture.runtime.connection).unwrap();
    assert!(publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .is_err());
    assert_eq!(
        LinuxImportSetRepo::new(&fixture.runtime.connection)
            .find_members(set_id)
            .unwrap(),
        members
    );
    let job = fixture.job();
    assert_eq!(job.status, original.status);
    assert_eq!(
        (job.warning_count, job.skipped_count, job.failed_count),
        (
            original.warning_count,
            original.skipped_count,
            original.failed_count
        ),
    );
}

#[test]
fn foreign_owners_and_unfinished_run_states_cannot_publish_the_jobs_outcome() {
    let mut fixture = Fixture::evidence_set(false);
    assert!(publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        RunState::Queued,
    )
    .is_err());
    let state = fixture.execute(false).unwrap();
    let mut wrong = fixture.owner.clone();
    wrong.owner_id = "unregistered-import-owner".into();
    assert!(publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &wrong,
        state,
    )
    .is_err());
    assert_eq!(fixture.job().status, "running");
}
