use std::{cell::RefCell, error::Error};

use domain::{
    structure::{
        ActivityState, BootstrapActivityDefinition, CancellationScope, CapabilityKind,
        ConflictReason, RunState, SourceCaptureRef, StructureBootstrapResult, StructureInputRef,
        StructureSubmission, TargetFailure,
    },
    JobId,
};
use import_core::{
    import_precheck::ImportSourceConfig,
    native_catalog_service::{
        build_native_catalog, published_catalog_result, CatalogBuildResult, CatalogInputPolicy,
        NativeCatalogError, NativeCatalogRequest,
    },
};
use persistence_sqlite::{
    repositories::{
        datasource_repo::DataSourceRepo,
        job_repo::JobRepo,
        source_revision_repo::SourceRevisionRepo,
        structure_activity_repo::StructureActivityRepo,
        structure_intake_repo::{StructureIntakeRepo, StructureIntakeState},
        structure_run_repo::{RunRepoError, StructureRunRepo},
    },
    DbError,
};

use crate::structure_intake_service::{
    begin_structure_intake_observation, complete_structure_intake_observation,
    execute_structure_intake, fail_structure_intake_observation, StructureIntakeExecution,
    StructureIntakeObservation, StructureIntakeServiceError,
};

use super::{StructureRunExecution, StructureRunServiceError, ValidatedRun};

pub(super) fn execute(
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
    run: &ValidatedRun,
    intake_execution: StructureIntakeExecution<'_>,
) -> Result<StructureBootstrapResult, StructureRunServiceError> {
    if !definition.bootstrap.source_kind.requires_observation() {
        return Ok(execute_structure_intake(intake_execution)?);
    }
    let input = &definition.bootstrap.input;
    let intake = StructureIntakeRepo::new(execution.connection)
        .find(&input.case_id, &input.ticket_id)?
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    if intake.state != StructureIntakeState::Pending {
        return Ok(execute_structure_intake(intake_execution)?);
    }
    if intake_execution.definition != &definition.bootstrap
        || intake_execution.owner_id != execution.owner.owner_id
        || intake_execution.active_case_id != execution.active_case_id
        || intake_execution.case_root != execution.case_root
        || intake_execution.connection.path() != execution.connection.path()
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    let job = require_running(execution.connection, execution, definition, run)?;
    let result = observe(execution, definition, run, intake_execution, &job);
    match result {
        Ok(result) => Ok(result),
        Err(error) => {
            let Some(failure) = target_failure(&error) else {
                return Err(error);
            };
            require_running(execution.connection, execution, definition, run)?;
            Ok(fail_structure_intake_observation(
                intake_execution,
                failure,
            )?)
        }
    }
}

fn observe(
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
    run: &ValidatedRun,
    intake_execution: StructureIntakeExecution<'_>,
    job: &JobId,
) -> Result<StructureBootstrapResult, StructureRunServiceError> {
    let observed = begin_structure_intake_observation(intake_execution)?;
    let catalog = catalog(
        execution,
        definition,
        run,
        &observed,
        job,
        intake_execution.validate_publication,
    )?;
    require_running(execution.connection, execution, definition, run)?;
    Ok(complete_structure_intake_observation(
        intake_execution,
        observed,
        &catalog.capture,
    )?)
}

fn catalog(
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
    run: &ValidatedRun,
    observed: &StructureIntakeObservation,
    job: &JobId,
    validate_intake: Option<&crate::structure_intake_service::IntakePublicationGuard<'_>>,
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
    let storage = DataSourceRepo::new(execution.connection)
        .find_storage(&source.id)?
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    if settings.source_kind != source.kind
        || settings.platform.as_storage_str() != storage.platform
        || settings.profile != storage.profile
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    if matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        let (reference, content) = SourceRevisionRepo::new(execution.connection)
            .current(&submission.case_id, &source.id.0)?;
        let capture = SourceCaptureRef::new(reference, content.acquisition_id)
            .map_err(|_| StructureRunServiceError::InvalidRequest)?;
        let result = published_catalog_result(
            execution.connection,
            execution.case_root,
            &capture,
            execution.cancel,
        )?;
        if capture.acquisition_id != *observed.acquisition_id()
            || result.publication.attempt_id != job.0
        {
            return Err(NativeCatalogError::CatalogResultChanged.into());
        }
        observed.validate_publication(execution.connection, execution.cancel)?;
        return Ok(result);
    }
    let config = super::production_registry::import_config(source, settings)?;
    build_catalog(
        execution,
        definition,
        run,
        observed,
        job,
        config,
        validate_intake,
    )
}

fn build_catalog(
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
    run: &ValidatedRun,
    observed: &StructureIntakeObservation,
    job: &JobId,
    config: ImportSourceConfig,
    validate_intake: Option<&crate::structure_intake_service::IntakePublicationGuard<'_>>,
) -> Result<CatalogBuildResult, StructureRunServiceError> {
    let submission = &run.submission;
    let publication_error = RefCell::new(None);
    let validate = |connection: &rusqlite::Connection| {
        let validated =
            require_running(connection, execution, definition, run).and_then(|current_job| {
                if current_job != *job {
                    return Err(StructureRunServiceError::InvalidRequest);
                }
                if let Some(validate) = validate_intake {
                    validate(connection)?;
                }
                Ok(observed.validate_publication(connection, execution.cancel)?)
            });
        match validated {
            Ok(()) => Ok(()),
            Err(error) => {
                *publication_error.borrow_mut() = Some(error);
                Err(transport::CommandError::internal(
                    "Bootstrap publication authorization changed",
                ))
            }
        }
    };
    let events = execution.capabilities.import_events();
    let profiler = execution.capabilities.import_profiler();
    let result = build_native_catalog(NativeCatalogRequest {
        connection: execution.connection,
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
            .map(|events| events as &dyn import_core::import_pipeline::ImportEventSink),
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
    connection: &rusqlite::Connection,
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
    run: &ValidatedRun,
) -> Result<JobId, StructureRunServiceError> {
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
            source_kernel::resource_budget::ResourceError::Busy => None,
            source_kernel::resource_budget::ResourceError::Cancelled => Some(cancelled()),
            resource => crate::structure_runtime::classify_input_error(&resource.into_io()),
        },
        StructureRunServiceError::Bootstrap(StructureIntakeServiceError::Resource(
            source_kernel::resource_budget::ResourceError::DeadlineExceeded,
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
            NativeCatalogError::Operation(error) => {
                match crate::structure_runtime::native_catalog::catalog_error(
                    NativeCatalogError::Operation(error.clone()),
                ) {
                    crate::structure_runtime::RuntimeError::Target(failure) => Some(failure),
                    _ => None,
                }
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
    if let Some(resource) = source_kernel::resource_budget::ResourceError::find(error) {
        return match resource {
            source_kernel::resource_budget::ResourceError::Busy => None,
            source_kernel::resource_budget::ResourceError::Cancelled => Some(cancelled()),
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
            error.downcast_ref::<source_kernel::resource_budget::ResourceError>(),
            Some(source_kernel::resource_budget::ResourceError::Cancelled)
        ) || matches!(
            error.downcast_ref::<persistence_source::fjall::FjallStorageError>(),
            Some(persistence_source::fjall::FjallStorageError::Cancelled)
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
