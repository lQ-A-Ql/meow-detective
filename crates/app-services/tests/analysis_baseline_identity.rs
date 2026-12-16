use std::sync::{atomic::AtomicBool, Arc};

use analysis_core::analysis_service::{
    run_bound_analysis, AnalysisBaseline, AnalysisRequest, AnalysisServiceError,
    AnalysisSourceReadRuntime,
};
use persistence_source::store::instrumentation;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
#[path = "support/analysis_baseline_case.rs"]
mod fixture;
#[path = "support/analysis_generation_inventory.rs"]
mod generation_inventory;

use bound_analysis::PreparedAnalysis;
use fixture::AnalysisCase;

fn assert_rejected(case: &mut AnalysisCase, baseline: &AnalysisBaseline) {
    let before = case.generations();
    let mut prepared = PreparedAnalysis::new(
        &mut case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
    )
    .unwrap();
    let mut input = prepared.input().unwrap();
    instrumentation::enable();
    instrumentation::reset();
    let mut updates = 0;
    let result = run_bound_analysis(
        &mut input,
        AnalysisRequest {
            baseline,
            categories: &["LinuxArtifacts"],
            runtime: &AnalysisSourceReadRuntime::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            run_id: "baseline-rejection",
            browser_password: None,
        },
        |_| updates += 1,
    );
    assert!(matches!(result, Err(AnalysisServiceError::InvalidInput(_))));
    assert_eq!(updates, 0);
    assert_eq!(case.generations(), before);
    assert_eq!(instrumentation::snapshot().write_batches, 0);
}

#[test]
fn replaced_capture_rejects_the_old_baseline_before_analysis() {
    let workspace = fixture::workspace();
    let mut case = AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    let baseline = PreparedAnalysis::new(
        &mut case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
    )
    .unwrap()
    .baseline()
    .unwrap();
    let repository = SourceRevisionRepo::new(&case.connection);
    let (prior, mut content) = repository
        .current(&case.case_id.0, &case.source_id.0)
        .unwrap();
    content.metadata_identity = Some("replacement-catalog-input".into());
    let current = repository
        .bind(&case.case_id.0, &case.source_id.0, &content, true)
        .unwrap();
    assert!(current.revision > prior.revision);
    assert_rejected(&mut case, &baseline);
}

#[test]
fn equal_case_and_source_ids_do_not_share_a_baseline_between_workspaces() {
    let workspace = fixture::workspace();
    let case_id = uuid::Uuid::new_v4().to_string();
    let evidence = workspace.path().join("evidence");
    let mut first = AnalysisCase::new(&workspace.path().join("first"), &evidence, &case_id);
    let mut second = AnalysisCase::new(&workspace.path().join("second"), &evidence, &case_id);
    let before = first.generations();
    let prepared_first = PreparedAnalysis::new(
        &mut first.connection,
        &first.root,
        &first.case_id,
        &first.source_id,
    )
    .unwrap();
    let prepared_second = PreparedAnalysis::new(
        &mut second.connection,
        &second.root,
        &second.case_id,
        &second.source_id,
    )
    .unwrap();
    let first_binding =
        source_kernel::source_runtime::read_scope::binding_for_scope(&prepared_first.scope);
    let second_binding =
        source_kernel::source_runtime::read_scope::binding_for_scope(&prepared_second.scope);
    assert_eq!(first_binding.capture(), second_binding.capture());
    let baseline = prepared_first.baseline().unwrap();
    drop(prepared_first);
    drop(prepared_second);
    assert_rejected(&mut second, &baseline);
    assert_eq!(first.generations(), before);
}

#[test]
fn empty_analysis_reuses_the_current_confirmed_generation_without_writes() {
    let workspace = fixture::workspace();
    let mut case = AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    let confirmed = confirmed_analysis::artifacts(
        &mut case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &Arc::new(AtomicBool::new(false)),
    );
    let before = case.generations();
    let mut prepared = PreparedAnalysis::new(
        &mut case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
    )
    .unwrap();
    let baseline = prepared.baseline().unwrap();
    assert!(baseline.reference().is_some());
    instrumentation::enable();
    instrumentation::reset();
    let run = run_bound_analysis(
        &mut prepared.input().unwrap(),
        AnalysisRequest {
            baseline: &baseline,
            categories: &["ImageMetadata"],
            runtime: &AnalysisSourceReadRuntime::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            run_id: "empty-confirmed-analysis",
            browser_password: None,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(run.dto.scanned_count, 0);
    assert_eq!(case.generations(), before);
    assert_eq!(instrumentation::snapshot().write_batches, 0);
    assert_eq!(instrumentation::snapshot().bytes_written, 0);
    let source = persistence_source::SourceReadSession::open_registered(
        &case.connection,
        &case.root,
        &case.source_id,
    )
    .unwrap();
    assert_eq!(
        persistence_source::control::generation::generation_name(&source).unwrap(),
        confirmed.manifest.generation
    );
}

#[test]
fn empty_analysis_without_a_confirmed_baseline_excludes_unpublished_records() {
    use persistence_source::repositories::{artifact_repo::ArtifactRepo, file_repo::FileRepo};

    let workspace = fixture::workspace();
    let mut case = AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    let runtime = AnalysisSourceReadRuntime::default();
    for category in ["LinuxArtifacts", "ImageMetadata"] {
        let mut prepared = PreparedAnalysis::new(
            &mut case.connection,
            &case.root,
            &case.case_id,
            &case.source_id,
        )
        .unwrap();
        let baseline = prepared.baseline().unwrap();
        assert!(baseline.reference().is_none());
        let execution = run_bound_analysis(
            &mut prepared.input().unwrap(),
            AnalysisRequest {
                baseline: &baseline,
                categories: &[category],
                runtime: &runtime,
                cancel: Arc::new(AtomicBool::new(false)),
                run_id: category,
                browser_password: None,
            },
            |_| {},
        )
        .unwrap();
        let source = persistence_source::SourceReadSession::open_registered(
            &case.connection,
            &case.root,
            &case.source_id,
        )
        .unwrap();
        assert!(FileRepo::new(&source).count_all().unwrap() > 0);
        let count = ArtifactRepo::new(&source).count().unwrap();
        if category == "LinuxArtifacts" {
            assert!(execution.dto.scanned_count > 0);
            assert!(count > 0);
        } else {
            assert_eq!(execution.dto.scanned_count, 0);
            assert_eq!(count, 0);
        }
    }
}
