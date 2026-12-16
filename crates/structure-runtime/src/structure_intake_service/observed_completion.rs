use domain::{
    structure::{
        SourceCaptureRef, SourceRevisionContent, StructureBootstrapObservationReceipt,
        StructureBootstrapResult,
    },
    DataSourceId,
};
use persistence_source::repositories::source_meta_repo::SourceMetaRepo;
use persistence_sqlite::{
    repositories::{
        datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
        structure_intake_repo::StructureIntakeRepo,
    },
    CaseReadAccess,
};
use source_kernel::source_runtime::read_scope::SourceReadScope;

use super::{
    capture::snapshot_io, execution, observation::StructureIntakeObservation, persistence,
    registration, StructureIntakeExecution, StructureIntakeServiceError,
};

/// Complete with the exact capture returned by the native catalog's observation.
pub fn complete_structure_intake_observation(
    execution: StructureIntakeExecution<'_>,
    mut observed: StructureIntakeObservation,
    capture: &SourceCaptureRef,
) -> Result<StructureBootstrapResult, StructureIntakeServiceError> {
    execution::validate_execution(&execution)?;
    registration::validate_case_directory(&execution)?;
    observed.validate(&execution)?;
    observed.validate_capture(capture)?;
    execution::require_owner(&execution)?;
    registration::validate_source(&*execution.connection, &observed.locator)?;
    let content = current_content(&execution, &observed, capture)?;
    validate_native_publication(&execution, &observed, capture, &content)?;
    let receipt = StructureBootstrapObservationReceipt::new(
        observed.definition.clone(),
        capture.clone(),
        execution.owner_id.into(),
        content,
    )?;
    let scope =
        SourceReadScope::acquire(execution.case_root, &capture.source).map_err(snapshot_io)?;
    scope.with_source_fence(&mut observed.control, |session| {
        persistence::save_observation_receipt(session, &receipt)
    })?;
    let context = execution.context();
    scope.with_case_fence(execution.connection, |session| {
        session.with_immediate_tx(|transaction| {
            let execution = context.bind(transaction);
            evidence_core::reader::check_read_control(execution.cancel, execution.deadline_unix_ms)
                .map_err(super::capture::input_io)?;
            if let Some(validate) = execution.validate_publication {
                validate(execution.connection.read())?;
            }
            execution::require_owner(&execution)?;
            observed.validate(&execution)?;
            SourceRevisionRepo::new(&*execution.connection).require_current(&capture.source)?;
            StructureIntakeRepo::new(&*execution.connection).observe(
                &capture.source.case_id,
                &observed.definition.input.ticket_id,
                execution.owner_id,
                capture,
            )?;
            scope.validate_full().map_err(snapshot_io)
        })
    })?;
    Ok(StructureBootstrapResult::Observed {
        receipt: Box::new(receipt),
    })
}

fn current_content(
    execution: &StructureIntakeExecution<'_>,
    observed: &StructureIntakeObservation,
    capture: &SourceCaptureRef,
) -> Result<SourceRevisionContent, StructureIntakeServiceError> {
    let revision = SourceRevisionRepo::new(&*execution.connection);
    revision.require_current(&capture.source)?;
    let (reference, content) =
        revision.current(&capture.source.case_id, &capture.source.source_id)?;
    if reference != capture.source
        || content.acquisition_id != capture.acquisition_id
        || content
            != SourceRevisionContent::observed(
                capture.acquisition_id.clone(),
                content.logical_size,
                content.metadata_identity.clone(),
            )
        || observed
            .logical_size
            .is_some_and(|size| size != content.logical_size)
        || observed.logical_size.is_some()
            && observed.metadata_identity != content.metadata_identity
    {
        return Err(StructureIntakeServiceError::InvalidObservation);
    }
    Ok(content)
}

fn validate_native_publication(
    execution: &StructureIntakeExecution<'_>,
    observed: &StructureIntakeObservation,
    capture: &SourceCaptureRef,
    content: &SourceRevisionContent,
) -> Result<(), StructureIntakeServiceError> {
    let id = DataSourceId(capture.source.source_id.clone());
    let storage = DataSourceRepo::new(&*execution.connection)
        .find_storage(&id)?
        .ok_or(StructureIntakeServiceError::InvalidObservation)?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(StructureIntakeServiceError::InvalidObservation);
    }
    let native = persistence_source::runtime::open_source_read_only(execution.case_root, &id.0)
        .map_err(|_| StructureIntakeServiceError::InvalidObservation)?;
    let manifest = native
        .verified_catalog_manifest(&id.0, execution.cancel)
        .map_err(|_| StructureIntakeServiceError::InvalidObservation)?;
    if observed.logical_size.is_none()
        && content.metadata_identity.as_deref()
            != Some(format!("source-catalog:{}", manifest.immutable_data_digest).as_str())
    {
        return Err(StructureIntakeServiceError::InvalidObservation);
    }
    let json = SourceMetaRepo::new(&observed.control)
        .read("native-catalog:publication-result:v1")?
        .ok_or(StructureIntakeServiceError::InvalidObservation)?;
    let result: serde_json::Value = serde_json::from_str(&json)?;
    if result.get("capture") != Some(&serde_json::to_value(capture)?)
        || result.pointer("/publication/manifest") != Some(&serde_json::to_value(&manifest)?)
        || observed.logical_size.is_none()
            && result
                .pointer("/counts/totalBytes")
                .and_then(serde_json::Value::as_u64)
                != Some(content.logical_size)
    {
        return Err(StructureIntakeServiceError::InvalidObservation);
    }
    Ok(())
}
