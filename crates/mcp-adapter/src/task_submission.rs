use app_services::evidence_tasks::{self, EvidenceTaskPlan};
use domain::evidence_task::{ContentIndexRequest, EvidenceTaskRequest, EvidenceTaskState};
use domain::report::{ExportReportRequest, ReportFormat};
use domain::{CaseId, JobId};
use infrastructure::hashing::sha256_bytes;
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    mcp_task_binding_repo::{McpTaskBinding, McpTaskBindingRepo},
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::path::Path;
use transport::CommandError;

pub struct TaskSubmission<'a> {
    pub connection: &'a Connection,
    pub root: &'a Path,
    pub case_id: &'a CaseId,
    pub session_id: &'a str,
    pub principal_id: &'a str,
    pub idempotency_key: Option<&'a str>,
}

pub struct ReportTaskAdmission {
    pub job_id: JobId,
    pub request: ExportReportRequest,
    pub created: bool,
    pub launch: bool,
}

pub fn content(
    context: TaskSubmission<'_>,
    source_id: &str,
) -> Result<EvidenceTaskPlan, CommandError> {
    let hash = sha256_bytes(source_id.as_bytes());
    let transaction =
        Transaction::new_unchecked(context.connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)
            .map_err(CommandError::from_typed_service_error)?;
    if let Some(id) = find(&transaction, &context, "start_content_index", &hash)? {
        return evidence_tasks::plan_relaunch(&transaction, context.root, context.case_id, &id)
            .map_err(CommandError::from_typed_service_error);
    }
    let mut plan = evidence_tasks::plan(
        &transaction,
        context.root,
        context.case_id,
        EvidenceTaskRequest::ContentIndex(ContentIndexRequest {
            source_revision:
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    &transaction,
                )
                .current(&context.case_id.0, source_id)
                .map_err(CommandError::from_typed_service_error)?
                .0,
        }),
        None,
    )
    .map_err(CommandError::from_typed_service_error)?;
    bind(
        &transaction,
        &context,
        "start_content_index",
        &hash,
        &plan.task.task_id,
    )?;
    let payload =
        serde_json::to_string(&plan.request).map_err(CommandError::from_typed_service_error)?;
    McpTaskBindingRepo::new(&transaction)
        .prepare_dispatch(&plan.task.task_id, &payload)
        .map_err(CommandError::from_typed_service_error)?;
    plan.launch = plan.task.state == EvidenceTaskState::Queued;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)
        .map_err(CommandError::from_typed_service_error)?;
    Ok(plan)
}

pub fn report(
    context: TaskSubmission<'_>,
    format: ReportFormat,
) -> Result<ReportTaskAdmission, CommandError> {
    let hash = sha256_bytes(
        &serde_json::to_vec(&serde_json::json!({
            "templateId": "report-summary", "format": format,
        }))
        .map_err(CommandError::from_typed_service_error)?,
    );
    let transaction =
        Transaction::new_unchecked(context.connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)
            .map_err(CommandError::from_typed_service_error)?;
    if let Some(id) = find(&transaction, &context, "start_report_export", &hash)? {
        let repository = McpTaskBindingRepo::new(&transaction);
        let request = serde_json::from_str(
            &repository
                .dispatch_request(&id)
                .map_err(CommandError::from_typed_service_error)?,
        )
        .map_err(CommandError::from_typed_service_error)?;
        return Ok(ReportTaskAdmission {
            launch: repository
                .awaiting_dispatch(&id)
                .map_err(CommandError::from_typed_service_error)?,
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
    let job_id = JobRepo::new(&transaction)
        .create(&context.case_id.0, "Report export")
        .map_err(CommandError::from_typed_service_error)?;
    bind(
        &transaction,
        &context,
        "start_report_export",
        &hash,
        &job_id.0,
    )?;
    McpTaskBindingRepo::new(&transaction)
        .prepare_dispatch(
            &job_id.0,
            &serde_json::to_string(&request).map_err(CommandError::from_typed_service_error)?,
        )
        .map_err(CommandError::from_typed_service_error)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)
        .map_err(CommandError::from_typed_service_error)?;
    Ok(ReportTaskAdmission {
        job_id,
        request,
        created: true,
        launch: true,
    })
}

fn find(
    connection: &Connection,
    context: &TaskSubmission<'_>,
    operation: &str,
    hash: &str,
) -> Result<Option<String>, CommandError> {
    let Some(key) = context.idempotency_key else {
        return Ok(None);
    };
    let binding = McpTaskBindingRepo::new(connection)
        .find(&context.case_id.0, context.principal_id, operation, key)
        .map_err(CommandError::from_typed_service_error)?;
    binding
        .map(|binding| {
            if binding.arguments_sha256 != hash {
                return Err(CommandError::conflict("幂等键已经用于其他任务参数"));
            }
            Ok(binding.task_id)
        })
        .transpose()
}

fn bind(
    connection: &Connection,
    context: &TaskSubmission<'_>,
    operation: &str,
    hash: &str,
    task_id: &str,
) -> Result<(), CommandError> {
    let Some(key) = context.idempotency_key else {
        return Ok(());
    };
    McpTaskBindingRepo::new(connection)
        .insert(&McpTaskBinding {
            case_id: context.case_id.0.clone(),
            case_session_id: context.session_id.into(),
            principal_id: context.principal_id.into(),
            operation: operation.into(),
            idempotency_key: key.into(),
            arguments_sha256: hash.into(),
            task_id: task_id.into(),
        })
        .map_err(CommandError::from_typed_service_error)
}
