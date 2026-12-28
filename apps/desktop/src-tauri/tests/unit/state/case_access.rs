use super::*;

fn active_case(parent: &std::path::Path, name: &str) -> source_kernel::source_db::ActiveCase {
    app_services::cases::create_case(parent, name, None).unwrap()
}

#[test]
fn active_case_operation_uses_the_captured_session_and_rejects_a_reopened_case() {
    let parent =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.codex-tmp/case-access");
    std::fs::create_dir_all(&parent).unwrap();
    let directory = tempfile::tempdir_in(parent).unwrap();
    let active = active_case(directory.path(), "captured-session");
    let case_root = active.case_root.clone();
    let state = AppState::default();
    state.set_test_case(Some(active));
    let expected = require_active_case(&state).unwrap();
    let session = state
        .with_active_case(&expected, |active| {
            assert!(state.active_case.try_lock().is_ok());
            assert!(state.try_case_transition().is_err());
            let connection = active.write_session().map_err(|error| {
                CommandError::internal(format!("Case connection lock is unavailable: {error}"))
            })?;
            let stored = persistence_sqlite::repositories::CaseRepo::new(&*connection)
                .find_by_id(&domain::CaseId(expected.case_id.clone()))
                .map_err(CommandError::from_typed_service_error)?
                .expect("captured case is present");
            assert_eq!(stored.id.0, expected.case_id);
            Ok(active.session_id.clone())
        })
        .unwrap();
    assert_eq!(session, expected.session_id);
    state.set_test_case(None);
    state.set_test_case(Some(app_services::cases::open_case(&case_root).unwrap()));
    let called = std::cell::Cell::new(false);
    let error = state
        .with_active_case(&expected, |_| {
            called.set(true);
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.category, "validation");
    assert!(!called.get());
}

#[test]
fn active_case_operation_rejects_a_capture_from_another_case() {
    let parent =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.codex-tmp/case-access");
    std::fs::create_dir_all(&parent).unwrap();
    let directory = tempfile::tempdir_in(parent).unwrap();
    let state = AppState::default();
    state.set_test_case(Some(active_case(directory.path(), "first")));
    let expected = require_active_case(&state).unwrap();
    state.set_test_case(Some(active_case(directory.path(), "second")));
    let error = state.with_active_case(&expected, |_| Ok(())).unwrap_err();
    assert_eq!(error.category, "validation");
}

#[test]
fn case_bound_commands_reject_a_different_or_empty_case_identity() {
    let parent =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.codex-tmp/case-access");
    std::fs::create_dir_all(&parent).unwrap();
    let directory = tempfile::tempdir_in(parent).unwrap();
    let state = AppState::default();
    state.set_test_case(Some(active_case(directory.path(), "bound")));
    let conflicted = require_case(&state, "another-case").unwrap_err();
    assert_eq!(conflicted.code, "CONFLICT");
    assert_eq!(conflicted.category, "validation");
    let missing = require_case(&state, "  ").unwrap_err();
    assert_eq!(missing.code, "INVALID_INPUT");
}

#[cfg(feature = "mcp")]
#[test]
fn case_session_reader_rejects_transitions_and_observes_reopen() {
    let parent =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.codex-tmp/case-access");
    std::fs::create_dir_all(&parent).unwrap();
    let directory = tempfile::tempdir_in(parent).unwrap();
    let state = AppState::default();
    let reader = state.case_session_reader();
    assert!(reader.current().unwrap().is_none());
    assert!(reader.snapshot().unwrap().is_none());
    let active = active_case(directory.path(), "mcp-session");
    let root = active.case_root.clone();
    state.set_test_case(Some(active));
    let first = reader.current().unwrap().unwrap();
    let snapshot = reader.snapshot().unwrap().unwrap();
    assert_eq!(
        (&snapshot.case_id, &snapshot.session_id),
        (&first.0, &first.1)
    );
    assert!(state.try_case_transition().is_err());
    drop(snapshot);
    {
        let _transition = state.try_case_transition().unwrap();
        assert_eq!(reader.current().unwrap_err().code, "CONFLICT");
        assert_eq!(reader.snapshot().unwrap_err().code, "CONFLICT");
    }
    state.set_test_case(None);
    assert!(reader.current().unwrap().is_none());
    state.set_test_case(Some(app_services::cases::open_case(&root).unwrap()));
    let reopened = reader.current().unwrap().unwrap();
    assert_eq!(reopened.0, first.0);
    assert_ne!(reopened.1, first.1);
}
