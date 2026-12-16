#[path = "support/structure_run_query_fixture.rs"]
mod fixture;

#[path = "structure_run_query_service/protobuf.rs"]
mod protobuf;

use domain::error::ServiceErrorCategory;
use domain::{
    structure::{
        canonical_identity_digest, ActivityState, ResourceKind, RunState, TargetCoverage,
        TargetFailure, TargetStatus,
    },
    structure_query::{ActivityPlan, RunEventPayload, RunRequest},
};
use fixture::{request, Fixture, LARGE_START, PRIVATE_LOCATOR, PRIVATE_PASSWORD};
use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
use std::collections::BTreeSet;
use structure_runtime::structure_run_query_service::{
    StructureRunQueryError as Error, StructureRunQueryService,
};
use transport::structure_runs as codec;

fn run_request() -> RunRequest {
    RunRequest {
        case_id: "case-a".into(),
        run_id: "run-a".into(),
    }
}

fn no_private_bytes(bytes: &[u8]) {
    for forbidden in [PRIVATE_PASSWORD, "private-evidence", "locator"] {
        assert!(!bytes
            .windows(forbidden.len())
            .any(|window| window == forbidden.as_bytes()));
    }
}

#[test]
fn actual_migrated_run_summary_is_scoped_readonly_and_excludes_private_submission() {
    let fixture = Fixture::new();
    fixture.add_target("target");
    fixture.add_activity("view", BTreeSet::new());
    let active = fixture.readonly("case-a");
    let before = fixture::total_changes(&*active.write_session().unwrap());
    let summary = StructureRunQueryService::new()
        .get_run(&active, &run_request())
        .unwrap();
    assert_eq!(summary.reference.state, RunState::Running);
    assert_eq!(summary.reference.attempt_id, fixture.owner.attempt_id);
    assert_eq!(
        (
            summary.attempt_number,
            summary.target_count,
            summary.activity_count,
            summary.event_sequence
        ),
        (1, 1, 1, 4)
    );
    assert!(summary.plan.is_none());
    no_private_bytes(&codec::summary_response(Ok(summary)));
    assert_eq!(
        fixture::total_changes(&*active.write_session().unwrap()),
        before
    );
}

#[test]
fn keyset_target_pages_keep_original_high_water_and_exact_unsigned_values() {
    let fixture = Fixture::new();
    for id in ["target-z", "target-a", "target-m"] {
        fixture.add_target(id);
    }
    let service = StructureRunQueryService::new();
    let mut query = request(1);
    let first = service
        .list_targets(&fixture.active, &query, codec::target_sizing())
        .unwrap();
    assert_eq!(first.entries[0].result.target_id, "target-z");
    let TargetCoverage::Bytes(coverage) = &first.entries[0].result.coverage else {
        unreachable!()
    };
    assert_eq!(coverage.target_size, u64::MAX);
    assert_eq!(coverage.requested[0].start(), LARGE_START);
    let high_water = first.event_sequence;
    let version = first.query_version;
    query.cursor = first.next_cursor;
    fixture.add_target("appended");
    let mut ids = vec!["target-z".to_owned()];
    while query.cursor.is_some() {
        let page = service
            .list_targets(&fixture.active, &query, codec::target_sizing())
            .unwrap();
        assert_eq!(page.event_sequence, high_water);
        assert_eq!(page.query_version, version);
        ids.extend(page.entries.into_iter().map(|entry| entry.result.target_id));
        query.cursor = page.next_cursor;
    }
    assert_eq!(ids, ["target-z", "target-a", "target-m"]);
    assert_eq!(
        service
            .get_run(&fixture.active, &run_request())
            .unwrap()
            .target_count,
        4
    );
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
        .list_targets(&fixture.active, &query, codec::target_sizing())
        .unwrap()
        .next_cursor;
    let token = query.cursor.clone().unwrap();
    assert!(!token.contains("case-a") && !token.contains("run-a"));
    assert!(matches!(
        service.list_activities(&fixture.active, &query, codec::activity_sizing()),
        Err(Error::InvalidCursor)
    ));
    assert!(matches!(
        service.list_events(&fixture.active, &query, codec::event_sizing()),
        Err(Error::InvalidCursor)
    ));
    let mut changed = query.clone();
    changed.limit = 2;
    assert!(matches!(
        service.list_targets(&fixture.active, &changed, codec::target_sizing()),
        Err(Error::InvalidCursor)
    ));
    changed = query.clone();
    changed.page_bytes -= 1;
    assert!(matches!(
        service.list_targets(&fixture.active, &changed, codec::target_sizing()),
        Err(Error::InvalidCursor)
    ));
    changed = query.clone();
    changed.run_id = "run-b".into();
    assert!(matches!(
        service.list_targets(&fixture.active, &changed, codec::target_sizing()),
        Err(Error::InvalidCursor)
    ));
    changed = query.clone();
    changed.case_id = "case-b".into();
    assert!(matches!(
        service.list_targets(
            &fixture.readonly("case-b"),
            &changed,
            codec::target_sizing()
        ),
        Err(Error::InvalidCursor)
    ));
    let mut bytes = token.into_bytes();
    bytes[6] = if bytes[6] == b'a' { b'b' } else { b'a' };
    changed = query.clone();
    changed.cursor = Some(String::from_utf8(bytes).unwrap());
    assert!(matches!(
        service.list_targets(&fixture.active, &changed, codec::target_sizing()),
        Err(Error::InvalidCursor)
    ));
    assert!(matches!(
        StructureRunQueryService::new().list_targets(
            &fixture.active,
            &query,
            codec::target_sizing()
        ),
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
                &RunRequest {
                    run_id: query.run_id.clone(),
                    ..run_request()
                },
            )
            .unwrap_err(),
        service
            .list_targets(&fixture.active, &query, codec::target_sizing())
            .unwrap_err(),
        service
            .list_activities(&fixture.active, &query, codec::activity_sizing())
            .unwrap_err(),
        service
            .list_events(&fixture.active, &query, codec::event_sizing())
            .unwrap_err(),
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
    let first = service
        .list_activities(&fixture.active, &query, codec::activity_sizing())
        .unwrap();
    assert_eq!(first.entries[0].work_key, parent);
    query.cursor = first.next_cursor;
    fixture.activity_state(&child, ActivityState::Pending, ActivityState::Failed);
    let second = service
        .list_activities(&fixture.active, &query, codec::activity_sizing())
        .unwrap();
    assert_eq!(second.query_version, first.query_version);
    assert_eq!(second.entries[0].work_key, child);
    assert_eq!(second.entries[0].state, ActivityState::Pending);
    assert_eq!(second.entries[0].dependencies, [parent]);
    assert!(second.entries[0].output_receipt.is_none() && second.entries[0].error.is_none());
    let ActivityPlan::Standard(plan) = &second.entries[0].plan else {
        unreachable!()
    };
    let Some(TargetCoverage::Bytes(coverage)) = &plan.requested_coverage else {
        unreachable!()
    };
    assert_eq!(coverage.target_size, u64::MAX);
    no_private_bytes(&codec::activities_response(Ok(second)));
    let current = service
        .list_activities(&fixture.active, &request(8), codec::activity_sizing())
        .unwrap();
    let child = current
        .entries
        .iter()
        .find(|entry| entry.work_key == child)
        .unwrap();
    assert_eq!(child.state, ActivityState::Failed);
    assert_eq!(child.error, Some(TargetFailure::IoUnavailable));
}

#[test]
fn event_pages_follow_real_monotonic_sequence_and_exclude_new_events() {
    let fixture = Fixture::new();
    fixture.add_target("first");
    fixture.add_target("second");
    let service = StructureRunQueryService::new();
    let mut query = request(2);
    let first = service
        .list_events(&fixture.active, &query, codec::event_sizing())
        .unwrap();
    assert_eq!(first.entries[0].sequence, 1);
    assert!(matches!(
        first.entries[0].event,
        RunEventPayload::StateChanged {
            state: RunState::Queued
        }
    ));
    query.cursor = first.next_cursor;
    fixture.add_target("later");
    let second = service
        .list_events(&fixture.active, &query, codec::event_sizing())
        .unwrap();
    assert_eq!(second.query_version, first.query_version);
    assert_eq!(second.event_sequence, 4);
    assert_eq!(
        second
            .entries
            .iter()
            .map(|entry| entry.sequence)
            .collect::<Vec<_>>(),
        [3, 4]
    );
    assert!(second.next_cursor.is_none());
    assert!(first.entries.last().unwrap().sequence < second.entries[0].sequence);
    assert!(second.entries[0].sequence < second.entries[1].sequence);
}

#[test]
fn cursor_expires_on_attempt_or_active_case_session_change() {
    let fixture = Fixture::new();
    fixture.add_target("first");
    fixture.add_target("second");
    let service = StructureRunQueryService::new();
    let mut query = request(1);
    query.cursor = service
        .list_targets(&fixture.active, &query, codec::target_sizing())
        .unwrap()
        .next_cursor;
    assert!(matches!(
        service.list_targets(&fixture.readonly("case-a"), &query, codec::target_sizing()),
        Err(Error::SnapshotChanged)
    ));
    let next = fixture.retry();
    assert!(matches!(
        service.list_targets(&fixture.active, &query, codec::target_sizing()),
        Err(Error::SnapshotChanged)
    ));
    let summary = service.get_run(&fixture.active, &run_request()).unwrap();
    assert_eq!(summary.reference.attempt_id, next.attempt_id);
    assert_eq!(summary.attempt_number, 2);
    assert_eq!(summary.target_count, 0);
    let events = service
        .list_events(&fixture.active, &request(16), codec::event_sizing())
        .unwrap();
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
fn binary_bytes_are_bounded_without_skipping_the_next_key() {
    let fixture = Fixture::new();
    let quoted = "quoted-\"\\-".repeat(40);
    for id in [&quoted, "second", "third"] {
        fixture.add_target(id);
    }
    let service = StructureRunQueryService::new();
    let probe = service
        .list_targets(&fixture.active, &request(1), codec::target_sizing())
        .unwrap();
    let budget = codec::targets_response(Ok(probe)).len() as u32;
    let mut query = request(3);
    query.page_bytes = budget;
    let first = service
        .list_targets(&fixture.active, &query, codec::target_sizing())
        .unwrap();
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].result.target_id, quoted);
    query.cursor = first.next_cursor.clone();
    assert!(codec::targets_response(Ok(first)).len() <= budget as usize);
    let mut remaining = Vec::new();
    while query.cursor.is_some() {
        let next = service
            .list_targets(&fixture.active, &query, codec::target_sizing())
            .unwrap();
        remaining.extend(
            next.entries
                .iter()
                .map(|entry| entry.result.target_id.clone()),
        );
        query.cursor = next.next_cursor.clone();
        assert!(codec::targets_response(Ok(next)).len() <= budget as usize);
    }
    assert_eq!(remaining, ["second", "third"]);
    query.page_bytes = 1;
    assert!(matches!(
        service.list_targets(&fixture.active, &query, codec::target_sizing()),
        Err(Error::PageBudget)
    ));
}

#[test]
fn pagination_validation_and_readonly_errors_are_typed_and_sanitized() {
    let fixture = Fixture::new();
    let service = StructureRunQueryService::new();
    assert!(matches!(
        service.list_targets(&fixture.active, &request(0), codec::target_sizing()),
        Err(Error::InvalidRequest)
    ));
    assert!(matches!(
        service.list_activities(&fixture.active, &request(513), codec::activity_sizing()),
        Err(Error::InvalidRequest)
    ));
    fixture.db(|conn| {
        persistence_sqlite::test_fixtures::app_services::structure::query::remove_run_event_storage(
            conn,
        )
        .unwrap()
    });
    let error = service
        .list_events(&fixture.active, &request(1), codec::event_sizing())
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
    let page = StructureRunQueryService::new()
        .list_activities(&fixture.active, &request(8), codec::activity_sizing())
        .unwrap();
    fixture.db(|conn| {
        let actual = StructureRunRepo::new(conn)
            .list_activities(
                &fixture.owner.key,
                &fixture.owner.attempt_id,
                RunPageRequest::default(),
            )
            .unwrap();
        assert_eq!(page.event_sequence, actual.high_water);
        assert_eq!(page.entries[0].work_key, work);
        assert_eq!(page.entries[0].state, ActivityState::Ready);
        assert!(page.entries[0].output_receipt.is_none() && page.entries[0].result.is_none());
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
fn typed_resource_failure_preserves_exact_u64_values() {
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
        .list_targets(&fixture.active, &request(4), codec::target_sizing())
        .unwrap();
    assert_eq!(
        page.entries[0].result.error,
        Some(TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required: u64::MAX,
            limit: u64::MAX - 1
        })
    );
}

#[test]
fn invalid_adapter_definition_fails_at_the_projection_boundary() {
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
        .list_activities(&fixture.active, &request(4), codec::activity_sizing())
        .unwrap_err();
    assert!(matches!(error, Error::InvalidStoredRecord));
    assert!(!format!("{error:?}").contains(PRIVATE_PASSWORD));
    assert!(!error.to_string().contains("unknown-stage"));
}
