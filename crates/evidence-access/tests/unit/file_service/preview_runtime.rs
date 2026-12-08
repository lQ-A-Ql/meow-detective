use std::{thread, time::Duration};

use crate::file_service::{EvidenceSessionError, FileServiceError};
use domain::error::ServiceErrorCategory;
use domain::{CaseId, DataSourceId};

use super::{PreviewRuntimeRegistry, PreviewSession};

fn routed_session(case_id: &str, source_id: &str, file_id: &str) -> PreviewSession {
    PreviewSession::metadata_only(
        case_id.to_string(),
        source_id.to_string(),
        file_id.to_string(),
        4096,
        Some("application/octet-stream".to_string()),
    )
}

fn insert_routed_session(
    registry: &PreviewRuntimeRegistry,
    case_id: &str,
    source_id: &str,
    file_id: &str,
) -> String {
    let token = registry
        .begin_session(
            &CaseId(case_id.to_string()),
            &DataSourceId(source_id.to_string()),
        )
        .unwrap();
    registry
        .insert_session(&token, routed_session(case_id, source_id, file_id))
        .unwrap()
}

fn session_error(
    registry: &PreviewRuntimeRegistry,
    case_id: &str,
    handle_id: &str,
) -> EvidenceSessionError {
    match registry.get_session(case_id, handle_id) {
        Err(FileServiceError::Session(error)) => error,
        Err(error) => panic!("unexpected session error: {error}"),
        Ok(_) => panic!("ended session must reject another lease"),
    }
}

#[test]
fn opaque_handle_is_case_scoped_and_not_reversible() {
    let registry = PreviewRuntimeRegistry::default();
    let handle = insert_routed_session(&registry, "case-a", "source-a", "ds:source-a:file-a");

    assert!(handle.starts_with("preview:"));
    assert!(!handle.contains("case-a"));
    assert!(!handle.contains("source-a"));
    assert!(!handle.contains("file-a"));
    assert_eq!(
        registry
            .get_session("case-a", &handle)
            .unwrap()
            .global_file_id(),
        "ds:source-a:file-a"
    );
    assert_eq!(
        session_error(&registry, "case-b", &handle),
        EvidenceSessionError::Invalid
    );
    assert_eq!(
        session_error(&registry, "case-a", "preview:unknown"),
        EvidenceSessionError::Invalid
    );
}

#[test]
fn close_and_case_invalidation_return_distinct_session_errors() {
    let registry = PreviewRuntimeRegistry::default();
    let first = insert_routed_session(&registry, "case-a", "source-a", "file-a");
    let second = insert_routed_session(&registry, "case-a", "source-b", "file-b");

    assert!(registry.close_session("case-a", &first).unwrap());
    assert!(!registry.close_session("case-a", &first).unwrap());
    assert_eq!(
        session_error(&registry, "case-a", &first),
        EvidenceSessionError::Closed
    );
    assert_eq!(
        session_error(&registry, "case-b", &first),
        EvidenceSessionError::Invalid
    );
    registry.invalidate_case("case-a").unwrap();
    assert_eq!(
        session_error(&registry, "case-a", &second),
        EvidenceSessionError::Invalid
    );
}

#[test]
fn source_invalidation_does_not_evict_other_sources() {
    let registry = PreviewRuntimeRegistry::default();
    let first = insert_routed_session(&registry, "case-a", "source-a", "file-a");
    let second = insert_routed_session(&registry, "case-a", "source-b", "file-b");

    registry.invalidate_source("case-a", "source-a").unwrap();
    assert!(registry.get_session("case-a", &first).is_err());
    assert!(registry.get_session("case-a", &second).is_ok());
}

#[test]
fn session_budget_evicts_least_recently_used_handle() {
    let registry = PreviewRuntimeRegistry::new(Duration::from_secs(60), 2, 1);
    let first = insert_routed_session(&registry, "case-a", "source-a", "file-a");
    let second = insert_routed_session(&registry, "case-a", "source-a", "file-b");
    registry.get_session("case-a", &first).unwrap();
    let third = insert_routed_session(&registry, "case-a", "source-a", "file-c");

    assert!(registry.get_session("case-a", &first).is_ok());
    assert_eq!(
        session_error(&registry, "case-a", &second),
        EvidenceSessionError::Expired
    );
    assert!(registry.get_session("case-a", &third).is_ok());
}

#[test]
fn expired_session_is_not_rebuilt_from_file_id() {
    let registry = PreviewRuntimeRegistry::new(Duration::from_millis(1), 2, 1);
    let handle = insert_routed_session(&registry, "case-a", "source-a", "file-a");
    thread::sleep(Duration::from_millis(5));

    assert_eq!(
        session_error(&registry, "case-a", &handle),
        EvidenceSessionError::Expired
    );
    assert_eq!(registry.stats().unwrap().session_count, 0);
}

#[test]
fn ended_session_history_has_a_fixed_capacity_and_releases_old_identity() {
    let registry = PreviewRuntimeRegistry::default();
    let first = insert_routed_session(&registry, "case-a", "source-a", "file-a");
    registry.close_session("case-a", &first).unwrap();
    let capacity = registry.stats().unwrap().max_ended_sessions;
    let mut last = first.clone();
    for index in 0..capacity {
        last = insert_routed_session(&registry, "case-a", "source-a", &format!("file-{index}"));
        registry.close_session("case-a", &last).unwrap();
    }
    let stats = registry.stats().unwrap();
    assert_eq!(stats.session_count, 0);
    assert_eq!(stats.ended_session_count, capacity);
    assert_eq!(
        session_error(&registry, "case-a", &first),
        EvidenceSessionError::Invalid
    );
    assert_eq!(
        session_error(&registry, "case-a", &last),
        EvidenceSessionError::Closed
    );
    assert_eq!(
        session_error(&registry, "case-b", &last),
        EvidenceSessionError::Invalid
    );
}

#[test]
fn typed_session_errors_have_distinct_public_codes_and_require_explicit_open() {
    for (reason, code) in [
        (EvidenceSessionError::Closed, "EVIDENCE_SESSION_CLOSED"),
        (EvidenceSessionError::Expired, "EVIDENCE_SESSION_EXPIRED"),
        (EvidenceSessionError::Invalid, "EVIDENCE_SESSION_INVALID"),
    ] {
        assert_eq!(reason.code(), Some(code));
        assert_eq!(reason.category(), domain::error::ErrorCategory::Validation);
        assert_eq!(reason.recoverable(), Some(false));
        let error = FileServiceError::from(reason);
        assert_eq!(error.code(), Some(code));
        assert_eq!(error.category(), domain::error::ErrorCategory::Validation);
        assert_eq!(error.recoverable(), Some(false));
    }
}

#[test]
fn registry_stats_report_live_sessions_and_limits() {
    let registry = PreviewRuntimeRegistry::new(Duration::from_secs(60), 3, 2);
    insert_routed_session(&registry, "case-a", "source-a", "file-a");
    insert_routed_session(&registry, "case-a", "source-a", "file-b");

    let stats = registry.stats().unwrap();
    assert_eq!(stats.runtime_count, 0);
    assert_eq!(stats.filesystem_count, 0);
    assert_eq!(stats.session_count, 2);
    assert_eq!(stats.ended_session_count, 0);
    assert_eq!(stats.provider_constructions, 0);
    assert_eq!(stats.filesystem_constructions, 0);
    assert_eq!(stats.runtime_cache_capacity_bytes, 0);
    assert_eq!(stats.max_sessions, 3);
    assert_eq!(stats.max_runtimes, 2);
    assert_eq!(stats.max_filesystems, 16);
}

#[test]
fn invalidation_rejects_a_session_built_with_an_old_scope_token() {
    let registry = PreviewRuntimeRegistry::default();
    let case_id = CaseId("case-a".to_string());
    let source_id = DataSourceId("source-a".to_string());
    let token = registry.begin_session(&case_id, &source_id).unwrap();

    registry.invalidate_source("case-a", "source-a").unwrap();

    let error = registry
        .insert_session(&token, routed_session("case-a", "source-a", "file-a"))
        .expect_err("stale session must not be inserted");
    assert!(error.to_string().contains("no longer available"));
}

#[test]
fn preview_refresh_rejects_the_original_open_token_and_accepts_a_new_open() {
    let registry = PreviewRuntimeRegistry::default();
    let case_id = CaseId(format!("case-refresh-{}", uuid::Uuid::new_v4()));
    let source_id = DataSourceId("source".into());
    let read_lease =
        source_kernel::source_runtime::lease::SourceReadLease::acquire(&case_id.0, &source_id.0);
    let original = registry.begin_session(&case_id, &source_id).unwrap();
    registry.refresh_source(&case_id.0, &source_id.0).unwrap();
    read_lease.validate().unwrap();
    assert!(registry
        .insert_session(&original, routed_session(&case_id.0, &source_id.0, "file"))
        .is_err());
    assert_eq!(registry.stats().unwrap().session_count, 0);
    drop(original);
    let current = registry.begin_session(&case_id, &source_id).unwrap();
    let handle = registry
        .insert_session(&current, routed_session(&case_id.0, &source_id.0, "file"))
        .unwrap();
    assert!(registry.get_session(&case_id.0, &handle).is_ok());
    read_lease.validate().unwrap();
}

#[test]
fn retired_scope_waits_for_in_flight_reads_and_blocks_new_sessions() {
    let registry = std::sync::Arc::new(PreviewRuntimeRegistry::default());
    let handle = insert_routed_session(&registry, "case-a", "source-a", "file-a");
    let lease = registry.get_session("case-a", &handle).unwrap();
    let retiring_registry = registry.clone();
    let retire = thread::spawn(move || {
        retiring_registry
            .retire_source_and_drain("case-a", "source-a", Duration::from_secs(1))
            .unwrap()
    });

    thread::sleep(Duration::from_millis(20));
    assert!(!retire.is_finished());
    drop(lease);
    assert!(retire.join().unwrap());
    assert!(registry
        .begin_session(
            &CaseId("case-a".to_string()),
            &DataSourceId("source-a".to_string()),
        )
        .is_err());
}

#[test]
fn retired_scope_waits_for_an_in_flight_session_open() {
    let registry = std::sync::Arc::new(PreviewRuntimeRegistry::default());
    let token = registry
        .begin_session(
            &CaseId("case-a".to_string()),
            &DataSourceId("source-a".to_string()),
        )
        .unwrap();
    let retiring_registry = registry.clone();
    let retire = thread::spawn(move || {
        retiring_registry
            .retire_source_and_drain("case-a", "source-a", Duration::from_secs(1))
            .unwrap()
    });

    thread::sleep(Duration::from_millis(20));
    assert!(!retire.is_finished());
    drop(token);
    assert!(retire.join().unwrap());
}
