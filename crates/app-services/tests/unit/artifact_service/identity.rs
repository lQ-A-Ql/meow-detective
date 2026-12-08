use super::*;
use crate::artifact_service::result_identity::{native_from_connection, ResultReadIdentity};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

#[test]
fn result_identity_reuses_dependency_validation_until_database_versions_change() {
    let workspace = tempfile::tempdir().unwrap();
    let mut case = in_memory_case_db();
    let case_id = domain::CaseId("case-1".into());
    let source = DataSourceId("ds-1".into());
    let connection = open_fixture_source(workspace.path(), &source);
    persist_fixture_artifacts(
        &connection,
        &[make_artifact("EventLog", "one")],
        &case_id.0,
        &source.0,
    )
    .unwrap();
    let native = native_from_connection(&connection).unwrap();
    let revision = native.artifact_cursor_revision(&native.snapshot()).unwrap();
    let dependency_reads = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&dependency_reads);
    case.authorizer(Some(move |context: AuthContext<'_>| {
        if matches!(
            context.action,
            AuthAction::Read {
                table_name: "structure_view_inputs",
                ..
            }
        ) {
            observed.fetch_add(1, Ordering::Relaxed);
        }
        Authorization::Allow
    }))
    .unwrap();
    let identity =
        ResultReadIdentity::capture(&case, &case_id, &source, native, revision, "artifacts")
            .unwrap();
    let initial = dependency_reads.load(Ordering::Relaxed);
    assert!(initial > 0);
    for _ in 0..20 {
        identity
            .require_current(&case, &identity.origin.storage_generation, revision)
            .unwrap();
    }
    assert_eq!(dependency_reads.load(Ordering::Relaxed), initial);
    case.execute(
        "UPDATE cases SET notes='query-version-check' WHERE id=?1",
        [&case_id.0],
    )
    .unwrap();
    identity
        .require_current(&case, &identity.origin.storage_generation, revision)
        .unwrap();
    let refreshed = dependency_reads.load(Ordering::Relaxed);
    assert!(refreshed > initial);
    identity
        .require_current(&case, &identity.origin.storage_generation, revision)
        .unwrap();
    assert_eq!(dependency_reads.load(Ordering::Relaxed), refreshed);
    query_identity_change::advance(&case, &case_id, &source).unwrap();
    assert!(identity
        .require_current(&case, &identity.origin.storage_generation, revision)
        .is_err());
}

#[test]
fn artifact_cursor_rejects_changed_source_revision_and_equal_revision_generation_replacement() {
    for change in 0..3 {
        let workspace = tempfile::tempdir().unwrap();
        let case = in_memory_case_db();
        let case_id = domain::CaseId("case-1".into());
        let source = DataSourceId("ds-1".into());
        let connection = open_fixture_source(workspace.path(), &source);
        persist_fixture_artifacts(
            &connection,
            &[
                make_artifact_at("first", "2026-12-07T01:00:00Z"),
                make_artifact_at("second", "2026-12-07T00:00:00Z"),
            ],
            &case_id.0,
            &source.0,
        )
        .unwrap();
        let before = get_artifact_rows_page_with_cursor_for_case(
            &case,
            workspace.path(),
            &case_id,
            None,
            0,
            1,
            None,
        )
        .unwrap();
        let revision =
            persistence_source::repositories::artifact_repo::ArtifactRepo::new(&connection)
                .cursor_revision()
                .unwrap();
        if change == 1 {
            query_identity_change::clone_generation(
                &connection,
                &source,
                "source.fjall.build.replacement",
            )
            .unwrap();
        } else if change == 0 {
            query_identity_change::advance(&case, &case_id, &source).unwrap();
        } else {
            persist_fixture_artifacts(
                &connection,
                &[make_artifact_at("first", "2026-12-07T02:00:00Z")],
                &case_id.0,
                &source.0,
            )
            .unwrap();
        }
        let current_revision =
            persistence_source::repositories::artifact_repo::ArtifactRepo::new(&connection)
                .cursor_revision()
                .unwrap();
        if change == 2 {
            assert_ne!(current_revision, revision);
        } else {
            assert_eq!(current_revision, revision);
        }
        let error = get_artifact_rows_page_with_cursor_for_case(
            &case,
            workspace.path(),
            &case_id,
            None,
            0,
            1,
            before.next_cursor.as_deref(),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("generation changed")
                || error.to_string().contains("snapshot changed"),
            "change {change} returned {error:?}",
        );
        let after =
            get_artifact_rows_page_for_case(&case, workspace.path(), &case_id, None, 0, 1).unwrap();
        assert_eq!(before.total, after.total);
        assert_eq!(before.items[0].id, after.items[0].id);
        assert_ne!(before.items[0].evidence_ref, after.items[0].evidence_ref);
        let stale = get_artifact_row_by_id_for_case(
            &case,
            workspace.path(),
            &case_id,
            before.items[0].evidence_ref.as_ref().unwrap(),
        )
        .unwrap_err();
        assert_eq!(
            transport::CommandError::from_typed_service_error(stale).code,
            "EVIDENCE_BINDING_CHANGED"
        );
        let current = get_artifact_row_by_id_for_case(
            &case,
            workspace.path(),
            &case_id,
            after.items[0].evidence_ref.as_ref().unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(current.evidence_ref, after.items[0].evidence_ref);
        assert_eq!(
            after.items[0].origin.as_ref().unwrap().record_revision,
            current_revision
        );
    }
}
