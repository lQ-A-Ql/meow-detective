use domain::{
    structure::{
        BootstrapLogicalIdentity, BootstrapPhysicalIdentity, ByteRangeSet, DigestVerification,
        SourceCaptureRef, SourceRevisionContent, StructureBootstrapReceipt,
    },
    DataSourceHashStatus, DataSourceId,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    structure_intake_repo::StructureIntakeRepo,
};
use source_kernel::source_runtime::lease::SourcePublicationLease;

use super::{
    capture::{check_cancel, CapturedIntake},
    locator::IntakeLocator,
    persistence, registration, StructureIntakeExecution, StructureIntakeServiceError,
};

pub(super) fn complete(
    execution: &StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
    control: &rusqlite::Connection,
    captured: CapturedIntake,
) -> Result<StructureBootstrapReceipt, StructureIntakeServiceError> {
    check_cancel(execution.cancel)?;
    locator.validate_metadata_snapshot()?;
    let (capture, lease) = bind_revision(execution, locator, &captured)?;
    evidence_access::source_runtime::content::persist_registered_content(
        control,
        &capture.source,
        &captured.content,
    )?;
    let (binding, manifest) =
        persistence_source::detail::read_physical_content(control, &capture.source)?;
    if serde_json::from_slice::<evidence_access::source_runtime::content::SourceContent>(&manifest)?
        != captured.content
        || binding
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
    let receipt = StructureBootstrapReceipt::new(
        locator.definition.clone(),
        capture,
        execution.owner_id.into(),
        BootstrapLogicalIdentity {
            logical_size: captured.content.logical_size,
            logical_sha256: captured.content.logical_sha256,
            verified_ranges: ByteRangeSet::full(captured.content.logical_size)
                .map_err(|_| StructureIntakeServiceError::IncompleteResult)?,
        },
        BootstrapPhysicalIdentity {
            metadata_identity: locator.snapshot.metadata_identity(),
            content_manifest_sha256: binding.manifest_sha256,
            members: captured.members,
        },
    )?;
    lease.validate().map_err(super::capture::snapshot_io)?;
    locator.validate_metadata_snapshot()?;
    {
        let _fence = lease.fence_connection(control);
        persistence::save_receipt(control, &receipt)?;
    }
    publish(execution, locator, &receipt, &lease)?;
    Ok(receipt)
}

fn bind_revision(
    execution: &StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
    captured: &CapturedIntake,
) -> Result<(SourceCaptureRef, SourcePublicationLease), StructureIntakeServiceError> {
    let input = &locator.definition.input;
    let mut content = SourceRevisionContent::captured(
        input.acquisition_id.clone(),
        captured.content.logical_size,
        Some(locator.snapshot.metadata_identity()),
        captured.content.logical_sha256.clone(),
    );
    if captured.members.len() == 1 {
        content.container_sha256 = Some(captured.members[0].sha256.clone());
        content.container_sha256_status = DigestVerification::Verified;
    } else {
        content.container_sha256 = None;
        content.container_sha256_status = DigestVerification::Missing;
    }
    locator.validate_metadata_snapshot()?;
    locator.validate_factory_snapshot(&captured.factory)?;
    let transaction = rusqlite::Transaction::new_unchecked(
        execution.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    super::execution::require_owner(execution)?;
    registration::validate_source(execution.connection, locator)?;
    if registration::revision_baseline(execution.connection, locator)? != captured.revision_baseline
        || captured
            .revision_baseline
            .as_ref()
            .is_some_and(|(_, known)| known != &content)
    {
        return Err(super::capture::input_changed());
    }
    let source = SourceRevisionRepo::new(execution.connection).bind(
        &input.case_id,
        &input.source_id,
        &content,
        false,
    )?;
    DataSourceRepo::new(execution.connection).update_source_hash(
        &DataSourceId(input.source_id.clone()),
        content.container_sha256.as_deref(),
        if content.container_sha256.is_some() {
            DataSourceHashStatus::Hashed
        } else {
            DataSourceHashStatus::Unavailable
        },
    )?;
    let capture = SourceCaptureRef::new(source, input.acquisition_id.clone())
        .map_err(|_| StructureIntakeServiceError::IncompleteResult)?;
    let lease =
        SourcePublicationLease::acquire(&input.case_id, &input.source_id, captured.factory.clone());
    let _fence = lease.fence_connection(execution.connection);
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok((capture, lease))
}

fn publish(
    execution: &StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
    receipt: &StructureBootstrapReceipt,
    lease: &SourcePublicationLease,
) -> Result<(), StructureIntakeServiceError> {
    locator.validate_metadata_snapshot()?;
    lease.validate().map_err(super::capture::snapshot_io)?;
    let _fence = lease.fence_connection(execution.connection);
    let transaction = rusqlite::Transaction::new_unchecked(
        execution.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    check_cancel(execution.cancel)?;
    super::execution::require_owner(execution)?;
    registration::validate_source(execution.connection, locator)?;
    let source = &receipt.capture.source;
    let (current, content) = SourceRevisionRepo::new(execution.connection)
        .current(&source.case_id, &source.source_id)?;
    if current != *source
        || content.acquisition_id != receipt.capture.acquisition_id
        || content.logical_size != receipt.logical.logical_size
        || content.logical_sha256.as_deref() != Some(receipt.logical.logical_sha256.as_str())
        || content.metadata_identity.as_deref() != Some(receipt.physical.metadata_identity.as_str())
    {
        return Err(super::capture::input_changed());
    }
    StructureIntakeRepo::new(execution.connection).freeze(
        &source.case_id,
        &locator.definition.input.ticket_id,
        execution.owner_id,
        &receipt.capture,
    )?;
    DataSourceRepo::new(execution.connection).update_import_state(
        &DataSourceId(source.source_id.clone()),
        "frozen",
        None,
    )?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
