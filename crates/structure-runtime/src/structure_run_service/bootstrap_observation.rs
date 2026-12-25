use std::{
    cell::RefCell,
    error::Error,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{
        ActivityState, BootstrapActivityDefinition, CancellationScope, CapabilityKind,
        ConflictReason, RunState, SourceCaptureRef, StructureBootstrapResult, StructureInputRef,
        StructureSubmission, TargetFailure,
    },
    CaseId, JobId,
};
use import_core::catalog::build_native_catalog;
use import_core::catalog::resume_catalog_publication;
use import_core::catalog::CatalogBuildResult;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::CatalogPublicationError;
use import_core::catalog::NativeCatalogError;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::ImportSourceConfig;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunRepoError;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureActivityRepo;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteSession;
use persistence_sqlite::CaseWriteTx;
use persistence_sqlite::DbError;

use crate::structure_intake_service::{
    begin_structure_intake_observation, complete_structure_intake_observation,
    execute_structure_intake, fail_structure_intake_observation, StructureIntakeExecution,
    StructureIntakeObservation, StructureIntakeServiceError,
};

use super::{StructureRunServiceError, ValidatedRun};

pub(super) struct ObservationContext<'a> {
    pub(super) database_path: Option<PathBuf>,
    pub(super) case_root: &'a Path,
    pub(super) active_case_id: &'a CaseId,
    pub(super) owner: &'a domain::structure::RunOwner,
    pub(super) definition: &'a BootstrapActivityDefinition,
    pub(super) cancel: &'a Arc<AtomicBool>,
    pub(super) capabilities: &'a dyn crate::structure_runtime::RuntimeCapabilityPort,
}

pub(super) fn execute(
    execution: &ObservationContext<'_>,
    run: &ValidatedRun,
    mut intake_execution: StructureIntakeExecution<'_>,
) -> Result<StructureBootstrapResult, StructureRunServiceError> {
    let definition = execution.definition;
    if !definition.bootstrap.source_kind.requires_observation() {
        return Ok(execute_structure_intake(intake_execution)?);
    }
    let input = &definition.bootstrap.input;
    let intake = StructureIntakeRepo::new(intake_execution.connection)
        .find(&input.case_id, &input.ticket_id)?
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    if intake.state != StructureIntakeState::Pending {
        return Ok(execute_structure_intake(intake_execution)?);
    }
    if intake_execution.definition != &definition.bootstrap
        || intake_execution.owner_id != execution.owner.owner_id
        || intake_execution.active_case_id != execution.active_case_id
        || intake_execution.case_root != execution.case_root
        || intake_execution.connection.database_path() != execution.database_path
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    let job = require_running(intake_execution.connection, execution, run)?;
    let result = observe(execution, run, &mut intake_execution, &job);
    match result {
        Ok(result) => Ok(result),
        Err(error) => {
            let Some(failure) = target_failure(&error) else {
                return Err(error);
            };
            require_running(intake_execution.connection, execution, run)?;
            Ok(fail_structure_intake_observation(
                intake_execution,
                failure,
            )?)
        }
    }
}

fn observe(
    execution: &ObservationContext<'_>,
    run: &ValidatedRun,
    intake_execution: &mut StructureIntakeExecution<'_>,
    job: &JobId,
) -> Result<StructureBootstrapResult, StructureRunServiceError> {
    let observed = begin_structure_intake_observation(intake_execution.reborrow())?;
    let catalog = catalog(
        execution,
        run,
        &observed,
        job,
        intake_execution.validate_publication,
        &mut *intake_execution.connection,
    )?;
    require_running(intake_execution.connection, execution, run)?;
    Ok(complete_structure_intake_observation(
        intake_execution.reborrow(),
        observed,
        &catalog.capture,
    )?)
}

fn catalog(
    execution: &ObservationContext<'_>,
    run: &ValidatedRun,
    observed: &StructureIntakeObservation,
    job: &JobId,
    validate_intake: Option<&crate::structure_intake_service::IntakePublicationGuard<'_>>,
    connection: &mut CaseWriteSession,
) -> Result<CatalogBuildResult, StructureRunServiceError> {
    let submission = &run.submission;
    let source = observed.source();
    let settings = submission
        .import_options
        .as_ref()
        .and_then(|options| {
            options
                .sources
                .iter()
                .find(|value| value.source_id == source.id.0)
        })
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    let storage = DataSourceRepo::new(connection)
        .find_storage(&source.id)?
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    if settings.source_kind != source.kind
        || settings.platform.as_storage_str() != storage.platform
        || settings.profile != storage.profile
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    if matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        let (reference, content) =
            SourceRevisionRepo::new(connection).current(&submission.case_id, &source.id.0)?;
        let capture = SourceCaptureRef::new(reference, content.acquisition_id)
            .map_err(|_| StructureRunServiceError::InvalidRequest)?;
        if capture.acquisition_id != *observed.acquisition_id() {
            return Err(NativeCatalogError::CatalogResultChanged.into());
        }
        observed.validate_publication(connection.read(), execution.cancel)?;
        let result = resume_catalog_publication(
            connection,
            execution.case_root,
            &capture,
            job,
            execution.cancel,
        )?;
        if result.publication.attempt_id != job.0 {
            return Err(NativeCatalogError::CatalogResultChanged.into());
        }
        observed.validate_publication(connection.read(), execution.cancel)?;
        return Ok(result);
    }
    let config = super::production_registry::import_config(source, settings)?;
    build_catalog(
        execution,
        run,
        observed,
        job,
        config,
        validate_intake,
        connection,
    )
}

fn build_catalog(
    execution: &ObservationContext<'_>,
    run: &ValidatedRun,
    observed: &StructureIntakeObservation,
    job: &JobId,
    config: ImportSourceConfig,
    validate_intake: Option<&crate::structure_intake_service::IntakePublicationGuard<'_>>,
    connection: &mut CaseWriteSession,
) -> Result<CatalogBuildResult, StructureRunServiceError> {
    let submission = &run.submission;
    let publication_error = RefCell::new(None);
    let validate = |connection: &CaseWriteTx<'_>| {
        let validated = require_running(connection, execution, run).and_then(|current_job| {
            if current_job != *job {
                return Err(StructureRunServiceError::InvalidRequest);
            }
            if let Some(validate) = validate_intake {
                validate(connection.read())?;
            }
            Ok(observed.validate_publication(connection.read(), execution.cancel)?)
        });
        match validated {
            Ok(()) => Ok(()),
            Err(error) => {
                *publication_error.borrow_mut() = Some(error);
                Err(CatalogPublicationError::SourceChanged)
            }
        }
    };
    let events = execution.capabilities.import_events();
    let profiler = execution.capabilities.import_profiler();
    let result = build_native_catalog(NativeCatalogRequest {
        connection,
        case_id: execution.active_case_id,
        case_root: execution.case_root,
        source: observed.source(),
        job_id: job,
        import_config: config,
        input_policy: CatalogInputPolicy::Observe(observed.acquisition_id().clone()),
        cancel: execution.cancel,
        deadline_unix_ms: submission.resource_policy.deadline_unix_ms,
        max_workers: Some(import_workers(submission)),
        event_sink: events
            .as_deref()
            .map(|events| events as &dyn import_core::catalog::ImportEventSink),
        profiler: profiler.as_ref(),
        validate_publication: Some(&validate),
    });
    if let Some(error) = publication_error.borrow_mut().take() {
        return Err(error);
    }
    Ok(result?)
}

fn import_workers(submission: &StructureSubmission) -> usize {
    submission
        .import_options
        .as_ref()
        .and_then(|options| options.max_import_workers)
        .unwrap_or(submission.resource_policy.cpu)
        .min(submission.resource_policy.cpu) as usize
}

fn require_running(
    connection: &(impl CaseReadAccess + ?Sized),
    execution: &ObservationContext<'_>,
    run: &ValidatedRun,
) -> Result<JobId, StructureRunServiceError> {
    let definition = execution.definition;
    let submission = &run.submission;
    let owner = execution.owner;
    let runs = StructureRunRepo::new(connection);
    let current = runs.get(&owner.key)?.ok_or(RunRepoError::LostOwner)?;
    let attempt = runs
        .get_attempt(&owner.key, &owner.attempt_id)?
        .ok_or(RunRepoError::LostOwner)?;
    if current.registration.owner != *owner
        || current.state != RunState::Running
        || attempt.owner != *owner
        || attempt.state != RunState::Running
    {
        return Err(RunRepoError::LostOwner.into());
    }
    if owner.key.case_id != execution.active_case_id.0
        || submission.case_id != owner.key.case_id
        || run.record.registration.request.request_sha256 != definition.bootstrap.request_sha256
        || !submission.inputs.contains(&StructureInputRef::Intake {
            intake: definition.bootstrap.input.clone(),
        })
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    let key = definition.key()?;
    let activity = StructureActivityRepo::new(connection)
        .get(&owner.key.case_id, &owner.activity_run_id()?, &key)?
        .ok_or(RunRepoError::LostOwner)?;
    if activity.state != ActivityState::Running
        || activity.attempt_id != owner.attempt_id
        || activity.owner_id != owner.owner_id
        || activity.target_id != definition.input_subject_id
        || activity.definition_sha256 != definition.definition_digest()?
        || activity.input_capability_ids != definition.work.input_capability_versions
        || runs.dependencies(&owner.key, &key)? != definition.dependencies
    {
        return Err(RunRepoError::LostOwner.into());
    }
    let job = JobId(
        run.record
            .registration
            .job_id
            .clone()
            .ok_or(StructureRunServiceError::InvalidRequest)?,
    );
    if JobRepo::new(connection).find_by_id(&job)?.is_none() {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    Ok(job)
}

pub(super) fn target_failure(error: &StructureRunServiceError) -> Option<TargetFailure> {
    match error {
        StructureRunServiceError::Runtime(crate::structure_runtime::RuntimeError::Resources(
            crate::structure_runtime::run_resources::RunResourceError::Admission(resource),
        )) => match resource {
            source_kernel::resources::ResourceError::Busy => None,
            source_kernel::resources::ResourceError::Cancelled => Some(cancelled()),
            resource => crate::structure_runtime::classify_input_error(&resource.into_io()),
        },
        StructureRunServiceError::Bootstrap(StructureIntakeServiceError::Resource(
            source_kernel::resources::ResourceError::DeadlineExceeded,
        )) => Some(TargetFailure::DeadlineExceeded),
        StructureRunServiceError::Bootstrap(StructureIntakeServiceError::Input(failure)) => {
            Some(failure.clone())
        }
        StructureRunServiceError::Bootstrap(StructureIntakeServiceError::SourceCollision) => {
            Some(TargetFailure::Conflicted {
                reason: ConflictReason::MemberIdentity,
            })
        }
        StructureRunServiceError::Bootstrap(StructureIntakeServiceError::InvalidObservation) => {
            Some(changed())
        }
        StructureRunServiceError::Bootstrap(StructureIntakeServiceError::UnsupportedSource {
            ..
        }) => Some(unsupported()),
        StructureRunServiceError::Catalog(error) => match error {
            NativeCatalogError::SourceIdentity
            | NativeCatalogError::AcquisitionIdentity
            | NativeCatalogError::CatalogResultChanged => Some(changed()),
            NativeCatalogError::ObservationRequired | NativeCatalogError::DerivedSource => {
                Some(unsupported())
            }
            NativeCatalogError::Database(error) => database_failure(error),
            _ => causes(error),
        },
        StructureRunServiceError::Database(error)
        | StructureRunServiceError::Bootstrap(StructureIntakeServiceError::Database(error)) => {
            database_failure(error)
        }
        _ => causes(error),
    }
}

fn database_failure(error: &DbError) -> Option<TargetFailure> {
    match error {
        DbError::SourceDependencyLimit {
            resource,
            required,
            limit,
        } => Some(TargetFailure::ResourceLimit {
            resource: *resource,
            required: *required,
            limit: *limit,
        }),
        DbError::SourceRevisionChanged => Some(changed()),
        DbError::ReadCancelled => Some(cancelled()),
        DbError::ReadTimedOut => Some(TargetFailure::DeadlineExceeded),
        DbError::Io(error) => crate::structure_runtime::classify_input_error(error),
        _ => None,
    }
}

fn causes(mut error: &(dyn Error + 'static)) -> Option<TargetFailure> {
    if let Some(resource) = source_kernel::resources::ResourceError::find(error) {
        return match resource {
            source_kernel::resources::ResourceError::Busy => None,
            source_kernel::resources::ResourceError::Cancelled => Some(cancelled()),
            resource => crate::structure_runtime::classify_input_error(&resource.into_io()),
        };
    }
    loop {
        if let Some(failure) = error.downcast_ref::<DbError>().and_then(database_failure) {
            return Some(failure);
        }
        if let Some(error) = error.downcast_ref::<std::io::Error>() {
            return crate::structure_runtime::classify_input_error(error).map(
                |failure| match failure {
                    TargetFailure::Cancelled { .. } => cancelled(),
                    failure => failure,
                },
            );
        }
        if matches!(
            error.downcast_ref::<source_kernel::resources::ResourceError>(),
            Some(source_kernel::resources::ResourceError::Cancelled)
        ) || matches!(
            error.downcast_ref::<persistence_source::store::StorageError>(),
            Some(persistence_source::store::StorageError::Cancelled)
        ) {
            return Some(cancelled());
        }
        error = error.source()?;
    }
}

fn changed() -> TargetFailure {
    TargetFailure::Conflicted {
        reason: ConflictReason::InputChanged,
    }
}

fn cancelled() -> TargetFailure {
    TargetFailure::Cancelled {
        scope: CancellationScope::Source,
    }
}

fn unsupported() -> TargetFailure {
    TargetFailure::UnsupportedFeature {
        capability: CapabilityKind::AcquiredBytes,
    }
}
