use std::collections::BTreeMap;

use domain::structure::{ActivityState, StructureSubmission};
use import_core::{
    import_analysis::ImportAnalysisMode, native_processing_service::NativeProcessingResult,
};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use super::{support, Fixture};
use crate::structure_runtime::{run, RuntimeStart};

#[test]
fn native_import_search_waits_for_analysis_and_timeline_publication_on_each_source() {
    let fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &fixture,
        "ordered-native-publication",
        domain::DataSourcePlatform::Linux,
        &[
            ("home/analyst/.bash_history", b"whoami\nid\n"),
            ("report.txt", b"independent searchable source"),
        ],
    );
    let mut request = support::request(&fixture, &capture);
    request.resource_policy.cpu = 2;
    let entry = support::seed(&fixture, &request, &capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, Some(1));
    let matched = registry
        .matching(&entry)
        .into_iter()
        .map(|operation| operation.descriptor().operation_id)
        .collect::<Vec<_>>();
    assert_eq!(matched, vec!["process-platform"]);
    let owner = fixture.running(&request, "ordered-native-publication");
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            registry: &registry,
            owner: &owner,
            cancel: &fixture.cancel,
        },
        vec![entry],
        vec![],
    )
    .unwrap();
    assert_eq!(report.activity_count, 5);
    assert_eq!(report.failed_activity_count, 0);
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    let mut executions = BTreeMap::new();
    for (key, output) in &report.analysis_results {
        let result: NativeProcessingResult =
            serde_json::from_value(output.details.clone()).unwrap();
        executions.insert(result.kind.as_str(), key.as_str());
    }
    let events = |kind: &str, state: &str| -> u64 {
        fixture
            .connection
            .query_row(
                "SELECT sequence FROM structure_run_events
                 WHERE case_id=?1 AND run_id=?2 AND work_key=?3
                   AND json_extract(event_json,'$.kind')='activity_state_changed'
                   AND json_extract(event_json,'$.state')=?4",
                rusqlite::params![owner.key.case_id, owner.key.run_id, executions[kind], state,],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert!(events("platform", "succeeded") < events("graph", "running"));
    assert!(events("graph", "succeeded") < events("artifacts", "running"));
    assert!(events("artifacts", "succeeded") < events("timeline", "running"));
    assert!(events("timeline", "succeeded") < events("search", "running"));
    let source = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &capture.source.source_id,
    )
    .unwrap();
    let marker = source
        .search_projection_marker(&source.snapshot(), &capture.source.source_id)
        .unwrap()
        .unwrap();
    let search = report.analysis_results[executions["search"]].clone();
    assert_eq!(search.details["details"]["generation"], marker.generation);
    assert_eq!(marker.catalog_generation.source_revision(), &capture.source);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .activity_counts(&owner)
            .unwrap(),
        (5, 0)
    );
}
