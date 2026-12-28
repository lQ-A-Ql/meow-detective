//! Named application capabilities for tasks.

pub use crate::job_service::{
    cancel_job, get_job_activity_from_db, get_job_from_db, get_jobs_from_db,
    recover_interrupted_jobs, request_cancellation, JobServiceError, RecoveryResult,
};

pub use crate::evidence_tasks::{
    execute_carving, execute_digest, execute_nested, fingerprint, finish, get, plan,
    plan_in_transaction, plan_relaunch, progress, request_cancel, EvidenceTaskError,
    EvidenceTaskPlan, PreparedRegistryInput, PreparedTaskInput,
};

#[cfg(feature = "mcp")]
pub use crate::mcp_task_service::{
    pending_dispatches, submit_content_index, submit_report_export, McpTaskError,
    ReportTaskAdmission, TaskSubmission,
};

pub use crate::job_service::execution::{
    admit_analysis_job, complete_report_job, fail_pending_dispatch, queue_analysis_job,
    resolve_job_owner, settle_analysis_job, settle_job_error, start_evidence_job, start_report_job,
    JobAdmission, JobOwner,
};
pub use source_kernel::resources::{current_rss_mb, peak_rss_mb};
pub use source_kernel::task_runtime::{
    TaskManager, TaskPriority, TaskRegistrationError, TaskResult, TaskScope, UpdateTaskGuard,
};
