use crate::catalog_fixture as fixture;
use domain::evidence_lineage::{EvidenceRef, ReceiptRef};
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use structure_runtime::structure_runtime::published_source_seed;
use structure_runtime::structure_runtime::register_published_catalog;
use structure_runtime::structure_runtime::register_selected_native_processing;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::NativeProcessingSelection;
use structure_runtime::structure_runtime::RuntimeStart;

#[test]
fn investigation_write_failure_preserves_canonical_facts_and_retries_without_revising_them() {
    let mut case = fixture::Fixture::new();
    let input = case.observed_directory_with_files(
        "graph-failure",
        &[("home/analyst/.bash_history", b"whoami\nid\n")],
    );
    let mut request = case.request(vec![input.capture.clone()]);
    request
        .goals
        .insert(domain::structure::StructureGoal::Analyze);
    request.analysis_profiles.insert("native-artifacts".into());
    request.resource_policy.page_rows = 1;
    let owner = case.running(&request, "graph-failure");
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        structure_runtime::structure_runtime::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: None,
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::Artifacts,
        Default::default(),
        None,
    )
    .unwrap();
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &case.connection,
        persistence_sqlite::test_fixtures::RuntimeFault::InvestigationWrite,
        true,
    )
    .unwrap();
    let seed = published_source_seed(
        &case.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut case.connection,
            case_root: case.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &case.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.failed_activity_count, 0);
    let result = report
        .analysis_results
        .values()
        .find(|result| result.details["kind"] == "artifacts")
        .unwrap();
    let native = persistence_source::analysis_results::read_analysis_result(
        case.root.path(),
        &input.capture.source,
        &result.receipt.id,
    )
    .unwrap();
    assert_eq!(native.receipt, result.receipt);
    let generation = ReceiptRef::from_snapshot(&result.receipt)
        .unwrap()
        .generation()
        .clone();
    let facts = versions(&case.connection);
    assert!(facts.len() > 2);
    let failed: u64 = persistence_sqlite::test_fixtures::failed_investigation_count(
        &case.connection,
        "investigation_write_failed",
    )
    .unwrap();
    assert_eq!(failed, 1);
    let store = persistence_source::runtime::open_source_read_only(
        case.root.path(),
        &input.capture.source.source_id,
    )
    .unwrap();
    let records = store
        .artifact_list_by_source_bounded(
            &store.snapshot(),
            &input.capture.source.source_id,
            None,
            8,
            1024 * 1024,
        )
        .unwrap();
    assert_eq!(records.records.len(), 2);
    let mut subjects = Vec::new();
    for record in records.records {
        let subject =
            EvidenceRef::artifact(generation.clone(), domain::ArtifactId(record.id)).unwrap();
        assert!(EvidenceLineageRepo::new(&case.connection)
            .availability(&subject)
            .unwrap()
            .is_available());
        assert!(!EvidenceLineageRepo::new(&case.connection)
            .investigation_contains(&subject)
            .unwrap());
        subjects.push(subject);
    }
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &case.connection,
        persistence_sqlite::test_fixtures::RuntimeFault::InvestigationWrite,
        false,
    )
    .unwrap();
    let recovered = structure_runtime::evidence_lineage_service::recover_pending_for_run(
        &mut case.connection,
        case.root.path(),
        &owner,
        &request.resource_policy,
        &case.cancel,
    )
    .unwrap();
    assert_eq!(recovered.completed_intents, 1);
    assert_eq!(recovered.failed_investigation_intents, 0);
    assert_eq!(versions(&case.connection), facts);
    for subject in &subjects {
        assert!(EvidenceLineageRepo::new(&case.connection)
            .investigation_contains(subject)
            .unwrap());
    }
    assert_eq!(
        persistence_sqlite::test_fixtures::investigation_link_count(&case.connection).unwrap(),
        0
    );
    assert_eq!(
        structure_runtime::evidence_lineage_service::recover_pending_for_run(
            &mut case.connection,
            case.root.path(),
            &owner,
            &request.resource_policy,
            &case.cancel,
        )
        .unwrap()
        .completed_intents,
        0
    );
}

#[test]
fn replaced_source_during_investigation_recovery_preserves_an_independent_projection() {
    let mut case = fixture::Fixture::new();
    let inputs = ["replaced", "independent"].map(|name| {
        case.observed_directory_with_files(name, &[("home/analyst/.bash_history", b"whoami\nid\n")])
    });
    let mut request = case.request(inputs.iter().map(|input| input.capture.clone()).collect());
    request
        .goals
        .insert(domain::structure::StructureGoal::Analyze);
    request.analysis_profiles.insert("native-artifacts".into());
    request.resource_policy.page_rows = 1;
    let owner = case.running(&request, "investigation-source-replacement");
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        structure_runtime::structure_runtime::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: None,
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::Artifacts,
        Default::default(),
        None,
    )
    .unwrap();
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &case.connection,
        persistence_sqlite::test_fixtures::RuntimeFault::InvestigationWrite,
        true,
    )
    .unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = inputs
        .iter()
        .map(|input| published_source_seed(&case.connection, &input.capture, &scope).unwrap())
        .collect();
    let report = run(
        RuntimeStart {
            connection: &mut case.connection,
            case_root: case.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &case.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap();
    assert_eq!(report.failed_activity_count, 0);
    assert_eq!(report.analysis_results.len(), 2);
    let facts = versions(&case.connection);
    let replaced = &inputs[0].capture.source;
    {
        let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&case.connection);
        let (_, mut content) = revisions
            .current(&replaced.case_id, &replaced.source_id)
            .unwrap();
        content.metadata_identity = Some("replaced-after-canonical-publication".into());
        revisions
            .bind(&replaced.case_id, &replaced.source_id, &content, true)
            .unwrap();
        persistence_sqlite::test_fixtures::set_runtime_fault(
            &case.connection,
            persistence_sqlite::test_fixtures::RuntimeFault::InvestigationWrite,
            false,
        )
        .unwrap();
    }
    for expected_completed in [1, 0] {
        let recovered = structure_runtime::evidence_lineage_service::recover_pending_for_run(
            &mut case.connection,
            case.root.path(),
            &owner,
            &request.resource_policy,
            &case.cancel,
        )
        .unwrap();
        assert_eq!(recovered.completed_intents, expected_completed);
        assert_eq!(recovered.unavailable_intents, 1);
        assert_eq!(recovered.failed_investigation_intents, 0);
        assert_eq!(versions(&case.connection), facts);
    }
    let failed: u64 = persistence_sqlite::test_fixtures::failed_investigation_count(
        &case.connection,
        "source_unavailable",
    )
    .unwrap();
    assert_eq!(failed, 1);
    for result in report.analysis_results.values() {
        let generation = ReceiptRef::from_snapshot(&result.receipt)
            .unwrap()
            .generation()
            .clone();
        let native = persistence_source::runtime::open_source_read_only(
            case.root.path(),
            &result.source_revision.source_id,
        )
        .unwrap();
        let artifacts = native
            .artifact_list_by_source_bounded(
                &native.snapshot(),
                &result.source_revision.source_id,
                None,
                8,
                1024 * 1024,
            )
            .unwrap();
        assert_eq!(artifacts.records.len(), 2);
        for artifact in artifacts.records {
            let subject =
                EvidenceRef::artifact(generation.clone(), domain::ArtifactId(artifact.id)).unwrap();
            assert_eq!(
                EvidenceLineageRepo::new(&case.connection)
                    .investigation_contains(&subject)
                    .unwrap(),
                result.source_revision == inputs[1].capture.source
            );
        }
        let stored = persistence_source::analysis_results::read_analysis_result(
            case.root.path(),
            &result.source_revision,
            &result.receipt.id,
        );
        if &result.source_revision == replaced {
            assert!(
                persistence_sqlite::repositories::SourceRevisionRepo::new(&case.connection,)
                    .require_current(&result.source_revision)
                    .is_err()
            );
        }
        assert_eq!(stored.unwrap().receipt, result.receipt);
    }
}

fn versions(connection: &persistence_sqlite::CaseWriteSession) -> Vec<(String, String)> {
    persistence_sqlite::test_fixtures::assertion_versions(connection).unwrap()
}
