#[allow(dead_code)]
#[path = "../support/namespace_snapshot.rs"]
mod fixture;
use crate as kernel;

use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

use rusqlite::{
    hooks::{AuthAction, AuthContext, Authorization},
    Connection,
};

use super::SourceReadScope;
use fixture::Fixture;

#[derive(Default)]
struct ObservedQueries {
    tables: Mutex<BTreeSet<String>>,
    data_versions: AtomicUsize,
}

impl ObservedQueries {
    fn take(&self) -> (BTreeSet<String>, usize) {
        (
            std::mem::take(&mut *self.tables.lock().unwrap()),
            self.data_versions.swap(0, Ordering::AcqRel),
        )
    }
}

fn observe(connection: &mut Connection) -> Arc<ObservedQueries> {
    let observed = Arc::new(ObservedQueries::default());
    let queries = Arc::clone(&observed);
    connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            match context.action {
                AuthAction::Read { table_name, .. } => {
                    queries.tables.lock().unwrap().insert(table_name.into());
                }
                AuthAction::Pragma { pragma_name, .. }
                    if pragma_name.eq_ignore_ascii_case("data_version") =>
                {
                    queries.data_versions.fetch_add(1, Ordering::AcqRel);
                }
                _ => {}
            }
            Authorization::Allow
        }))
        .unwrap();
    observed
}

fn observe_scope(scope: &SourceReadScope) -> (Arc<ObservedQueries>, Arc<ObservedQueries>) {
    let case = observe(&mut scope.0.database.lock().unwrap().connection);
    let control = observe(
        &mut scope
            .0
            .generation
            .as_ref()
            .unwrap()
            .control
            .lock()
            .unwrap()
            .connection,
    );
    (case, control)
}

fn assert_cached_queries(
    scope: &SourceReadScope,
    case: &ObservedQueries,
    control: &ObservedQueries,
) {
    scope.validate_cached().unwrap();
    for observed in [case, control] {
        let (tables, versions) = observed.take();
        assert!(tables.is_empty(), "{tables:?}");
        assert!(versions > 0);
    }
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
    let (tables, versions) = case.take();
    assert!(tables.contains("source_revisions"));
    assert!(tables.contains("data_sources"));
    assert!(versions > 0);
    let (tables, versions) = control.take();
    assert!(tables.contains("source_meta"));
    assert!(versions > 0);
    assert_cached_queries(&scope, &case, &control);
}

#[test]
fn external_case_and_control_commits_refresh_only_their_own_cached_queries() {
    let fixture = Fixture::new(3);
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source).unwrap();
    let (case, control) = observe_scope(&scope);
    let writer = fixture.control();
    writer
        .execute(
            "UPDATE data_sources SET name=?1 WHERE id=?2",
            ["Updated source name", fixture.source.source_id.as_str()],
        )
        .unwrap();
    scope.validate_cached().unwrap();
    let (tables, versions) = case.take();
    assert!(tables.is_empty(), "{tables:?}");
    assert!(versions > 0);
    let (tables, versions) = control.take();
    assert!(tables.contains("source_meta"));
    assert!(versions > 0);
    assert_cached_queries(&scope, &case, &control);
    fixture
        .case
        .execute(
            "UPDATE cases SET name=?1 WHERE id=?2",
            ["Updated case name", fixture.source.case_id.as_str()],
        )
        .unwrap();
    scope.validate_cached().unwrap();
    let (tables, versions) = case.take();
    assert!(tables.contains("source_revisions"));
    assert!(tables.contains("data_sources"));
    assert!(versions > 0);
    let (tables, versions) = control.take();
    assert!(tables.is_empty(), "{tables:?}");
    assert!(versions > 0);
    assert_cached_queries(&scope, &case, &control);
}
