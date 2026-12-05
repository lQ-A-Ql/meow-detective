use std::sync::{atomic::AtomicBool, Arc};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{
    evidence_lineage::EvidenceRef,
    structure::{
        NamespacePageEnd, RunState, StructureInputRef, StructureSubmission, TargetCoverage,
        TargetStatus,
    },
    DataSourceKind, DataSourcePlatform,
};
use import_core::{
    import_analysis::ImportAnalysisMode, import_precheck::prepare_import_source_config_with_kind,
    native_catalog_service::published_catalog_result,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo, structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::StructureRunRepo,
};
use structure_runtime::{
    evidence_lineage_service::EvidenceLineageService,
    structure_import_service::{submit_structure_import, StructureImportRequest},
    structure_run_service::{execute_structure_run, StructureRunExecution},
};
use transport::dto::evidence_lineage::{
    EvidenceLineageDirectionDto, EvidenceLineageEntryDto, EvidenceLineageRequestDto,
};
use transport::dto::StructureCoverageDetailsDto;

use super::{active_case, query, Fixture};

#[test]
fn actual_directory_namespace_query_preserves_published_snapshot_and_verified_eof() {
    let fixture = Fixture::new();
    let directory = fixture.root.path().join("namespace-input");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("first.txt"), b"first namespace input").unwrap();
    std::fs::write(directory.join("second.txt"), b"second namespace input").unwrap();
    let config = prepare_import_source_config_with_kind(
        directory.to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        Some(DataSourceKind::LogicalDirectory),
    )
    .unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Coverage namespace query")
        .unwrap();
    let run = submit_structure_import(StructureImportRequest {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources: vec![config],
        evidence_set: None,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    let owner = &run.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let page = query(&fixture, owner);
    let target = page
        .entries
        .iter()
        .find(|target| {
            matches!(
                target.coverage_summary.coverage,
                StructureCoverageDetailsDto::Namespace { .. }
            )
        })
        .unwrap();
    let stored = StructureRunRepo::new(&fixture.connection)
        .get_target(&owner.key, &owner.attempt_id, &target.target_id)
        .unwrap()
        .unwrap();
    let TargetCoverage::Namespace(coverage) = &stored.coverage else {
        panic!("actual native namespace coverage");
    };
    assert_eq!(stored.status, TargetStatus::Verified);
    assert!(!stored.evidence_ids.is_empty());
    assert_eq!(target.result_json, serde_json::to_string(&stored).unwrap());
    assert_eq!(
        target.coverage_json,
        serde_json::to_string(&stored.coverage).unwrap()
    );
    let summary = serde_json::to_value(&target.coverage_summary).unwrap();
    assert_eq!(summary["complete"], true);
    assert_eq!(summary["coverage"]["verifiedEof"], true);
    assert_eq!(
        summary["coverage"]["verifiedObjects"],
        coverage.verified_objects().unwrap().to_string()
    );
    assert_eq!(
        summary["coverage"]["verifiedPages"],
        coverage.pages.len().to_string()
    );
    assert_eq!(
        summary["coverage"]["context"]["version"]["nativeValue"],
        coverage.context.version.native_value
    );
    let NamespacePageEnd::Eof { witness_sha256 } = &coverage.pages.last().unwrap().end else {
        panic!("actual verified namespace EOF");
    };
    assert_eq!(
        summary["coverage"]["eofWitnessSha256"],
        witness_sha256.as_str()
    );
    let published = published(&fixture, &run);
    assert_eq!(
        coverage.context.version.native_value,
        published.namespace.as_ref().unwrap().snapshot_id
    );
    assert_eq!(published.counts.files, 2);
    assert_eq!(
        coverage.verified_objects().unwrap(),
        published.counts.files + published.counts.directories
    );
    let reference = serde_json::to_string(
        &EvidenceRef::source_revision(published.capture.source.clone()).unwrap(),
    )
    .unwrap();
    let sources = page
        .entries
        .iter()
        .filter(|entry| !entry.source_lineage_subjects.is_empty())
        .collect::<Vec<_>>();
    assert!(!sources.is_empty());
    for source in sources {
        assert_eq!(source.source_lineage_subjects, [reference.clone()]);
        for target in &source.lineage_subjects {
            let target: EvidenceRef = serde_json::from_str(target).unwrap();
            assert_eq!(
                target.kind(),
                domain::evidence_lineage::EvidenceKind::Target
            );
            assert_eq!(target.source(), Some(&published.capture.source));
        }
    }
    let source_page = EvidenceLineageService::new()
        .get(
            &active_case(&fixture),
            &EvidenceLineageRequestDto {
                subject_json: reference,
                direction: EvidenceLineageDirectionDto::Forward,
                relations: vec![],
                max_depth: 8,
                max_nodes: 64,
                max_edges: 256,
                page_size: 64,
                page_bytes: 1024 * 1024,
                include_execution: true,
                cursor: None,
            },
        )
        .unwrap();
    assert!(source_page
        .entries
        .iter()
        .any(|entry| matches!(entry, EvidenceLineageEntryDto::Fact { .. })));
}

fn published(
    fixture: &Fixture,
    run: &persistence_sqlite::repositories::structure_run_repo::RunCreation,
) -> import_core::native_catalog_service::CatalogBuildResult {
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    let StructureInputRef::Intake { intake } = &submission.inputs[0] else {
        panic!("directory intake authorization");
    };
    let input = StructureRunInputRepo::new(&fixture.connection)
        .find(&run.run.registration.owner, &intake.ticket_id)
        .unwrap()
        .unwrap();
    published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        input.result.capture().unwrap(),
        &AtomicBool::new(false),
    )
    .unwrap()
}
