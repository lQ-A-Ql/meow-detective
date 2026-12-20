use super::*;
use domain::import::{PartialResultKind, ResultFreshness};

#[test]
fn phase_payload_uses_producer_values_not_diagnostic_words_or_numbers() {
    let source = domain::DataSourceId("source".into());
    let typed = ImportPhaseProgress {
        partial_results: super::super::results::catalog_merge_results(&source.0, 11),
        ..build_phase_progress(
            ImportProgressIdentity {
                job_id: &domain::JobId("job".into()),
                case_id: &domain::CaseId("case".into()),
                data_source_id: Some(&source),
            },
            99,
            "failed and cancelled; phase=analysis rows=999 workers=99 elapsedMs=999".into(),
            false,
            (ImportPhase::MergeEnumeration, ImportPhaseState::Completed),
            ImportPhaseMetrics {
                rows_processed: 11,
                workers: 3,
                ..phase_metrics(Some(42), 12)
            },
        )
    };

    assert_eq!(typed.job_id, "job");
    assert_eq!(typed.case_id, "case");
    assert_eq!(typed.data_source_id.as_deref(), Some("source"));
    assert_eq!(typed.metrics.workers, 3);
    assert_eq!(typed.metrics.rows_processed, 11);
    assert_eq!(typed.metrics.rss_mb, 12);
    assert_eq!(typed.metrics.failed, 0);
    assert!(!typed.cancel_requested);
    assert_eq!(typed.partial_results.len(), 2);
    assert_eq!(typed.partial_results[0].kind, PartialResultKind::FileRows);
    assert_eq!(typed.partial_results[1].kind, PartialResultKind::FileTree);
    for result in &typed.partial_results {
        assert_eq!(result.ready_count, 11);
        assert_eq!(result.total_estimate, Some(11));
        assert_eq!(result.freshness, ResultFreshness::Ready);
    }
    let value = serde_json::to_value(typed).unwrap();
    assert_eq!(value["phase"], "mergeEnumeration");
    assert_eq!(value["state"], "completed");
    assert_eq!(value["percent"], 99);
    assert_eq!(value["cancellable"], false);
    assert_eq!(value["metrics"]["elapsedMs"], 42);
    assert!(value.get("progress").is_none());
    assert!(value.get("job_id").is_none());
}
