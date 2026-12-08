#![cfg(windows)]

#[path = "support/analysis_baseline_integrity.rs"]
mod integrity_fixture;
mod plugin_fixture_util;
#[path = "support/plugin_runtime.rs"]
mod plugin_runtime;

use std::{sync::atomic::AtomicBool, time::Duration};

use analysis_core::analysis_service::{AnalysisBaseline, AnalysisServiceError};
use domain::structure::RunState;
use persistence_sqlite::repositories::{
    source_capability_repo::SourceCapabilityRepo,
    structure_receipt_repo::StructureReceiptRepo,
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};

use plugin_runtime::PluginCase;

fn reject_modified_baseline(mutate: fn(&PluginCase), empty: bool) {
    let mut fixture = integrity_fixture::confirmed_native_case();
    let first = fixture.start("confirmed-integrity-baseline");
    fixture.wait(&first);
    let (prior, _) = fixture.confirmed();
    let connection = fixture.active.connection().unwrap();
    let prior_capability = SourceCapabilityRepo::new(&connection)
        .get(
            &fixture.active.meta.id.0,
            &fixture.source_id().0,
            "artifacts",
        )
        .unwrap()
        .unwrap();
    drop(connection);
    mutate(&fixture);
    let scope = source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
        &fixture.active.case_root,
        &fixture.capture.source,
    )
    .unwrap();
    let connection = fixture.active.connection().unwrap();
    assert!(matches!(
        AnalysisBaseline::resolve(
            &connection,
            &fixture.active.case_root,
            &scope,
            &AtomicBool::new(false),
        ),
        Err(AnalysisServiceError::InvalidInput(_))
    ));
    drop(connection);
    let plugins = plugin_fixture_util::stage_plugins(if empty { &["action"] } else { &["good"] });
    let report = analysis_plugins::plugin_loader::load_plugins_from_dirs_reporting(&[plugins
        .path()
        .to_owned()]);
    assert_eq!(report.plugins.len(), 1);
    assert!(report.rejections.is_empty());
    fixture.capabilities = fixture.capabilities.with_plugins(report);
    let generations = integrity_fixture::generation_names(&fixture);
    let run = fixture.start("refuse-modified-baseline");
    let record = fixture.run(&run);
    let completion = fixture
        .tasks
        .wait_task(
            record.registration.job_id.as_deref().unwrap(),
            Duration::from_secs(30),
        )
        .expect("baseline validation task finished");
    let record = fixture.run(&run);
    assert!(
        matches!(
            record.state,
            RunState::Failed | RunState::Partial | RunState::Interrupted
        ),
        "unexpected baseline validation outcome: {completion:?}"
    );
    assert_eq!(integrity_fixture::generation_names(&fixture), generations);
    let connection = fixture.active.connection().unwrap();
    assert_eq!(
        SourceCapabilityRepo::new(&connection)
            .get(
                &fixture.active.meta.id.0,
                &fixture.source_id().0,
                "artifacts"
            )
            .unwrap()
            .unwrap(),
        prior_capability
    );
    assert_eq!(
        StructureReceiptRepo::new(&connection)
            .confirmed_snapshot(&fixture.active.meta.id.0, &prior.receipt.id)
            .unwrap(),
        Some(prior.receipt)
    );
    let page = StructureRunRepo::new(&connection)
        .list_activities(
            &record.registration.owner.key,
            &record.registration.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert!(page.next_cursor.is_none());
    let processing = page
        .entries
        .into_iter()
        .filter(|row| row.registration.definition["work"]["operationId"] == "process-plugins")
        .collect::<Vec<_>>();
    assert_eq!(processing.len(), 1);
    assert!(processing[0].registration.activity.output_receipt.is_none());
}

#[test]
fn modified_confirmed_artifact_rejects_empty_plugin_run() {
    reject_modified_baseline(integrity_fixture::modify_artifact, true);
}

#[test]
fn modified_confirmed_artifact_rejects_plugin_increment() {
    reject_modified_baseline(integrity_fixture::modify_artifact, false);
}

#[test]
fn modified_confirmed_timeline_rejects_empty_plugin_run() {
    reject_modified_baseline(integrity_fixture::modify_timeline, true);
}

#[test]
fn modified_confirmed_timeline_rejects_plugin_increment() {
    reject_modified_baseline(integrity_fixture::modify_timeline, false);
}

#[test]
fn validated_baseline_reuse_rejects_a_later_mutation_without_rescanning() {
    let fixture = integrity_fixture::confirmed_native_case();
    let first = fixture.start("confirmed-reuse-sequence");
    fixture.wait(&first);
    let (_, result) = fixture.confirmed();
    let connection = fixture.active.connection().unwrap();
    let scope = source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
        &fixture.active.case_root,
        &fixture.capture.source,
    )
    .unwrap();
    let baseline = AnalysisBaseline::resolve(
        &connection,
        &fixture.active.case_root,
        &scope,
        &AtomicBool::new(false),
    )
    .unwrap();
    drop(connection);
    baseline
        .require_reused_generation(&result.manifest.generation)
        .unwrap();
    integrity_fixture::modify_artifact(&fixture);
    persistence_source::fjall::instrumentation::enable();
    persistence_source::fjall::instrumentation::reset();
    assert!(matches!(
        baseline.require_reused_generation(&result.manifest.generation),
        Err(AnalysisServiceError::InvalidInput(_))
    ));
    let work = persistence_source::fjall::instrumentation::snapshot();
    assert_eq!(work.scan_calls, 0);
    assert_eq!(work.write_batches, 0);
}
