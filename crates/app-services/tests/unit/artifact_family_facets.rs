use super::*;
use persistence_source::instrumentation;
use persistence_source::test_fixtures::corrupt_artifact_type_counts;
use persistence_source::test_fixtures::ArtifactTypeCountState;

fn case_counts(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
) -> Vec<(String, u64)> {
    get_artifact_family_counts_for_case(connection, root, &domain::CaseId("case-1".into()))
        .unwrap()
        .into_iter()
        .map(|item| (item.family, item.count))
        .collect()
}

#[test]
fn case_family_facets_use_type_counts_and_preserve_source_platforms() {
    let root = tempfile::tempdir().unwrap();
    let case_conn = in_memory_case_db();
    let first = open_fixture_source(root.path(), &DataSourceId("ds-1".into()));
    let second = register_ready_source(&case_conn, root.path(), "ds-2");
    persistence_sqlite::test_fixtures::ready_source(
        &case_conn,
        &DataSourceId("ds-2".into()),
        domain::DataSourcePlatform::Windows,
    )
    .unwrap();
    let mut expected = BTreeMap::<String, u64>::new();
    for (source_id, connection) in [("ds-1", &first), ("ds-2", &second)] {
        let records = (0..2_048)
            .map(|index| {
                let family = if index % 2 == 0 {
                    "EventLog"
                } else {
                    "Prefetch"
                };
                *expected.entry(family.to_owned()).or_default() += 1;
                let mut artifact = make_artifact(family, "family-count");
                artifact.id = ArtifactId(format!("artifact-{index}"));
                artifact
            })
            .collect::<Vec<_>>();
        persist_fixture_artifacts(connection, &records, "case-1", source_id).unwrap();
    }
    instrumentation::enable();
    instrumentation::reset();
    let observed = case_counts(&case_conn, root.path());
    let families =
        get_artifact_families_for_case(&case_conn, root.path(), &domain::CaseId("case-1".into()))
            .unwrap();
    let sources =
        super::super::family_facets::get_source_attributed_artifact_family_counts_for_case(
            &case_conn,
            root.path(),
            &domain::CaseId("case-1".into()),
        )
        .unwrap();
    let counters = instrumentation::snapshot();
    instrumentation::disable();
    assert_eq!(observed, expected.into_iter().collect::<Vec<_>>());
    assert_eq!(families, vec!["EventLog", "Prefetch"]);
    assert_eq!(sources.len(), 4);
    for item in sources {
        assert_eq!(item.count, 1_024);
        let expected_platform = if item.data_source_id.0 == "ds-1" {
            domain::DataSourcePlatform::Linux
        } else {
            assert_eq!(item.data_source_id.0, "ds-2");
            domain::DataSourcePlatform::Windows
        };
        assert_eq!(item.platform, expected_platform);
    }
    assert!(counters.scan_entries < 100, "record scan: {counters:?}");
    assert!(counters.point_reads < 100, "record reads: {counters:?}");
}

#[test]
fn empty_case_family_facets_need_no_type_count_marker() {
    let root = tempfile::tempdir().unwrap();
    let case_conn = in_memory_case_db();
    let _source = open_fixture_source(root.path(), &DataSourceId("ds-1".into()));
    assert!(case_counts(&case_conn, root.path()).is_empty());
    assert!(get_artifact_families_for_case(
        &case_conn,
        root.path(),
        &domain::CaseId("case-1".into()),
    )
    .unwrap()
    .is_empty());
}

#[test]
fn nonempty_source_without_counts_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let case_conn = in_memory_case_db();
    let source = open_fixture_source(root.path(), &DataSourceId("ds-1".into()));
    persist_fixture_artifacts(
        &source,
        &[make_artifact("EventLog", "event")],
        "case-1",
        "ds-1",
    )
    .unwrap();
    corrupt_artifact_type_counts(&source, "ds-1", ArtifactTypeCountState::Missing).unwrap();
    let error = get_artifact_family_counts_for_case(
        &case_conn,
        root.path(),
        &domain::CaseId("case-1".into()),
    )
    .unwrap_err();
    assert!(matches!(error, ArtifactServiceError::InvalidInput(_)));
    assert!(error.to_string().contains("type-count index is not ready"));
    assert!(error.to_string().contains("re-import the data source"));
}

#[test]
fn malformed_type_count_marker_is_reported_without_scanning_records() {
    let root = tempfile::tempdir().unwrap();
    let case_conn = in_memory_case_db();
    let source = open_fixture_source(root.path(), &DataSourceId("ds-1".into()));
    corrupt_artifact_type_counts(&source, "ds-1", ArtifactTypeCountState::Malformed).unwrap();
    let error =
        get_artifact_families_for_case(&case_conn, root.path(), &domain::CaseId("case-1".into()))
            .unwrap_err();
    assert!(matches!(error, ArtifactServiceError::Other(_)));
    assert!(error.to_string().contains("schema marker is malformed"));
}
