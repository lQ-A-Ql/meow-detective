use domain::{
    job_query::{JobActivity, JobSnapshot, JobStatus, TraceItem},
    structure::{RunReference, RunState},
};
use prost::Message;
use transport::proto::meow::jobs::v1 as wire;

#[test]
fn jobs_snapshot_preserves_zero_optionals_and_shared_run_identity() {
    let encoded = transport::jobs::snapshot_response(Ok(vec![JobActivity {
        job: JobSnapshot {
            id: "job".into(),
            name: "Import".into(),
            scope: "case".into(),
            progress: 0,
            status: JobStatus::Pending,
            detail: String::new(),
            warning_count: 0,
            skipped_count: 0,
            failed_count: 0,
            partial: false,
            current_partition: Some(String::new()),
            completed_partitions: Some(0),
            total_partitions: Some(0),
            partition_progress: Some(0),
            structure_run: Some(RunReference {
                case_id: "case".into(),
                run_id: "run".into(),
                attempt_id: "attempt".into(),
                state: RunState::Queued,
            }),
        },
        warning: None,
        trace: TraceItem {
            id: "job".into(),
            ts: "2026-12-07T00:00:00Z".into(),
            message: "Queued".into(),
        },
    }]));
    let response = wire::JobsSnapshotResponse::decode(encoded.as_slice()).unwrap();
    let wire::jobs_snapshot_response::Result::Value(value) = response.result.unwrap() else {
        unreachable!()
    };
    let job = value.entries[0].job.as_ref().unwrap();
    assert_eq!(job.completed_partitions, Some(0));
    assert_eq!(job.current_partition.as_deref(), Some(""));
    assert_eq!(job.structure_run.as_ref().unwrap().case_id, "case");
}
