//! Named application capabilities for cases.

#[cfg(feature = "test-fixtures")]
pub use crate::case_service::ensure_supported_data_source_platforms;
pub use crate::case_service::{
    close_case_drain, create_case, delete_case, delete_case_in, delete_data_source_in,
    get_case_metrics_for_case, mark_open_capabilities_cancelled, open_case, CaseServiceError,
    DrainResult, Result,
};

pub use crate::case_projection_service::{
    rebuild_case_projections, recover_pending_case_projections, schedule_case_projection,
    CaseProjectionBuildReport, CaseProjectionError, CaseProjectionRequests, CaseProjectionRuntime,
    CaseProjectionScheduleError, CASE_PROJECTION_TASK_GROUP_PREFIX,
};

pub use crate::capability_service::{
    derive_capability_matrix, ensure_source_belongs, CapabilityServiceError,
};

// Case-scoped sessions are the boundary shared by desktop handlers and services.
pub use persistence_sqlite::repositories::AuditAction;
pub use persistence_sqlite::{
    CaseReadAccess, CaseReadSession, CaseReadView, CaseWriteAccess, CaseWriteSession,
    ReadCancellation, ReadOnlyDbPool, ReadStopReason,
};
pub use source_kernel::source_db::{
    open_existing_case_db, open_existing_case_read_only, ActiveCase,
};
pub use source_kernel::storage::recover_interrupted_processing_phases;

pub fn record_audit(
    connection: &(impl CaseWriteAccess + ?Sized),
    case_id: Option<&str>,
    actor: &str,
    action: &AuditAction,
    resource_id: Option<&str>,
    details: &serde_json::Value,
) -> persistence_sqlite::DbResult<()> {
    persistence_sqlite::repositories::AuditRepo::new(connection).log(
        case_id,
        actor,
        action,
        resource_id,
        &details.to_string(),
    )
}

pub use crate::CaseOperations;
