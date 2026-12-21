use super::*;

#[test]
fn rebuild_second_concurrent_call_is_rejected_in_flight() {
    let temporary = tempfile::tempdir().unwrap();
    let case = crate::cases::create_case(temporary.path(), "single flight", None).unwrap();
    let _guard =
        acquire_rebuild_guard(&case.meta.id, Some(&DataSourceId("building".to_owned()))).unwrap();
    let result = rebuild_timeline(
        &timeline_runtime(),
        &case.meta.id,
        &case.case_root,
        Some("building"),
    );
    let Err(PostImportError::Timeline(TimelineServiceError::RebuildInProgress { source_id })) =
        result
    else {
        panic!("expected RebuildInProgress while the guard is held");
    };
    assert_eq!(source_id.as_deref(), Some("building"));
    drop(_guard);
}

#[test]
fn case_wide_and_single_source_rebuild_guards_conflict_in_both_directions() {
    let case = domain::CaseId("guard-overlap".into());
    let source = DataSourceId("guard-source".into());
    let whole_case = acquire_rebuild_guard(&case, None).unwrap();
    assert!(acquire_rebuild_guard(&case, Some(&source)).is_err());
    drop(whole_case);
    let single_source = acquire_rebuild_guard(&case, Some(&source)).unwrap();
    assert!(acquire_rebuild_guard(&case, None).is_err());
    drop(single_source);
}

fn timeline_runtime() -> crate::import::PostImportRuntime {
    crate::import::PostImportRuntime {
        tasks: std::sync::Arc::new(source_kernel::task_runtime::TaskManager::new()),
        capabilities: std::sync::Arc::new(crate::import::StructureRunCapabilityPort::ordinary()),
        events: None,
    }
}
