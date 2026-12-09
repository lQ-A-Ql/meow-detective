#[path = "support/native_catalog_runtime_fixture.rs"]
mod fixture;
#[path = "support/native_catalog_runtime_observed.rs"]
mod observed;
use domain::evidence_lineage::{EvidenceRef, ReceiptRef};
use fixture as catalog_fixture;
use import_core::import_analysis::ImportAnalysisMode;
use persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo;
use structure_runtime::structure_runtime::{
    native_catalog::{published_source_seed, register_published_catalog},
    native_processing::{register_selected_native_processing, NativeProcessingSelection},
    run, source_scope_id, ExecutableRegistry, RuntimeStart,
};

#[test]
fn investigation_write_failure_preserves_canonical_facts_and_retries_without_revising_them() {
    let case = fixture::Fixture::new();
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
        structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: None,
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::Artifacts,
        Default::default(),
        None,
    )
    .unwrap();
    case.connection
        .execute_batch(
            "CREATE TRIGGER reject_investigation BEFORE INSERT ON analysis_object_links
         BEGIN SELECT RAISE(ABORT,'investigation unavailable'); END;",
        )
        .unwrap();
    let report = run(
        RuntimeStart {
            connection: &case.connection,
            case_root: case.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &case.cancel,
        },
        vec![published_source_seed(
            &case.connection,
            &input.capture,
            &source_scope_id(&request).unwrap(),
        )
        .unwrap()],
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
    let failed:u64=case.connection.query_row(
        "SELECT count(*) FROM lineage_projection_intents WHERE projection='native-investigation-v1'
         AND state='failed' AND failure_code='investigation_write_failed'",[],|row|row.get(0),
    ).unwrap();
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
    for record in records.records {
        let subject =
            EvidenceRef::artifact(generation.clone(), domain::ArtifactId(record.id)).unwrap();
        assert!(EvidenceLineageRepo::new(&case.connection)
            .availability(&subject)
            .unwrap()
            .is_available());
    }
    case.connection
        .execute_batch("DROP TRIGGER reject_investigation")
        .unwrap();
    let recovered = structure_runtime::evidence_lineage::recover_investigation_for_run(
        &case.connection,
        case.root.path(),
        &owner,
        &request.resource_policy,
        &case.cancel,
    )
    .unwrap();
    assert_eq!(recovered.completed_intents, 1);
    assert_eq!(recovered.failed_investigation_intents, 0);
    assert_eq!(versions(&case.connection), facts);
    let links: u64 = case
        .connection
        .query_row("SELECT count(*) FROM analysis_object_links", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(links, 2);
    assert_eq!(
        structure_runtime::evidence_lineage::recover_investigation_for_run(
            &case.connection,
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
    let case = fixture::Fixture::new();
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
        structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: None,
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::Artifacts,
        Default::default(),
        None,
    )
    .unwrap();
    case.connection
        .execute_batch(
            "CREATE TRIGGER reject_investigation BEFORE INSERT ON analysis_object_links
             BEGIN SELECT RAISE(ABORT,'investigation unavailable'); END;",
        )
        .unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = inputs
        .iter()
        .map(|input| published_source_seed(&case.connection, &input.capture, &scope).unwrap())
        .collect();
    let report = run(
        RuntimeStart {
            connection: &case.connection,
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
    let revisions = persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
        &case.connection,
    );
    let (_, mut content) = revisions
        .current(&replaced.case_id, &replaced.source_id)
        .unwrap();
    content.metadata_identity = Some("replaced-after-canonical-publication".into());
    revisions
        .bind(&replaced.case_id, &replaced.source_id, &content, true)
        .unwrap();
    case.connection
        .execute_batch("DROP TRIGGER reject_investigation")
        .unwrap();
    for expected_completed in [1, 0] {
        let recovered = structure_runtime::evidence_lineage::recover_pending_for_run(
            &case.connection,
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
    let failed: u64 = case
        .connection
        .query_row(
            "SELECT count(*) FROM lineage_projection_intents
         WHERE projection='native-investigation-v1' AND state='failed'
         AND failure_code='source_unavailable'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(failed, 1);
    let linked_sources: Vec<String> = case.connection
        .prepare("SELECT DISTINCT evidence_source_id FROM analysis_object_links ORDER BY evidence_source_id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        linked_sources,
        vec![inputs[1].capture.source.source_id.clone()]
    );
    for result in report.analysis_results.values() {
        let stored = persistence_source::analysis_results::read_analysis_result(
            case.root.path(),
            &result.source_revision,
            &result.receipt.id,
        );
        if result.source_revision == inputs[1].capture.source {
            assert_eq!(stored.unwrap().receipt, result.receipt);
        } else {
            assert!(stored.is_err());
        }
    }
}

fn versions(connection: &rusqlite::Connection) -> Vec<(String, String)> {
    connection
        .prepare(
            "SELECT version_id,version_json FROM provenance_assertion_versions ORDER BY version_id",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}
use structure_runtime;
