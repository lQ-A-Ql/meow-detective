use crate::evidence_tasks::{self, EvidenceTaskError, EvidenceTaskPlan};
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::evidence_task::{ContentIndexRequest, EvidenceTaskRequest, EvidenceTaskState};
use domain::report::{ExportReportRequest, ReportFormat};
use domain::{CaseId, JobId};
use infrastructure::hashing::sha256_bytes;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::McpTaskBinding;
use persistence_sqlite::repositories::McpTaskBindingRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession, CaseWriteTx};
use std::path::Path;

pub struct TaskSubmission<'a> {
    pub connection: &'a mut CaseWriteSession,
    pub root: &'a Path,
    pub case_id: &'a CaseId,
    pub session_id: &'a str,
    pub principal_id: &'a str,
    pub idempotency_key: Option<&'a str>,
}

struct TaskIdentity<'a> {
    case_id: &'a CaseId,
    session_id: &'a str,
    principal_id: &'a str,
    idempotency_key: Option<&'a str>,
}

pub struct ReportTaskAdmission {
    pub job_id: JobId,
    pub request: ExportReportRequest,
    pub created: bool,
    pub launch: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum McpTaskError {
    #[error("{0}")]
    Conflict(&'static str),
    #[error(transparent)]
    Db(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    EvidenceTask(#[from] EvidenceTaskError),
    #[error(transparent)]
    Serialization(#[from] serde_json::Error),
}

impl ServiceErrorCategory for McpTaskError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Conflict(_) => ErrorCategory::Validation,
            Self::Db(error) => ServiceErrorCategory::category(error),
            Self::EvidenceTask(error) => error.category(),
            Self::Serialization(_) => ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Conflict(_) => Some("CONFLICT"),
            Self::Db(error) => ServiceErrorCategory::code(error),
            Self::EvidenceTask(error) => error.code(),
            Self::Serialization(_) => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::Conflict(_) => Some(true),
            Self::Db(error) => ServiceErrorCategory::recoverable(error),
            Self::EvidenceTask(error) => error.recoverable(),
            Self::Serialization(_) => Some(false),
        }
    }
}

pub fn submit_content_index(
    context: TaskSubmission<'_>,
    source_id: &str,
) -> Result<EvidenceTaskPlan, McpTaskError> {
    let hash = sha256_bytes(source_id.as_bytes());
    let identity = TaskIdentity {
        case_id: context.case_id,
        session_id: context.session_id,
        principal_id: context.principal_id,
        idempotency_key: context.idempotency_key,
    };
    context.connection.with_immediate_tx(|transaction| {
        if let Some(id) = find(transaction, &identity, "start_content_index", &hash)? {
            return Ok(evidence_tasks::plan_relaunch(
                transaction,
                context.root,
                context.case_id,
                &id,
            )?);
        }
        let mut plan = evidence_tasks::plan_in_transaction(
            transaction,
            context.root,
            context.case_id,
            EvidenceTaskRequest::ContentIndex(ContentIndexRequest {
                source_revision: SourceRevisionRepo::new(transaction)
                    .current(&context.case_id.0, source_id)?
                    .0,
            }),
            None,
        )?;
        bind(
            transaction,
            &identity,
            "start_content_index",
            &hash,
            &plan.task.task_id,
        )?;
        let payload = serde_json::to_string(&plan.request)?;
        McpTaskBindingRepo::new(transaction).prepare_dispatch(&plan.task.task_id, &payload)?;
        plan.launch = plan.task.state == EvidenceTaskState::Queued;
        Ok(plan)
    })
}

pub fn submit_report_export(
    context: TaskSubmission<'_>,
    format: ReportFormat,
) -> Result<ReportTaskAdmission, McpTaskError> {
    let hash = sha256_bytes(&serde_json::to_vec(&serde_json::json!({
        "templateId": "report-summary", "format": format,
    }))?);
    let identity = TaskIdentity {
        case_id: context.case_id,
        session_id: context.session_id,
        principal_id: context.principal_id,
        idempotency_key: context.idempotency_key,
    };
    context.connection.with_immediate_tx(|transaction| {
        if let Some(id) = find(transaction, &identity, "start_report_export", &hash)? {
            let repository = McpTaskBindingRepo::new(transaction);
            let request = serde_json::from_str(&repository.dispatch_request(&id)?)?;
            return Ok(ReportTaskAdmission {
                launch: repository.awaiting_dispatch(&id)?,
                job_id: JobId(id),
                request,
                created: false,
            });
        }
        let request = ExportReportRequest {
            case_id: context.case_id.0.clone(),
            format,
            scope: Default::default(),
            data_source_id: None,
            analysis_receipts: Vec::new(),
        };
        let job_id = JobRepo::new(transaction).create(&context.case_id.0, "Report export")?;
        bind(
            transaction,
            &identity,
            "start_report_export",
            &hash,
            &job_id.0,
        )?;
        McpTaskBindingRepo::new(transaction)
            .prepare_dispatch(&job_id.0, &serde_json::to_string(&request)?)?;
        Ok(ReportTaskAdmission {
            job_id,
            request,
            created: true,
            launch: true,
        })
    })
}

pub fn pending_dispatches(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<(String, String, String)>, McpTaskError> {
    Ok(McpTaskBindingRepo::new(connection).pending_dispatches(case_id)?)
}

fn find(
    connection: &(impl CaseReadAccess + ?Sized),
    context: &TaskIdentity<'_>,
    operation: &str,
    hash: &str,
) -> Result<Option<String>, McpTaskError> {
    let Some(key) = context.idempotency_key else {
        return Ok(None);
    };
    let binding = McpTaskBindingRepo::new(connection).find(
        &context.case_id.0,
        context.principal_id,
        operation,
        key,
    )?;
    binding
        .map(|binding| {
            if binding.arguments_sha256 != hash {
                return Err(McpTaskError::Conflict("幂等键已经用于其他任务参数"));
            }
            Ok(binding.task_id)
        })
        .transpose()
}

fn bind(
    connection: &CaseWriteTx<'_>,
    context: &TaskIdentity<'_>,
    operation: &str,
    hash: &str,
    task_id: &str,
) -> Result<(), McpTaskError> {
    let Some(key) = context.idempotency_key else {
        return Ok(());
    };
    McpTaskBindingRepo::new(connection).insert(&McpTaskBinding {
        case_id: context.case_id.0.clone(),
        case_session_id: context.session_id.into(),
        principal_id: context.principal_id.into(),
        operation: operation.into(),
        idempotency_key: key.into(),
        arguments_sha256: hash.into(),
        task_id: task_id.into(),
    })?;
    Ok(())
}
