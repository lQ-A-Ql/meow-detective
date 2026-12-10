#[path = "structure_run_query_coverage/diagnostics.rs"]
mod diagnostics;
#[path = "structure_run_query_coverage/lineage.rs"]
mod lineage;
#[path = "structure_run_query_coverage/namespace.rs"]
mod namespace;
#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod runtime_fixture;
#[path = "../../structure-runtime/tests/support/structure_coverage_values.rs"]
mod values;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::{
    CapabilityKind, EvidenceRequirement, RunOwner, RunState, StructureSubmission, TargetCoverage,
    TargetFailure, TargetResult, TargetStatus,
};
use domain::structure_query::{RunPage, RunPageRequest, StructureTarget};
use persistence_sqlite::{
    open_existing_case_read_only,
    repositories::{case_repo::CaseRepo, structure_run_repo::StructureRunRepo},
};
use source_kernel::active_case::ActiveCase;
use structure_runtime::{
    structure_run_query_service::StructureRunQueryService,
    structure_run_service::{execute_structure_run, submit_structure_run, StructureRunExecution},
};

use runtime_fixture::Fixture;

const INPUT: &[u8] = b"actual RAW input for coverage query and verified-byte receipt";

fn submit(fixture: &Fixture, key: &str) -> RunOwner {
    let capture = fixture.source(key, INPUT);
    let submission = StructureSubmission::from_registered(&fixture.request(vec![capture])).unwrap();
    submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        key,
        None,
    )
    .unwrap()
    .run
    .registration
    .owner
}

fn active_case(fixture: &Fixture) -> ActiveCase {
    let meta = CaseRepo::new(&fixture.connection)
        .find_by_id(&fixture.case_id)
        .unwrap()
        .unwrap();
    ActiveCase::new(
        meta,
        fixture.root.path().to_owned(),
        open_existing_case_read_only(&fixture.root.path().join("app.db")).unwrap(),
    )
}

fn query(fixture: &Fixture, owner: &RunOwner) -> RunPage<StructureTarget> {
    let active = active_case(fixture);
    StructureRunQueryService::new()
        .list_targets(
            &active,
            &RunPageRequest {
                case_id: owner.key.case_id.clone(),
                run_id: owner.key.run_id.clone(),
                cursor: None,
                limit: 32,
                page_bytes: 1024 * 1024,
            },
            transport::structure_runs::target_sizing(),
        )
        .unwrap()
}

#[test]
fn actual_raw_execution_queries_its_verified_bytes_and_original_saved_result() {
    let fixture = Fixture::new();
    let owner = submit(&fixture, "actual-coverage-query");
    let cancel = Arc::new(AtomicBool::new(false));
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let page = query(&fixture, &owner);
    let target = page
        .entries
        .iter()
        .find(|target| matches!(target.result.coverage, TargetCoverage::Bytes(_)))
        .unwrap();
    let saved = StructureRunRepo::new(&fixture.connection)
        .get_target(&owner.key, &owner.attempt_id, &target.result.target_id)
        .unwrap()
        .unwrap();
    assert_eq!(target.result, saved);
    assert!(!saved.evidence_ids.is_empty());
    assert_eq!(saved.status, TargetStatus::Verified);
    assert!(target.result.coverage.is_complete().unwrap());
    assert!(target.result.coverage.has_proven_portion().unwrap());
    let TargetCoverage::Bytes(coverage) = &target.result.coverage else {
        unreachable!()
    };
    assert_eq!(coverage.target_size, INPUT.len() as u64);
    assert_eq!(coverage.verified_bytes().unwrap(), INPUT.len() as u64);
    assert_eq!(coverage.native_hole_bytes().unwrap(), 0);
    assert!(coverage.unknown.is_empty() && coverage.unreadable.is_empty());
}

#[test]
fn sqlite_query_projects_every_incomplete_space_without_creating_success_or_evidence() {
    let fixture = Fixture::new();
    let owner = submit(&fixture, "incomplete-coverage-query");
    let repository = StructureRunRepo::new(&fixture.connection);
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let mut originals = Vec::new();
    for (index, coverage) in values::examples().into_iter().enumerate() {
        let capability = match &coverage {
            TargetCoverage::Bytes(_) | TargetCoverage::Unresolved(_) => CapabilityKind::BlockRange,
            TargetCoverage::Namespace(_) => CapabilityKind::Namespace,
            TargetCoverage::Keys(_) => CapabilityKind::KeyRange,
            TargetCoverage::Events(_) => CapabilityKind::EventRange,
            TargetCoverage::Runtime(_) => CapabilityKind::RuntimeState,
        };
        let coverage = unproven(coverage);
        let target_id = match &coverage {
            TargetCoverage::Unresolved(selector) => selector.identity().unwrap(),
            _ => format!("incomplete-coverage-{index}"),
        };
        let result = TargetResult {
            target_id,
            status: TargetStatus::NeedsEvidence,
            required_capabilities: BTreeSet::from([capability]),
            coverage,
            evidence_ids: BTreeSet::new(),
            error: Some(TargetFailure::MissingEvidence {
                requirement: EvidenceRequirement::ReferencedContent,
            }),
        };
        result.validate().unwrap();
        repository.record_target(&owner, &result).unwrap();
        originals.push(result);
    }
    let page = query(&fixture, &owner);
    assert_eq!(page.entries.len(), 6);
    for (target, original) in page.entries.iter().zip(&originals) {
        assert_eq!(target.result, *original);
        assert!(!target.result.coverage.is_complete().unwrap());
        assert!(!target.result.coverage.has_proven_portion().unwrap());
        assert!(target.lineage_subjects.is_empty());
        assert!(target.source_lineage_subjects.is_empty());
    }
    let TargetCoverage::Bytes(bytes) = &page.entries[0].result.coverage else {
        unreachable!()
    };
    assert_eq!(bytes.target_size, u64::MAX);
    assert_eq!(
        bytes
            .unknown
            .iter()
            .map(|range| range.length())
            .sum::<u64>(),
        values::LARGE
    );
    let TargetCoverage::Events(events) = &page.entries[3].result.coverage else {
        unreachable!()
    };
    assert_eq!(events.unknown[0].last_inclusive, u64::MAX);
    let TargetCoverage::Namespace(namespace) = &page.entries[1].result.coverage else {
        unreachable!()
    };
    assert_eq!(namespace.verified_objects().unwrap(), 0);
    assert!(namespace.pages.is_empty());
    assert!(namespace
        .manifest
        .as_ref()
        .is_none_or(|manifest| manifest.eof_witness_sha256.is_none()));
    let TargetCoverage::Runtime(runtime) = &page.entries[4].result.coverage else {
        unreachable!()
    };
    assert_eq!(
        (
            runtime.requested.len(),
            runtime.captured.len(),
            runtime.unknown.len()
        ),
        (4, 0, 4)
    );
    verify_pages(&fixture, &owner, &page);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Running
    );
}

fn verify_pages(fixture: &Fixture, owner: &RunOwner, complete: &RunPage<StructureTarget>) {
    let active = active_case(fixture);
    let service = StructureRunQueryService::new();
    let mut request = RunPageRequest {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        cursor: None,
        limit: 2,
        page_bytes: 1024 * 1024,
    };
    let before: u64 = active
        .connection()
        .unwrap()
        .query_row("SELECT total_changes()", [], |row| row.get(0))
        .unwrap();
    let mut entries = Vec::new();
    for _ in 0..3 {
        let page = service
            .list_targets(
                &active,
                &request,
                transport::structure_runs::target_sizing(),
            )
            .unwrap();
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.event_sequence, complete.event_sequence);
        entries.extend(page.entries);
        request.cursor = page.next_cursor;
    }
    assert!(request.cursor.is_none());
    assert_eq!(entries, complete.entries);
    let after: u64 = active
        .connection()
        .unwrap()
        .query_row("SELECT total_changes()", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after, before);
}

fn unproven(mut coverage: TargetCoverage) -> TargetCoverage {
    match &mut coverage {
        TargetCoverage::Bytes(value) => {
            value.verified.clear();
            value.native_holes.clear();
            value.unknown = value.requested.clone();
            value.unreadable.clear();
        }
        TargetCoverage::Namespace(value) => value.pages.clear(),
        TargetCoverage::Keys(value) => {
            value.verified.clear();
            value.tombstones.clear();
            value.unknown = value.requested.clone();
            value.unreadable.clear();
        }
        TargetCoverage::Events(value) => {
            value.verified.clear();
            value.native_gaps.clear();
            value.unknown = value.requested.clone();
            value.unreadable.clear();
        }
        TargetCoverage::Runtime(value) => {
            value.captured.clear();
            value.not_captured.clear();
            value.unavailable.clear();
            value.unknown = value.requested.clone();
        }
        TargetCoverage::Unresolved(_) => {}
    }
    coverage
}
