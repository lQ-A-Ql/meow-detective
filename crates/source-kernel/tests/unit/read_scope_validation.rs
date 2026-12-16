#[allow(dead_code)]
#[path = "../support/namespace_snapshot.rs"]
mod fixture;
use crate as kernel;

use domain::{CaseId, DataSourceId};
use persistence_source::repositories::DataSourceRepo;
use persistence_source::test_fixtures::attach_source_scope_query_observer;
use persistence_source::test_fixtures::SourceScopeQueryObserver;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::test_fixtures::attach_case_scope_query_observer;
use persistence_sqlite::test_fixtures::CaseScopeQueryObserver;

use super::SourceReadScope;
use fixture::Fixture;

fn observe_scope(scope: &SourceReadScope) -> (CaseScopeQueryObserver, SourceScopeQueryObserver) {
    let case =
        attach_case_scope_query_observer(&mut scope.0.database.lock().unwrap().connection).unwrap();
    let control = attach_source_scope_query_observer(
        &mut scope
            .0
            .generation
            .as_ref()
            .unwrap()
            .control
            .lock()
            .unwrap()
            .connection,
    )
    .unwrap();
    (case, control)
}

fn assert_cached_queries(
    scope: &SourceReadScope,
    case: &CaseScopeQueryObserver,
    control: &SourceScopeQueryObserver,
) {
    scope.validate_cached().unwrap();
    let reads = case.take();
    assert_eq!(reads.table_reads, 0);
    assert_eq!(reads.revision_reads, 0);
    assert_eq!(reads.registration_reads, 0);
    assert!(reads.data_version_reads > 0);
    let reads = control.take();
    assert_eq!(reads.table_reads, 0);
    assert_eq!(reads.metadata_reads, 0);
    assert!(reads.data_version_reads > 0);
}

#[test]
fn unchanged_scope_versions_skip_snapshot_and_binding_queries_until_full_validation() {
    let fixture = Fixture::new(3);
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source).unwrap();
    let (case, control) = observe_scope(&scope);
    for _ in 0..3 {
        assert_cached_queries(&scope, &case, &control);
    }
    scope.validate_full().unwrap();
    let reads = case.take();
    assert!(reads.revision_reads > 0);
    assert!(reads.registration_reads > 0);
    assert!(reads.data_version_reads > 0);
    let reads = control.take();
    assert!(reads.metadata_reads > 0);
    assert!(reads.data_version_reads > 0);
    assert_cached_queries(&scope, &case, &control);
}

#[test]
fn external_case_and_control_commits_refresh_only_their_own_cached_queries() {
    let fixture = Fixture::new(3);
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source).unwrap();
    let (case, control) = observe_scope(&scope);
    let writer = fixture.control();
    let case_id = CaseId(fixture.source.case_id.clone());
    let source_id = DataSourceId(fixture.source.source_id.clone());
    let source_repo = DataSourceRepo::new(&writer);
    let mut source = source_repo
        .find_by_id(&case_id, &source_id)
        .unwrap()
        .unwrap();
    source.name = "Updated source name".into();
    source_repo
        .upsert_source_local_metadata(&case_id, &source)
        .unwrap();
    scope.validate_cached().unwrap();
    let reads = case.take();
    assert_eq!(reads.table_reads, 0);
    assert_eq!(reads.revision_reads, 0);
    assert_eq!(reads.registration_reads, 0);
    assert!(reads.data_version_reads > 0);
    let reads = control.take();
    assert!(reads.metadata_reads > 0);
    assert!(reads.data_version_reads > 0);
    assert_cached_queries(&scope, &case, &control);
    let case_repo = CaseRepo::new(&fixture.case);
    let mut metadata = case_repo.find_by_id(&case_id).unwrap().unwrap();
    metadata.name = "Updated case name".into();
    case_repo.update(&metadata).unwrap();
    scope.validate_cached().unwrap();
    let reads = case.take();
    assert!(reads.revision_reads > 0);
    assert!(reads.registration_reads > 0);
    assert!(reads.data_version_reads > 0);
    let reads = control.take();
    assert_eq!(reads.table_reads, 0);
    assert_eq!(reads.metadata_reads, 0);
    assert!(reads.data_version_reads > 0);
    assert_cached_queries(&scope, &case, &control);
}
