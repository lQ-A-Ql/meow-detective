use crate::{catalog_fixture as fixture, lineage_query};

#[path = "../support/timeline_publication_observation.rs"]
mod publication_observation;

use std::sync::Arc;

use domain::evidence_lineage::{EvidenceKind, EvidenceRef, LineageDirection, ReceiptRef};
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::AdjacencyQuery;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::LineagePageRequest;
use structure_runtime::structure_runtime::published_source_seed;
use structure_runtime::structure_runtime::register_published_catalog;
use structure_runtime::structure_runtime::register_selected_native_processing;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::NativeProcessingSelection;
use structure_runtime::structure_runtime::RuntimeStart;

#[test]
fn actual_timeline_events_keep_unique_file_parents_and_exact_record_set_receipts() {
    verify_timeline_parents(2);
}

#[test]
fn single_cpu_timeline_preparation_preserves_parent_receipts_and_releases_workspaces() {
    verify_timeline_parents(1);
}

fn verify_timeline_parents(cpu: u32) {
    let mut case = fixture::Fixture::new();
    let history = (0..if cpu > 1 { 96 } else { 2 })
        .map(|index| format!("#{}\necho evidence-{index}\n", 1_700_000_000 + index))
        .collect::<String>();
    let input = case.observed_directory_with_files(
        "timeline-parent",
        &[("home/analyst/.bash_history", history.as_bytes())],
    );
    let mut request = case.request(vec![input.capture.clone()]);
    request
        .goals
        .insert(domain::structure::StructureGoal::Analyze);
    request.analysis_profiles.insert("native-import".into());
    request.resource_policy.page_rows = 2;
    request.resource_policy.cpu = cpu;
    let owner = case.running(&request, "timeline-parent");
    let observation = Arc::new(
        publication_observation::TimelinePublicationObservation::new(
            case.root.path().join("app.db"),
            owner.clone(),
        ),
    );
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        structure_runtime::structure_runtime::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: None,
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::All,
        Default::default(),
        Some(observation.clone()),
    )
    .unwrap();
    let submission = domain::structure::StructureSubmission::from_registered(&request).unwrap();
    if cpu > 1 {
        persistence_sqlite::test_fixtures::set_runtime_fault(
            &case.connection,
            persistence_sqlite::test_fixtures::RuntimeFault::InvestigationWrite,
            true,
        )
        .unwrap();
    }
    let execute = |connection: &mut persistence_sqlite::CaseWriteSession| {
        let seed = published_source_seed(
            &*connection,
            &input.capture,
            &source_scope_id(&request).unwrap(),
        )
        .unwrap();
        run(
            RuntimeStart {
                connection,
                case_root: case.root.path(),
                request: &request,
                registry: &registry,
                owner: &owner,
                submission: &submission,
                cancel: &case.cancel,
            },
            vec![seed],
            vec![],
        )
        .unwrap()
    };
    let report = execute(&mut case.connection);
    let publication_states = observation.states();
    assert_eq!(publication_states.len(), 1);
    assert_eq!(publication_states[0].0, "completed");
    let artifacts = report
        .analysis_results
        .values()
        .find(|result| result.details["kind"] == "artifacts")
        .unwrap();
    assert_eq!(publication_states[0].2, artifacts.receipt.id);
    if cpu > 1 {
        assert!(matches!(
            publication_states[0].1.as_str(),
            "pending" | "running" | "failed"
        ));
        assert_eq!(
            persistence_sqlite::test_fixtures::failed_investigation_count(
                &case.connection,
                "investigation_write_failed"
            )
            .unwrap(),
            2
        );
        persistence_sqlite::test_fixtures::set_runtime_fault(
            &case.connection,
            persistence_sqlite::test_fixtures::RuntimeFault::InvestigationWrite,
            false,
        )
        .unwrap();
        let recovery = structure_runtime::evidence_lineage_service::recover_pending_for_run(
            &mut case.connection,
            case.root.path(),
            &owner,
            &request.resource_policy,
            &case.cancel,
        )
        .unwrap();
        assert_eq!(recovery.completed_intents, 2);
        assert_eq!(recovery.failed_investigation_intents, 0);
    }
    let source_root = case
        .root
        .path()
        .join("sources")
        .join(&input.capture.source.source_id);
    assert!(std::fs::read_dir(source_root).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".timeline-parents-")
    }));
    assert_eq!(report.failed_activity_count, 0, "{:?}", report.goal_results);
    let native = persistence_source::runtime::open_source_read_only(
        case.root.path(),
        &input.capture.source.source_id,
    )
    .unwrap();
    let snapshot = native.snapshot();
    {
        let repo = EvidenceLineageRepo::new(&case.connection);
        let lineage_snapshot = repo.snapshot(&case.case_id.0).unwrap();
        let mut event_count = 0;
        let mut producers = 0;
        for (key, result) in &report.analysis_results {
            if !["artifacts", "timeline"].contains(&result.details["kind"].as_str().unwrap_or("")) {
                continue;
            }
            producers += 1;
            let expected_count = result.details["manifest"]["recordSets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|set| set["collection"] == "timeline")
                .unwrap()["recordCount"]
                .as_u64()
                .unwrap();
            let mut producer_count = 0;
            let generation = ReceiptRef::from_snapshot(&result.receipt)
                .unwrap()
                .generation()
                .clone();
            let mut cursor = None;
            loop {
                let page = native
                    .timeline_scan_by_source_bounded(
                        &snapshot,
                        &input.capture.source.source_id,
                        cursor.as_deref(),
                        1,
                        1024 * 1024,
                    )
                    .unwrap();
                for record in page.records {
                    if result.details["kind"] == "artifacts"
                        && record
                            .parser_id
                            .as_deref()
                            .is_some_and(|id| id.starts_with("timeline."))
                    {
                        continue;
                    }
                    let subject = EvidenceRef::timeline(
                        generation.clone(),
                        domain::TimelineEventId(record.id.clone()),
                    )
                    .unwrap();
                    assert!(repo.investigation_contains(&subject).unwrap());
                    let page = repo
                        .adjacent(&AdjacencyQuery {
                            subject: &subject,
                            direction: LineageDirection::Reverse,
                            relations: &[],
                            snapshot: &lineage_snapshot,
                            page: LineagePageRequest::default(),
                        })
                        .unwrap();
                    assert!(!page.items.is_empty(), "event {}", record.id);
                    for link in page.items {
                        assert_eq!(link.input.kind(), EvidenceKind::File);
                        assert_eq!(
                            link.input.local_id(),
                            Some(record.source_object_id.as_str())
                        );
                        assert_eq!(link.input.generation(), Some(&generation));
                        assert!(link.required);
                    }
                    lineage_query::assert_automatic_sources(
                        &case.connection,
                        &subject,
                        std::slice::from_ref(&input.capture),
                        &result.receipt.id,
                    );
                    event_count += 1;
                    producer_count += 1;
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
            let saved = persistence_sqlite::repositories::StructureRunRepo::new(&case.connection)
                .get_checkpoint(&owner.key, &owner.attempt_id, key, &result.receipt.id)
                .unwrap()
                .unwrap();
            assert_eq!(saved.checkpoint_id, result.receipt.id);
            assert_eq!(producer_count, expected_count);
        }
        assert_eq!(producers, 2);
        assert!(event_count > 0);
    }
    let restored = execute(&mut case.connection);
    let repo = EvidenceLineageRepo::new(&case.connection);
    assert_eq!(restored.goal_results, report.goal_results);
    let stale = EvidenceRef::timeline(
        domain::evidence_lineage::GenerationRef::new(
            input.capture.source.clone(),
            "another-generation",
        )
        .unwrap(),
        domain::TimelineEventId("same-local-id".into()),
    )
    .unwrap();
    assert!(repo
        .adjacent(&AdjacencyQuery {
            subject: &stale,
            direction: LineageDirection::Reverse,
            relations: &[],
            snapshot: &repo.snapshot(&case.case_id.0).unwrap(),
            page: LineagePageRequest::default(),
        })
        .unwrap()
        .items
        .is_empty());
}
