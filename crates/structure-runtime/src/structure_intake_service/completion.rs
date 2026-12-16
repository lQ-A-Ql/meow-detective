use domain::{
    structure::{SourceCaptureRef, SourceRevisionContent, StructureBootstrapObservationReceipt},
    DataSourceId,
};
use persistence_source::SourceWriteSession;
use persistence_sqlite::{
    repositories::{
        datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
        structure_intake_repo::StructureIntakeRepo,
    },
    CaseReadAccess,
};
use source_kernel::source_runtime::lease::SourcePublicationLease;

use super::{
    capture::CapturedIntake, locator::IntakeLocator, persistence, registration,
    StructureIntakeExecution, StructureIntakeServiceError,
};

pub(super) fn complete(
    execution: &mut StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
    control: &mut SourceWriteSession,
    captured: CapturedIntake,
) -> Result<StructureBootstrapObservationReceipt, StructureIntakeServiceError> {
    evidence_core::reader::check_read_control(execution.cancel, execution.deadline_unix_ms)
        .map_err(super::capture::input_io)?;
    locator.validate_metadata_snapshot()?;
    let (capture, lease) = bind_revision(execution, locator, &captured)?;
    evidence_access::source_runtime::content::persist_registered_content(
        control,
        &capture.source,
        &captured.content,
    )?;
    let physical = persistence_source::repositories::physical_content_repo::read_physical_content(
        control,
        &capture.source,
    )?;
    if serde_json::from_slice::<evidence_access::source_runtime::content::SourceContent>(
        &physical.manifest,
    )? != captured.content
        || physical
            .binding
            .backing_paths
            .iter()
            .map(std::path::PathBuf::as_path)
            .collect::<std::collections::BTreeSet<_>>()
            != locator
                .snapshot
                .paths()
                .collect::<std::collections::BTreeSet<_>>()
    {
        return Err(super::capture::input_changed());
    }
    let receipt = StructureBootstrapObservationReceipt::new(
        locator.definition.clone(),
        capture,
        execution.owner_id.into(),
        SourceRevisionContent::observed(
            locator.definition.input.acquisition_id.clone(),
            captured.content.logical_size,
            Some(captured.content.metadata_identity()),
        ),
    )?;
    lease.validate().map_err(super::capture::snapshot_io)?;
    locator.validate_metadata_snapshot()?;
    lease.with_source_fence(control, |session| {
        persistence::save_observation_receipt(session, &receipt)
    })?;
    publish(execution, locator, &receipt, &lease)?;
    Ok(receipt)
}

fn bind_revision(
    execution: &mut StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
    captured: &CapturedIntake,
) -> Result<(SourceCaptureRef, SourcePublicationLease), StructureIntakeServiceError> {
    let input = &locator.definition.input;
    let content = SourceRevisionContent::observed(
        input.acquisition_id.clone(),
        captured.content.logical_size,
        Some(locator.snapshot.metadata_identity()),
    );
    locator.validate_metadata_snapshot()?;
    locator.validate_factory_snapshot(&captured.factory)?;
    let context = execution.context();
    let publication = std::sync::Arc::new(std::sync::Mutex::new(None::<SourcePublicationLease>));
    let commit_publication = publication.clone();
    execution.connection.with_commit_fence(
        move || {
            commit_publication
                .lock()
                .ok()
                .and_then(|lease| lease.as_ref().map(|lease| lease.validate().is_ok()))
                != Some(true)
        },
        |session| {
            session.with_immediate_tx(|transaction| {
                let execution = context.bind(transaction);
                super::execution::require_owner(&execution)?;
                registration::validate_source(&*execution.connection, locator)?;
                if registration::revision_baseline(&*execution.connection, locator)?
                    != captured.revision_baseline
                    || captured
                        .revision_baseline
                        .as_ref()
                        .is_some_and(|(_, known)| known != &content)
                {
                    return Err(super::capture::input_changed());
                }
                let source = SourceRevisionRepo::new(&*execution.connection).bind(
                    &input.case_id,
                    &input.source_id,
                    &content,
                    false,
                )?;
                let capture = SourceCaptureRef::new(source, input.acquisition_id.clone())
                    .map_err(|_| StructureIntakeServiceError::IncompleteResult)?;
                let lease = SourcePublicationLease::acquire(
                    &input.case_id,
                    &input.source_id,
                    captured.factory.clone(),
                );
                *publication.lock().map_err(|_| {
                    persistence_sqlite::DbError::System(
                        "intake publication fence lock failed".into(),
                    )
                })? = Some(lease.clone());
                Ok((capture, lease))
            })
        },
    )
}

fn publish(
    execution: &mut StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
    receipt: &StructureBootstrapObservationReceipt,
    lease: &SourcePublicationLease,
) -> Result<(), StructureIntakeServiceError> {
    locator.validate_metadata_snapshot()?;
    lease.validate().map_err(super::capture::snapshot_io)?;
    let context = execution.context();
    lease.with_case_fence(execution.connection, |session| {
        session.with_immediate_tx(|transaction| {
            let execution = context.bind(transaction);
            evidence_core::reader::check_read_control(execution.cancel, execution.deadline_unix_ms)
                .map_err(super::capture::input_io)?;
            if let Some(validate) = execution.validate_publication {
                validate(execution.connection.read())?;
            }
            super::execution::require_owner(&execution)?;
            registration::validate_source(&*execution.connection, locator)?;
            let source = &receipt.capture.source;
            let (current, content) = SourceRevisionRepo::new(&*execution.connection)
                .current(&source.case_id, &source.source_id)?;
            if current != *source
                || content.acquisition_id != receipt.capture.acquisition_id
                || content != receipt.content
            {
                return Err(super::capture::input_changed());
            }
            StructureIntakeRepo::new(&*execution.connection).observe(
                &source.case_id,
                &locator.definition.input.ticket_id,
                execution.owner_id,
                &receipt.capture,
            )?;
            DataSourceRepo::new(&*execution.connection).update_import_state(
                &DataSourceId(source.source_id.clone()),
                "frozen",
                None,
            )?;
            Ok(())
        })
    })
}
