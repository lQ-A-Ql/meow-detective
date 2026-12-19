//! Persisted run submission, execution, control, events and scoped queries.

pub use crate::structure_run_control_service::{
    cancel_owned_run, cancel_source_runs, execute_and_publish, publish_job_outcome,
    recover_case_runs, schedule_owned_run, OwnedRunSchedule, RunScheduleResult, RunTaskDispatch,
    StructureRunControlError, StructureRunControlService,
};

pub use crate::structure_run_event_service::{
    observe_structure_run, read_structure_run_event_page, structure_run_snapshot_signal,
    StructureRunEventError, StructureRunEventPage,
};

pub use crate::structure_run_query_service::{StructureRunQueryError, StructureRunQueryService};

pub use crate::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution, StructureRunServiceError,
    STRUCTURE_ENGINE_VERSION, STRUCTURE_RUN_POLICY, STRUCTURE_SUBMISSION_SCHEMA,
};

pub use crate::native_processing_service::{
    execute_native_processing, publish_processing_capability, NativeProcessingCounts,
    NativeProcessingError, NativeProcessingKind, NativeProcessingManifest,
    NativeProcessingProgress, NativeProcessingRecordSet, NativeProcessingRequest,
    NativeProcessingResult, TimelineProjectionPolicy,
};

pub use crate::timeline_projection::{
    materialize_file_activity, materialize_file_activity_unknown,
    materialize_file_activity_unknown_with_cancel,
    materialize_file_activity_unknown_with_cancel_and_identity,
    materialize_file_activity_with_identity, materialize_file_activity_with_identity_and_policy,
    materialize_file_activity_with_policy, materialize_file_activity_with_progress,
    plan_required_bytes, TimelineProgressCallback, TimelineProjectionError,
    TimelineProjectionStats, TimelineWork, TimelineWriteTimings, FILE_PROJECTION_KEY,
    GRAPH_PROJECTION_KEY,
};
