//! Named application capabilities for tasks.

pub use crate::job_service::{
    cancel_job, get_job_activity_from_db, get_job_from_db, get_jobs_from_db,
    recover_interrupted_jobs, request_cancellation, JobServiceError, RecoveryResult,
};

pub use crate::evidence_tasks::{
    execute_carving, execute_digest, fingerprint, finish, get, plan, plan_in_transaction,
    plan_relaunch, progress, request_cancel, EvidenceTaskError, EvidenceTaskPlan,
    PreparedRegistryInput, PreparedTaskInput,
};

pub use crate::mcp_task_service::{
    pending_dispatches, submit_content_index, submit_report_export, McpTaskError,
    ReportTaskAdmission, TaskSubmission,
};
