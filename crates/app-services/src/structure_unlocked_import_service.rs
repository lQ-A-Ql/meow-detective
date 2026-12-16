use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

use domain::bitlocker::BitLockerCatalogImport;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{
    structure::{
        ReadPriority, RunOwner, RunState, StructureGoal, StructureRequest, StructureResourcePolicy,
        StructureSubmission, VersionSelection,
    },
    CaseId, JobId,
};
use persistence_sqlite::repositories::job_repo::JobRepo;
use structure_runtime::structure_runtime::native_unlocked_catalog::UNLOCKED_CATALOG_ADAPTER;
use structure_runtime::{
    structure_run_control_service::{self, OwnedRunSchedule, RunTaskDispatch},
    structure_run_service::submit_structure_run,
};

use crate::{
    bitlocker_service::{self, BitLockerRuntimeContext},
    structure_run_capabilities::StructureRunCapabilityPort,
};

#[derive(Debug, thiserror::Error)]
pub enum UnlockedCatalogImportError {
    #[error(transparent)]
    BitLocker(#[from] bitlocker_service::BitLockerServiceError),
    #[error("{0}")]
    InvalidInput(String),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    StructureRun(#[from] structure_runtime::structure_run_service::StructureRunServiceError),
    #[error(transparent)]
    Control(#[from] structure_runtime::structure_run_control_service::StructureRunControlError),
    #[error("Structure run not found")]
    RunNotFound,
    #[error("Unlocked volume import owner changed")]
    OwnerChanged,
    #[error("Unlocked volume import cancelled")]
    Cancelled,
    #[error("Unlocked volume import failed")]
    Failed,
}

impl ServiceErrorCategory for UnlockedCatalogImportError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::BitLocker(error) => error.category(),
            Self::InvalidInput(_) | Self::RunNotFound => ErrorCategory::Validation,
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::StructureRun(error) => error.category(),
            Self::Control(error) => error.category(),
            Self::OwnerChanged => ErrorCategory::Security,
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::Failed => ErrorCategory::Parser,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::BitLocker(error) => error.code(),
            Self::Database(error) => ServiceErrorCategory::code(error),
            Self::StructureRun(error) => error.code(),
            Self::Control(error) => error.code(),
            Self::RunNotFound => Some("NOT_FOUND"),
            _ => None,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::BitLocker(error) => error.user_message(),
            Self::Database(error) => ServiceErrorCategory::user_message(error),
            Self::StructureRun(error) => error.user_message(),
            Self::Control(error) => error.user_message(),
            Self::OwnerChanged => Some("Unlocked volume import owner changed"),
            Self::Cancelled => Some("Unlocked volume import cancelled"),
            Self::Failed => Some("Unlocked volume import failed"),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::BitLocker(error) => error.recoverable(),
            Self::Database(error) => ServiceErrorCategory::recoverable(error),
            Self::StructureRun(error) => error.recoverable(),
            Self::Control(error) => error.recoverable(),
            _ => None,
        }
    }

    fn safe_details(&self) -> Option<serde_json::Value> {
        match self {
            Self::BitLocker(error) => error.safe_details(),
            Self::Database(error) => ServiceErrorCategory::safe_details(error),
            Self::StructureRun(error) => error.safe_details(),
            Self::Control(error) => error.safe_details(),
            _ => None,
        }
    }
}

pub struct UnlockedCatalogImport<'a> {
    pub connection: &'a mut persistence_sqlite::CaseWriteSession,
    pub root: &'a Path,
    pub source_revision: &'a domain::structure::SourceRevisionRef,
    pub partition_index: u32,
    pub readers: BitLockerRuntimeContext<'a>,
    pub capabilities: Arc<StructureRunCapabilityPort>,
    pub tasks: &'a source_kernel::task_runtime::TaskManager,
}

pub struct ScheduledUnlockedCatalogImport {
    root: PathBuf,
    owner: RunOwner,
    job: JobId,
    prepared: bitlocker_service::PreparedBitLockerCatalog,
}

pub fn schedule_unlocked_catalog(
    request: UnlockedCatalogImport<'_>,
) -> Result<ScheduledUnlockedCatalogImport, UnlockedCatalogImportError> {
    let case_id = &CaseId(request.source_revision.case_id.clone());
    let cancel = Arc::new(AtomicBool::new(false));
    let prepared = bitlocker_service::prepare_unlocked_bitlocker_catalog(
        request.connection,
        request.root,
        request.source_revision,
        request.partition_index,
        request.readers,
        &cancel,
    )?;
    let hint = prepared
        .identity
        .request_hint()
        .map_err(|error| UnlockedCatalogImportError::InvalidInput(error.to_string()))?;
    let submission = StructureSubmission::from_registered(&StructureRequest {
        case_id: case_id.0.clone(),
        source_scope: vec![prepared.identity.capture.clone()],
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory, StructureGoal::NamespaceQuery]),
        analysis_profiles: BTreeSet::new(),
        resource_policy: policy(),
        adapter_hints: BTreeSet::from([
            UNLOCKED_CATALOG_ADAPTER.into(),
            "native-namespace".into(),
            hint,
        ]),
    })
    .map_err(|error| UnlockedCatalogImportError::InvalidInput(error.to_string()))?;
    let job = JobRepo::new(request.connection).create(&case_id.0, "Import unlocked volume")?;
    let creation = submit_structure_run(
        request.connection,
        case_id,
        &submission,
        &format!("unlocked-catalog:{}", job.0),
        Some(job.0.clone()),
    );
    let run = match creation {
        Ok(run) => run,
        Err(error) => {
            JobRepo::new(request.connection).fail(&job, "Unlocked volume request rejected")?;
            return Err(error.into());
        }
    };
    let owner = run.run.registration.owner;
    let capabilities: Arc<dyn structure_runtime::structure_runtime::RuntimeCapabilityPort> =
        request.capabilities;
    structure_run_control_service::schedule_owned_run(
        request.tasks,
        OwnedRunSchedule {
            connection: request.connection,
            case_root: request.root,
            owner: &owner,
            job: &job,
            capabilities,
            dispatch: RunTaskDispatch::Immediate {
                scope: source_kernel::task_runtime::TaskScope::case(&case_id.0, &job.0),
            },
        },
    )?;
    Ok(ScheduledUnlockedCatalogImport {
        root: request.root.into(),
        owner,
        job,
        prepared,
    })
}

pub fn finish_unlocked_catalog(
    request: ScheduledUnlockedCatalogImport,
    tasks: &source_kernel::task_runtime::TaskManager,
) -> Result<BitLockerCatalogImport, UnlockedCatalogImportError> {
    loop {
        match tasks.wait_task(&request.job.0, Duration::from_secs(30)) {
            Some(_) => break,
            None if tasks.is_running(&request.job.0) => continue,
            None => break,
        }
    }
    let mut connection = source_kernel::connection::open_existing_case_db(
        &source_kernel::connection::case_db_path(&request.root),
    )?;
    let record =
        persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(&connection)
            .get(&request.owner.key)
            .map_err(structure_runtime::structure_run_service::StructureRunServiceError::from)?
            .ok_or(UnlockedCatalogImportError::RunNotFound)?;
    if record.registration.owner != request.owner {
        return Err(UnlockedCatalogImportError::OwnerChanged);
    }
    let state = record.state;
    if state == RunState::Cancelled {
        return Err(UnlockedCatalogImportError::Cancelled);
    }
    if !matches!(state, RunState::Succeeded | RunState::Partial) {
        return Err(UnlockedCatalogImportError::Failed);
    }
    bitlocker_service::unlocked_bitlocker_catalog_response(
        &mut connection,
        &request.root,
        request.prepared,
        &AtomicBool::new(false),
    )
    .map_err(Into::into)
}

fn policy() -> StructureResourcePolicy {
    StructureResourcePolicy {
        bytes: source_kernel::resource_budget::GLOBAL_BYTES,
        readers: 12,
        handles: 256,
        cpu: source_kernel::resource_budget::default_cpu_budget() as u32,
        io_domains: 12,
        priority: ReadPriority::Interactive,
        deadline_unix_ms: None,
        active_work_items: 128,
        page_rows: 512,
        page_bytes: 4 * 1024 * 1024,
    }
}
