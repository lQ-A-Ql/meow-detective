use domain::job_query as model;
use prost::Message;

use crate::{proto::meow::jobs::v1 as wire, CommandError};

fn status(value: model::JobStatus) -> wire::JobStatus {
    match value {
        model::JobStatus::Pending => wire::JobStatus::Pending,
        model::JobStatus::Running => wire::JobStatus::Running,
        model::JobStatus::Completed => wire::JobStatus::Completed,
        model::JobStatus::Failed => wire::JobStatus::Failed,
        model::JobStatus::Warning => wire::JobStatus::Warning,
        model::JobStatus::Cancelling => wire::JobStatus::Cancelling,
        model::JobStatus::Cancelled => wire::JobStatus::Cancelled,
    }
}

pub fn snapshot(value: model::JobSnapshot) -> wire::JobSnapshot {
    wire::JobSnapshot {
        id: value.id,
        name: value.name,
        scope: value.scope,
        progress: value.progress,
        status: status(value.status) as i32,
        detail: value.detail,
        warning_count: value.warning_count,
        skipped_count: value.skipped_count,
        failed_count: value.failed_count,
        partial: value.partial,
        current_partition: value.current_partition,
        completed_partitions: value.completed_partitions,
        total_partitions: value.total_partitions,
        partition_progress: value.partition_progress,
        structure_run: value
            .structure_run
            .map(crate::structure_runs::run_reference),
    }
}

pub fn snapshot_json(value: model::JobSnapshot) -> Result<serde_json::Value, CommandError> {
    crate::proto_json::to_value("meow.jobs.v1.JobSnapshot", &snapshot(value))
        .map_err(CommandError::from_typed_service_error)
}

fn activity(value: model::JobActivity) -> wire::JobActivity {
    wire::JobActivity {
        job: Some(snapshot(value.job)),
        warning: value.warning.map(|value| wire::WarningItem {
            id: value.id,
            title: value.title,
            detail: value.detail,
        }),
        trace: Some(wire::TraceItem {
            id: value.trace.id,
            ts: value.trace.ts,
            message: value.trace.message,
        }),
    }
}

pub fn snapshot_response(result: Result<Vec<model::JobActivity>, CommandError>) -> Vec<u8> {
    use wire::jobs_snapshot_response::Result;
    wire::JobsSnapshotResponse {
        result: Some(match result {
            Ok(values) => Result::Value(wire::JobsSnapshot {
                entries: values.into_iter().map(activity).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
