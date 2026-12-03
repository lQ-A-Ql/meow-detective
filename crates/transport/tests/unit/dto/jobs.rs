use super::JobSnapshotDto;

#[test]
fn job_snapshot_defaults_stage4_counts() {
    let json = r#"{
            "id": "job-1",
            "name": "Import",
            "scope": "Case ingest",
            "progress": 100,
            "status": "completed",
            "detail": "done"
        }"#;

    let snapshot: JobSnapshotDto = serde_json::from_str(json).expect("deserialize");

    assert_eq!(snapshot.warning_count, 0);
    assert_eq!(snapshot.skipped_count, 0);
    assert_eq!(snapshot.failed_count, 0);
    assert!(!snapshot.partial);
}

#[test]
fn job_snapshot_serializes_stage4_counts_as_camel_case() {
    let snapshot = JobSnapshotDto {
        id: "job-1".to_string(),
        name: "Import".to_string(),
        scope: "Case ingest".to_string(),
        progress: 100,
        status: "completed".to_string(),
        detail: "partial".to_string(),
        warning_count: 2,
        skipped_count: 1,
        failed_count: 0,
        partial: true,
        current_partition: None,
        completed_partitions: None,
        total_partitions: None,
        partition_progress: None,
        structure_run: Some(crate::dto::StructureRunSubmissionResultDto {
            run_id: "run-1".into(),
            attempt_id: "attempt-1".into(),
            state: crate::dto::StructureRunStateDto::Partial,
        }),
    };

    let value = serde_json::to_value(snapshot).expect("serialize");

    assert_eq!(value["warningCount"], 2);
    assert_eq!(value["skippedCount"], 1);
    assert_eq!(value["failedCount"], 0);
    assert_eq!(value["partial"], true);
    assert_eq!(value["structureRun"]["runId"], "run-1");
    assert_eq!(value["structureRun"]["attemptId"], "attempt-1");
    assert_eq!(value["structureRun"]["state"], "partial");
    let restored: JobSnapshotDto = serde_json::from_value(value).expect("deserialize linked run");
    restored.structure_run.unwrap().validate().unwrap();
}
#[test]
fn activity_includes_job_warning_and_trace_in_one_payload() {
    let activity = super::JobActivityDto {
        job: serde_json::from_value(serde_json::json!({
            "id": "job-1", "name": "Import", "scope": "case",
            "progress": 100, "status": "completed", "detail": "done"
        }))
        .unwrap(),
        warning: Some(super::WarningItemDto {
            id: "job-1".into(),
            title: "warning".into(),
            detail: "partial".into(),
        }),
        trace: super::TraceItemDto {
            id: "job-1".into(),
            ts: "2026-12-03T00:00:00Z".into(),
            message: "done".into(),
        },
    };
    let value = serde_json::to_value(&activity).unwrap();
    assert_eq!(value["id"], "job-1");
    assert_eq!(value["warning"]["detail"], "partial");
    assert_eq!(value["trace"]["message"], "done");
    let restored: super::JobActivityDto = serde_json::from_value(value).unwrap();
    assert_eq!(restored.job.id, restored.trace.id);
}
