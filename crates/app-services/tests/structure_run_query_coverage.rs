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
use persistence_sqlite::{
    open_existing_case_read_only,
    repositories::{case_repo::CaseRepo, structure_run_repo::StructureRunRepo},
};
use source_kernel::active_case::ActiveCase;
use structure_runtime::{
    structure_run_query_service::StructureRunQueryService,
    structure_run_service::{execute_structure_run, submit_structure_run, StructureRunExecution},
};
use transport::dto::{
    StructureCoverageDetailsDto, StructureRunPageRequestDto, StructureTargetPageDto,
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

fn query(fixture: &Fixture, owner: &RunOwner) -> StructureTargetPageDto {
    let active = active_case(fixture);
    let result = StructureRunQueryService::new()
        .list_targets(
            &active,
            &StructureRunPageRequestDto {
                run_id: owner.key.run_id.clone(),
                cursor: None,
                limit: 32,
                page_bytes: 1024 * 1024,
            },
        )
        .unwrap();
    result.validate().unwrap();
    let wire = serde_json::to_string(&result).unwrap();
    assert_eq!(
        serde_json::from_str::<StructureTargetPageDto>(&wire).unwrap(),
        result
    );
    result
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
        .find(|target| {
            matches!(
                target.coverage_summary.coverage,
                StructureCoverageDetailsDto::Bytes { .. }
            )
        })
        .unwrap();
    let saved = StructureRunRepo::new(&fixture.connection)
        .get_target(&owner.key, &owner.attempt_id, &target.target_id)
        .unwrap()
        .unwrap();
    assert_eq!(target.result_json, serde_json::to_string(&saved).unwrap());
    assert_eq!(
        target.coverage_json,
        serde_json::to_string(&saved.coverage).unwrap()
    );
    assert!(!saved.evidence_ids.is_empty());
    assert_eq!(saved.status, TargetStatus::Verified);
    let summary = serde_json::to_value(&target.coverage_summary).unwrap();
    assert_eq!(summary["complete"], true);
    assert_eq!(summary["hasProvenPortion"], true);
    for field in ["targetSize", "requestedBytes", "verifiedBytes"] {
        assert_eq!(summary["coverage"][field], INPUT.len().to_string());
    }
    for field in ["nativeHoleBytes", "unknownBytes", "unreadableBytes"] {
        assert_eq!(summary["coverage"][field], "0");
    }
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
        assert_eq!(target.target_id, original.target_id);
        assert_eq!(target.result_json, serde_json::to_string(original).unwrap());
        assert_eq!(
            target.coverage_json,
            serde_json::to_string(&original.coverage).unwrap()
        );
        assert!(!target.coverage_summary.complete);
        assert!(!target.coverage_summary.has_proven_portion);
        assert!(target.lineage_subjects.is_empty());
        assert!(target.source_lineage_subjects.is_empty());
    }
    let wire = serde_json::to_value(&page).unwrap();
    assert_eq!(
        wire["entries"][0]["coverageSummary"]["coverage"]["targetSize"],
        u64::MAX.to_string()
    );
    assert_eq!(
        wire["entries"][0]["coverageSummary"]["coverage"]["unknownBytes"],
        values::LARGE.to_string()
    );
    assert_eq!(
        wire["entries"][3]["coverageSummary"]["coverage"]["unknown"][0]["lastInclusive"],
        u64::MAX.to_string()
    );
    assert_eq!(
        wire["entries"][5]["coverageSummary"]["coverage"]["selector"]["range"]["start"],
        values::LARGE.to_string()
    );
    for target in &page.entries[1..5] {
        let summary = serde_json::to_value(&target.coverage_summary).unwrap();
        assert_eq!(
            summary["coverage"]["context"]["version"]["nativeValue"],
            values::NATIVE_VALUE
        );
    }
    let namespace = &wire["entries"][1]["coverageSummary"]["coverage"];
    assert_eq!(namespace["verifiedObjects"], "0");
    assert_eq!(namespace["verifiedPages"], "0");
    assert_eq!(namespace["observedPages"], "0");
    assert_eq!(namespace["verifiedEof"], false);
    assert!(namespace.get("eofWitnessSha256").is_none());
    let keys = &wire["entries"][2]["coverageSummary"]["coverage"];
    assert_eq!(keys["unknown"][0]["lower"]["kind"], "unbounded_start");
    assert_eq!(keys["unknown"][0]["upper"]["kind"], "unbounded_end");
    assert!(keys.get("verifiedObjects").is_none());
    let runtime = &wire["entries"][4]["coverageSummary"]["coverage"];
    assert_eq!(runtime["requestedComponents"], "4");
    assert_eq!(runtime["capturedComponents"], "0");
    assert_eq!(runtime["unknownComponents"], "4");
    verify_pages(&fixture, &owner, &page);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Running
    );
}

fn verify_pages(fixture: &Fixture, owner: &RunOwner, complete: &StructureTargetPageDto) {
    let active = active_case(fixture);
    let service = StructureRunQueryService::new();
    let mut request = StructureRunPageRequestDto {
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
        let page = service.list_targets(&active, &request).unwrap();
        page.validate().unwrap();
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
