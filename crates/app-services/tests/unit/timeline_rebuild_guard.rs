use super::*;

#[test]
fn rebuild_second_concurrent_call_is_rejected_in_flight() {
    let temporary = tempfile::tempdir().unwrap();
    let case = crate::cases::create_case(temporary.path(), "single flight", None).unwrap();
    let runtime = timeline_runtime();
    let _guard = runtime
        .active_rebuilds
        .acquire(&case.meta.id, Some(&DataSourceId("building".to_owned())))
        .unwrap();
    let result = rebuild_timeline(&runtime, &case.meta.id, &case.case_root, Some("building"));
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
    let tracker = Arc::new(TimelineRebuildTracker::default());
    let case = domain::CaseId("guard-overlap".into());
    let source = DataSourceId("guard-source".into());
    let whole_case = tracker.acquire(&case, None).unwrap();
    assert!(tracker.acquire(&case, Some(&source)).is_err());
    drop(whole_case);
    let single_source = tracker.acquire(&case, Some(&source)).unwrap();
    assert!(tracker.acquire(&case, None).is_err());
    drop(single_source);
}

#[test]
fn independent_runtimes_do_not_share_rebuild_guards() {
    let first = Arc::new(TimelineRebuildTracker::default());
    let second = Arc::new(TimelineRebuildTracker::default());
    let case = domain::CaseId("isolated-case".into());
    let source = DataSourceId("isolated-source".into());
    let _first_guard = first.acquire(&case, Some(&source)).unwrap();
    let _second_guard = second.acquire(&case, Some(&source)).unwrap();
}

fn timeline_runtime() -> crate::import::PostImportRuntime {
    crate::import::PostImportRuntime::new(
        std::sync::Arc::new(source_kernel::task_runtime::TaskManager::new()),
        std::sync::Arc::new(crate::import::StructureRunCapabilityPort::ordinary()),
        None,
    )
}
