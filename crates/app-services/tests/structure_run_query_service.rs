#[path = "support/structure_run_query_fixture.rs"]
mod fixture;

use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity_digest, ActivityState, ResourceKind, RunState, TargetFailure, TargetStatus,
};
use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
use structure_runtime::structure_run_query_service as service;
use transport::{
    dto::{
        StructureActivityStateDto, StructureRunEventPayloadDto, StructureRunRequestDto,
        StructureRunStateDto,
    },
    ServiceErrorCategory,
};

use fixture::{request, Fixture, LARGE_START, PRIVATE_LOCATOR, PRIVATE_PASSWORD};
use service::{StructureRunQueryError as Error, StructureRunQueryService};

#[test]
fn actual_migrated_run_summary_is_scoped_readonly_and_excludes_private_submission() {
    let fixture = Fixture::new();
    fixture.add_target("target");
    fixture.add_activity("view", BTreeSet::new());
    let active = fixture.readonly("case-a");
    let service = StructureRunQueryService::new();
    let before = fixture::total_changes(&active.connection().unwrap());
    let summary = service
        .get_run(
            &active,
            &StructureRunRequestDto {
                run_id: "run-a".into(),
            },
        )
        .unwrap();
    assert_eq!(summary.state, StructureRunStateDto::Running);
    assert_eq!(summary.attempt_number, 1);
    assert_eq!(summary.target_count, "1");
    assert_eq!(summary.activity_count, "1");
    assert_eq!(summary.event_sequence, "4");
    assert_eq!(summary.attempt_id, fixture.owner.attempt_id);
    assert!(summary.plan_json.is_none());
    assert!(summary.result_json.is_none());
    assert!(summary.coverage_json.is_none());
    let wire = serde_json::to_string(&summary).unwrap();
    assert!(!wire.contains(PRIVATE_PASSWORD));
    assert!(!wire.contains("private-evidence"));
    assert_eq!(
        fixture::total_changes(&active.connection().unwrap()),
        before
    );
    summary.validate().unwrap();
}

#[test]
fn keyset_target_pages_keep_original_high_water_and_exact_unsigned_json() {
    let fixture = Fixture::new();
    for id in ["target-z", "target-a", "target-m"] {
        fixture.add_target(id);
    }
    let service = StructureRunQueryService::new();
    let mut query = request(1);
    let first = service.list_targets(&fixture.active, &query).unwrap();
    assert_eq!(first.entries[0].target_id, "target-z");
    let coverage: serde_json::Value =
        serde_json::from_str(&first.entries[0].coverage_json).unwrap();
    assert_eq!(coverage["coverage"]["targetSize"].as_u64(), Some(u64::MAX));
    assert_eq!(
        coverage["coverage"]["requested"][0]["start"].as_u64(),
        Some(LARGE_START)
    );
    assert!(first.entries[0]
        .result_json
        .contains("18446744073709551615"));
    let high_water = first.event_sequence.clone();
    let version = first.query_version.clone();
    query.cursor = first.next_cursor;
    fixture.add_target("appended");
    let mut ids = vec!["target-z".to_owned()];
    for _ in 0..4 {
        let page = service.list_targets(&fixture.active, &query).unwrap();
        assert_eq!(page.event_sequence, high_water);
        assert_eq!(page.query_version, version);
        page.validate().unwrap();
        ids.extend(page.entries.into_iter().map(|entry| entry.target_id));
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert_eq!(ids, ["target-z", "target-a", "target-m"]);
    assert!(query.cursor.is_none());
    let current = service
        .get_run(
            &fixture.active,
            &StructureRunRequestDto {
                run_id: "run-a".into(),
            },
        )
        .unwrap();
    assert_eq!(current.target_count, "4");
}

#[test]
fn opaque_cursors_reject_mutation_parameter_changes_cross_query_case_and_run() {
    let fixture = Fixture::new();
    fixture.add_target("a");
    fixture.add_target("b");
    fixture.db(|conn| {
        fixture::create_run(conn, "case-a", "run-b");
        fixture::create_run(conn, "case-b", "run-a");
    });
    let service = StructureRunQueryService::new();
    let mut query = request(1);
    query.cursor = service
        .list_targets(&fixture.active, &query)
        .unwrap()
        .next_cursor;
    let token = query.cursor.clone().unwrap();
    assert!(!token.contains("case-a"));
    assert!(!token.contains("run-a"));
    assert!(matches!(
        service.list_activities(&fixture.active, &query),
        Err(Error::InvalidCursor)
    ));
    assert!(matches!(
        service.list_events(&fixture.active, &query),
        Err(Error::InvalidCursor)
    ));
    let mut changed = query.clone();
    changed.limit = 2;
    assert!(matches!(
        service.list_targets(&fixture.active, &changed),
        Err(Error::InvalidCursor)
    ));
    changed = query.clone();
    changed.page_bytes -= 1;
    assert!(matches!(
        service.list_targets(&fixture.active, &changed),
        Err(Error::InvalidCursor)
    ));
    changed = query.clone();
    changed.run_id = "run-b".into();
    assert!(matches!(
        service.list_targets(&fixture.active, &changed),
        Err(Error::InvalidCursor)
    ));
    assert!(matches!(
        service.list_targets(&fixture.readonly("case-b"), &query),
        Err(Error::InvalidCursor)
    ));
    let mut bytes = token.into_bytes();
    bytes[6] = if bytes[6] == b'a' { b'b' } else { b'a' };
    changed = query.clone();
    changed.cursor = Some(String::from_utf8(bytes).unwrap());
    assert!(matches!(
        service.list_targets(&fixture.active, &changed),
        Err(Error::InvalidCursor)
    ));
    assert!(matches!(
        StructureRunQueryService::new().list_targets(&fixture.active, &query),
        Err(Error::InvalidCursor)
    ));
}

#[test]
fn every_endpoint_rejects_a_foreign_run_and_errors_exclude_storage_locators() {
    let fixture = Fixture::new();
    fixture.db(|conn| {
        fixture::create_run(conn, "case-b", "foreign-run");
    });
    let service = StructureRunQueryService::new();
    let mut query = request(1);
    query.run_id = "foreign-run".into();
    let errors = [
        service
            .get_run(
                &fixture.active,
                &StructureRunRequestDto {
                    run_id: query.run_id.clone(),
                },
            )
            .unwrap_err(),
        service.list_targets(&fixture.active, &query).unwrap_err(),
        service
            .list_activities(&fixture.active, &query)
            .unwrap_err(),
        service.list_events(&fixture.active, &query).unwrap_err(),
    ];
    for error in errors {
        assert!(matches!(error, Error::Unavailable));
        assert_eq!(error.category().as_str(), "security");
        assert!(!error.to_string().contains("foreign-run"));
        assert!(!format!("{error:?}").contains(PRIVATE_LOCATOR));
        assert!(error.safe_details().is_none());
    }
}

#[test]
fn activities_restore_snapshot_state_dependencies_and_hide_adapter_and_checkpoint_payloads() {
    let fixture = Fixture::new();
    let parent = fixture.add_activity("parent", BTreeSet::new());
    let child = fixture.add_activity("child", BTreeSet::from([parent.clone()]));
    fixture.checkpoint(&child);
    let service = StructureRunQueryService::new();
    let mut query = request(1);
    let first = service.list_activities(&fixture.active, &query).unwrap();
    assert_eq!(first.entries[0].work_key, parent);
    query.cursor = first.next_cursor;
    fixture.activity_state(&child, ActivityState::Pending, ActivityState::Failed);
    let second = service.list_activities(&fixture.active, &query).unwrap();
    assert_eq!(second.query_version, first.query_version);
    assert_eq!(second.entries[0].work_key, child);
    assert_eq!(second.entries[0].state, StructureActivityStateDto::Pending);
    assert_eq!(second.entries[0].dependencies, [parent]);
    assert!(second.entries[0].output_receipt.is_none());
    assert!(second.entries[0].error_json.is_none());
    let plan = second.entries[0].plan_json.as_ref().unwrap();
    let plan: serde_json::Value = serde_json::from_str(plan).unwrap();
    assert_eq!(
        plan["requestedCoverage"]["coverage"]["targetSize"].as_u64(),
        Some(u64::MAX)
    );
    assert!(plan.get("parameters").is_none());
    let wire = serde_json::to_string(&second).unwrap();
    assert!(!wire.contains(PRIVATE_PASSWORD));
    assert!(!wire.contains("private-evidence"));
    assert!(!wire.contains("locator"));
    let current = service
        .list_activities(&fixture.active, &request(8))
        .unwrap();
    let child = current
        .entries
        .iter()
        .find(|entry| entry.work_key == child)
        .unwrap();
    assert_eq!(child.state, StructureActivityStateDto::Failed);
    assert_eq!(
        child.error_json.as_deref(),
        Some(r#"{"kind":"io_unavailable"}"#)
    );
}

#[test]
fn event_pages_follow_real_monotonic_sequence_and_exclude_new_events() {
    let fixture = Fixture::new();
    fixture.add_target("first");
    fixture.add_target("second");
    let service = StructureRunQueryService::new();
    let mut query = request(2);
    let first = service.list_events(&fixture.active, &query).unwrap();
    assert_eq!(first.entries[0].sequence, "1");
    assert!(matches!(
        first.entries[0].event,
        StructureRunEventPayloadDto::StateChanged {
            state: StructureRunStateDto::Queued
        }
    ));
    query.cursor = first.next_cursor;
    fixture.add_target("later");
    let second = service.list_events(&fixture.active, &query).unwrap();
    assert_eq!(second.query_version, first.query_version);
    assert_eq!(second.event_sequence, "4");
    assert_eq!(
        second
            .entries
            .iter()
            .map(|entry| entry.sequence.as_str())
            .collect::<Vec<_>>(),
        ["3", "4"]
    );
    assert!(second.next_cursor.is_none());
    second.entries[0]
        .validate_after(first.entries.last().unwrap())
        .unwrap();
    second.entries[1]
        .validate_after(&second.entries[0])
        .unwrap();
}

#[test]
fn cursor_expires_on_attempt_or_active_case_session_change() {
    let fixture = Fixture::new();
    fixture.add_target("first");
    fixture.add_target("second");
    let service = StructureRunQueryService::new();
    let mut query = request(1);
    query.cursor = service
        .list_targets(&fixture.active, &query)
        .unwrap()
        .next_cursor;
    assert!(matches!(
        service.list_targets(&fixture.readonly("case-a"), &query),
        Err(Error::SnapshotChanged)
    ));
    let next = fixture.retry();
    assert!(matches!(
        service.list_targets(&fixture.active, &query),
        Err(Error::SnapshotChanged)
    ));
    let summary = service
        .get_run(
            &fixture.active,
            &StructureRunRequestDto {
                run_id: "run-a".into(),
            },
        )
        .unwrap();
    assert_eq!(summary.attempt_id, next.attempt_id);
    assert_eq!(summary.attempt_number, 2);
    assert_eq!(summary.target_count, "0");
    let events = service.list_events(&fixture.active, &request(16)).unwrap();
    assert!(events
        .entries
        .iter()
        .any(|event| event.attempt_id == fixture.owner.attempt_id));
    assert!(events
        .entries
        .iter()
        .any(|event| event.attempt_id == next.attempt_id));
}

#[test]
fn escaped_wire_bytes_are_bounded_without_skipping_the_next_key() {
    let fixture = Fixture::new();
    let quoted = "quoted-\"\\-".repeat(40);
    fixture.add_target(&quoted);
    fixture.add_target("second");
    fixture.add_target("third");
    let service = StructureRunQueryService::new();
    let probe = service.list_targets(&fixture.active, &request(1)).unwrap();
    let budget = serde_json::to_vec(&probe).unwrap().len() as u32;
    let mut query = request(3);
    query.page_bytes = budget;
    let first = service.list_targets(&fixture.active, &query).unwrap();
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].target_id, quoted);
    assert!(serde_json::to_vec(&first).unwrap().len() <= budget as usize);
    query.cursor = first.next_cursor;
    let mut remaining = Vec::new();
    for _ in 0..3 {
        let next = service.list_targets(&fixture.active, &query).unwrap();
        assert!(serde_json::to_vec(&next).unwrap().len() <= budget as usize);
        remaining.extend(next.entries.into_iter().map(|entry| entry.target_id));
        query.cursor = next.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert_eq!(remaining, ["second", "third"]);
    assert!(query.cursor.is_none());
    query.cursor = None;
    query.page_bytes = 1;
    assert!(matches!(
        service.list_targets(&fixture.active, &query),
        Err(Error::PageBudget)
    ));
}

#[test]
fn pagination_validation_and_readonly_errors_are_typed_and_sanitized() {
    let fixture = Fixture::new();
    let service = StructureRunQueryService::new();
    let mut query = request(0);
    assert!(matches!(
        service.list_targets(&fixture.active, &query),
        Err(Error::InvalidRequest)
    ));
    query = request(513);
    assert!(matches!(
        service.list_activities(&fixture.active, &query),
        Err(Error::InvalidRequest)
    ));
    fixture.db(|conn| {
        conn.execute_batch("DROP TABLE structure_run_events")
            .unwrap()
    });
    let error = service
        .list_events(&fixture.active, &request(1))
        .unwrap_err();
    assert!(matches!(error, Error::Database(_)));
    assert!(!format!("{error:?}").contains("structure_run_events"));
    assert!(!error.to_string().contains(PRIVATE_PASSWORD));
}

#[test]
fn service_reuses_repo_high_water_without_writing_or_inventing_receipts() {
    let fixture = Fixture::new();
    let work = fixture.add_activity("only", BTreeSet::new());
    fixture.activity_state(&work, ActivityState::Pending, ActivityState::Ready);
    let before = fixture.db(fixture::total_changes);
    let service = StructureRunQueryService::new();
    let page = service
        .list_activities(&fixture.active, &request(8))
        .unwrap();
    fixture.db(|conn| {
        let actual = StructureRunRepo::new(conn)
            .list_activities(
                &fixture.owner.key,
                &fixture.owner.attempt_id,
                RunPageRequest::default(),
            )
            .unwrap();
        assert_eq!(page.event_sequence, actual.high_water.to_string());
        assert_eq!(page.entries[0].work_key, work);
        assert_eq!(page.entries[0].state, StructureActivityStateDto::Ready);
        assert!(page.entries[0].output_receipt.is_none());
        assert!(page.entries[0].result_json.is_none());
        assert_eq!(fixture::total_changes(conn), before);
        assert_eq!(
            StructureRunRepo::new(conn)
                .get(&fixture.owner.key)
                .unwrap()
                .unwrap()
                .state,
            RunState::Running
        );
    });
}

#[test]
fn typed_resource_failure_preserves_exact_u64_values_inside_result_json() {
    let fixture = Fixture::new();
    fixture.db(|conn| {
        let mut target = fixture::missing_target("resource-failure");
        target.status = TargetStatus::Failed;
        target.error = Some(TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required: u64::MAX,
            limit: u64::MAX - 1,
        });
        StructureRunRepo::new(conn)
            .record_target(&fixture.owner, &target)
            .unwrap();
    });
    let page = StructureRunQueryService::new()
        .list_targets(&fixture.active, &request(4))
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&page.entries[0].result_json).unwrap();
    assert_eq!(result["error"]["required"].as_u64(), Some(u64::MAX));
    assert_eq!(result["error"]["limit"].as_u64(), Some(u64::MAX - 1));
    page.validate().unwrap();
}

#[test]
fn invalid_adapter_definition_fails_at_the_projection_boundary_without_raw_json() {
    let fixture = Fixture::new();
    fixture.db(|conn| {
        let mut registration = fixture::activity(&fixture.owner, "corrupt", BTreeSet::new());
        registration.definition["stage"] = "unknown-stage".into();
        registration.activity.definition_sha256 =
            canonical_identity_digest("structure-activity-definition-v1", &registration.definition)
                .unwrap();
        StructureRunRepo::new(conn)
            .register_activities(&fixture.owner, &[registration])
            .unwrap();
    });
    let error = StructureRunQueryService::new()
        .list_activities(&fixture.active, &request(4))
        .unwrap_err();
    assert!(matches!(error, Error::InvalidStoredRecord));
    assert!(!format!("{error:?}").contains(PRIVATE_PASSWORD));
    assert!(!error.to_string().contains("unknown-stage"));
}
