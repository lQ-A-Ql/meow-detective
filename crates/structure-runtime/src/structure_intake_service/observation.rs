#[cfg(feature = "android")]
use evidence_access::structure_access as inspection;
use std::{path::PathBuf, sync::atomic::AtomicBool};

use domain::{
    structure::{SourceCaptureRef, StructureBootstrapDefinition, StructureBootstrapSourceKind},
    DataSource, DataSourceId,
};
use evidence_core::SharedReaderFactory;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;

use super::{
    capture::{check_cancel, input_io, snapshot_io},
    execution,
    locator::IntakeLocator,
    registration, StructureIntakeExecution, StructureIntakeServiceError,
};

pub struct StructureIntakeObservation {
    pub(super) definition: StructureBootstrapDefinition,
    pub(super) owner_id: String,
    pub(super) case_root: PathBuf,
    pub(super) locator: IntakeLocator,
    pub(super) control: persistence_source::SourceWriteSession,
    pub(super) logical_size: Option<u64>,
    pub(super) metadata_identity: Option<String>,
    pub(super) factory: Option<SharedReaderFactory>,
    source: DataSource,
}

impl StructureIntakeObservation {
    pub fn source(&self) -> &DataSource {
        &self.source
    }

    pub fn acquisition_id(&self) -> &domain::structure::AcquisitionId {
        &self.definition.input.acquisition_id
    }

    /// Recheck the intake owner and native input inside the catalog publication transaction.
    pub fn validate_publication(
        &self,
        mut connection: persistence_sqlite::CaseReadView<'_>,
        cancel: &AtomicBool,
    ) -> Result<(), StructureIntakeServiceError> {
        let case = domain::CaseId(self.definition.input.case_id.clone());
        let execution = StructureIntakeExecution {
            connection: &mut connection,
            case_root: &self.case_root,
            active_case_id: &case,
            definition: &self.definition,
            owner_id: &self.owner_id,
            cancel,
            deadline_unix_ms: None,
            validate_publication: None,
        };
        registration::validate_case_directory(&execution)?;
        execution::require_owner(&execution)?;
        registration::validate_source(&*execution.connection, &self.locator)?;
        self.validate(&execution)
    }

    pub(super) fn validate<S: persistence_sqlite::CaseReadAccess + ?Sized>(
        &self,
        execution: &StructureIntakeExecution<'_, S>,
    ) -> Result<(), StructureIntakeServiceError> {
        if self.definition != *execution.definition
            || self.owner_id != execution.owner_id
            || self.case_root != execution.case_root.canonicalize().map_err(input_io)?
        {
            return Err(StructureIntakeServiceError::InvalidAuthorization);
        }
        self.locator.validate_metadata_snapshot()?;
        if let Some(nested) = &self.locator.nested {
            nested
                .factory(&*execution.connection, execution.case_root, &self.locator)?
                .validate_snapshot()
                .map_err(snapshot_io)?;
        }
        if let Some(factory) = &self.factory {
            factory.validate_snapshot().map_err(snapshot_io)?;
        }
        check_cancel(execution.cancel)
    }

    pub(super) fn validate_capture(
        &self,
        capture: &SourceCaptureRef,
    ) -> Result<(), StructureIntakeServiceError> {
        capture
            .validate()
            .map_err(|_| StructureIntakeServiceError::InvalidObservation)?;
        let input = &self.definition.input;
        if capture.source.case_id != input.case_id
            || capture.source.source_id != input.source_id
            || capture.acquisition_id != input.acquisition_id
        {
            return Err(StructureIntakeServiceError::InvalidAuthorization);
        }
        Ok(())
    }
}

/// Register the authorized native source before the caller executes CatalogInputPolicy::Observe.
pub fn begin_structure_intake_observation(
    mut execution: StructureIntakeExecution<'_>,
) -> Result<StructureIntakeObservation, StructureIntakeServiceError> {
    execution::validate_execution(&execution)?;
    registration::validate_case_directory(&execution)?;
    let (record, locator) = execution::authorized_record(&execution)?;
    if !locator.definition.source_kind.requires_observation() {
        return Err(StructureIntakeServiceError::InvalidObservation);
    }
    if record.state != StructureIntakeState::Pending {
        return Err(StructureIntakeServiceError::IncompleteResult);
    }
    let input = &locator.definition.input;
    if !StructureIntakeRepo::new(&*execution.connection).claim(
        &input.case_id,
        &input.ticket_id,
        execution.owner_id,
    )? {
        return Err(StructureIntakeServiceError::LostOwner);
    }
    check_cancel(execution.cancel)?;
    locator.validate_metadata_snapshot()?;
    let factory = observation_factory(&execution, &locator)?;
    let (logical_size, metadata_identity) =
        observe_input(&locator, factory.as_ref(), execution.cancel)?;
    let control = registration::open(&mut execution, &locator)?;
    let source = persistence_sqlite::repositories::DataSourceRepo::new(&*execution.connection)
        .find_by_id(
            execution.active_case_id,
            &DataSourceId(input.source_id.clone()),
        )?
        .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
    let observed = StructureIntakeObservation {
        definition: execution.definition.clone(),
        owner_id: execution.owner_id.into(),
        case_root: execution.case_root.canonicalize().map_err(input_io)?,
        source,
        locator,
        control,
        logical_size,
        metadata_identity,
        factory,
    };
    observed.validate(&execution)?;
    Ok(observed)
}

pub fn fail_structure_intake_observation(
    execution: StructureIntakeExecution<'_>,
    failure: domain::structure::TargetFailure,
) -> Result<domain::structure::StructureBootstrapResult, StructureIntakeServiceError> {
    execution::validate_execution(&execution)?;
    registration::validate_case_directory(&execution)?;
    execution::record_input_failure(&execution, StructureIntakeServiceError::Input(failure))
}

fn observation_factory(
    execution: &StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
) -> Result<Option<SharedReaderFactory>, StructureIntakeServiceError> {
    match locator.definition.source_kind {
        StructureBootstrapSourceKind::LocalDisk => {
            evidence_access::source_runtime::open_factory_with_cancel(
                &locator.source_path,
                &domain::DataSourceKind::LocalDisk,
                execution.cancel,
            )
            .map(Some)
            .map_err(input_io)
        }
        StructureBootstrapSourceKind::NestedRange => {
            let nested = locator
                .nested
                .as_ref()
                .ok_or(StructureIntakeServiceError::InvalidLocator)?;
            nested
                .factory(&*execution.connection, execution.case_root, locator)
                .map(Some)
        }
        _ => Ok(None),
    }
}

fn observe_input(
    locator: &IntakeLocator,
    factory: Option<&SharedReaderFactory>,
    cancel: &AtomicBool,
) -> Result<(Option<u64>, Option<String>), StructureIntakeServiceError> {
    if let Some(factory) = factory {
        let reader = factory.open_reader_with_cancel(cancel).map_err(input_io)?;
        if reader.info().size != factory.logical_size() {
            return Err(super::capture::input_changed());
        }
        factory.validate_snapshot().map_err(snapshot_io)?;
        return Ok((
            Some(reader.info().size),
            factory.metadata_identity().map(str::to_owned),
        ));
    }
    #[cfg(feature = "android")]
    if locator.definition.source_kind == StructureBootstrapSourceKind::AndroidSparse {
        let size = inspection::sparse_logical_size(&locator.source_path).map_err(sparse_error)?;
        check_cancel(cancel)?;
        return Ok((Some(size), Some(locator.snapshot.metadata_identity())));
    }
    #[cfg(not(feature = "android"))]
    if locator.definition.source_kind == StructureBootstrapSourceKind::AndroidSparse {
        return Err(StructureIntakeServiceError::UnsupportedSource {
            kind: locator.definition.source_kind,
        });
    }
    Ok((None, None))
}

#[cfg(feature = "android")]
fn sparse_error(error: inspection::SparseImageError) -> StructureIntakeServiceError {
    match error {
        inspection::SparseImageError::Io(error) => input_io(error),
        inspection::SparseImageError::MetadataLimit { required, limit } => {
            source_kernel::resources::ResourceError::Limit {
                resource: domain::structure::ResourceKind::Bytes,
                required,
                limit,
            }
            .into()
        }
        _ => {
            StructureIntakeServiceError::Input(domain::structure::TargetFailure::CorruptMetadata {
                reason: domain::structure::MetadataFailure::InvalidStructure,
            })
        }
    }
}
