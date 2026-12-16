use std::sync::Arc;

use domain::{structure::StructureAttemptRef, CaseId, DataSourceId};
use import_core::catalog::build_unlocked_catalog;
use import_core::catalog::BitLockerCatalogError;
use import_core::catalog::BitLockerCatalogRequest;
use import_core::catalog::BitLockerCatalogSelection;
use source_kernel::source_runtime::SnapshotAnalysisSession;
use source_kernel::source_runtime::SourcePublicationLease;
use structure_runtime::structure_runtime::unlocked_catalog_error as catalog_error;
use structure_runtime::structure_runtime::ActivityDefinition;
use structure_runtime::structure_runtime::ActivityOutput;
use structure_runtime::structure_runtime::ActivityProof;
use structure_runtime::structure_runtime::CapabilityEntry;
use structure_runtime::structure_runtime::ExecutionContext;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::RuntimeError;
use structure_runtime::structure_runtime::UnlockedCatalogParameters;
use structure_runtime::structure_runtime::UnlockedCatalogResult;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_ROLE;

use super::super::{source::open_source_read_only, BitLockerServiceError};
use super::{operation::BitLockerCatalogOperation, preparation::validate_registered_input};

pub(super) fn execute(
    operation: &BitLockerCatalogOperation,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    let parameters = validate_activity(operation, activity, context)?;
    let mut writer =
        persistence_sqlite::CaseWriteSession::open_existing(&context.case_root.join("app.db"))?;
    context.require_running_activity(&writer, activity)?;
    let catalog = publish_catalog(
        operation,
        &parameters.selection,
        activity,
        context,
        &mut writer,
    )?;
    let output = seal_output(
        UnlockedCatalogResult {
            catalog,
            input: parameters.input,
        },
        activity,
        context,
    )?;
    context.require_running_activity(&writer, activity)?;
    Ok(output)
}

fn validate_activity(
    operation: &BitLockerCatalogOperation,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<UnlockedCatalogParameters, RuntimeError> {
    let parameters: UnlockedCatalogParameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let input = CapabilityEntry {
        capability: parameters.input.capability.clone(),
        scope_id: activity.scope_id.clone(),
        native_roles: std::collections::BTreeSet::from([UNLOCKED_CATALOG_ROLE.into()]),
    };
    if !operation
        .selections
        .values()
        .any(|selected| selected == &parameters.selection)
        || super::definition::definition(context.request, &parameters.selection, &input)?
            != *activity
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    Ok(parameters)
}

fn publish_catalog(
    operation: &BitLockerCatalogOperation,
    selection: &BitLockerCatalogSelection,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    writer: &mut persistence_sqlite::CaseWriteSession,
) -> Result<import_core::catalog::BitLockerCatalogResult, RuntimeError> {
    let capture = &selection.capture;
    let case = CaseId(capture.source.case_id.clone());
    let id = DataSourceId(capture.source.source_id.clone());
    let (preview, registry) = operation.readers.runtime()?;
    let _read = preview
        .begin_session(&case, &id)
        .map_err(|error| service_error(error.into()))?;
    let input = super::input::open(
        writer,
        context.case_root,
        capture,
        selection.partition_index,
        registry,
    )
    .map_err(service_error)?;
    if input.identity.selection() != *selection {
        return Err(catalog_error(BitLockerCatalogError::Identity));
    }
    let lease = SourcePublicationLease::acquire(&case.0, &id.0, input.source.reader_factory());
    let key = activity.key()?;
    build_unlocked_catalog(BitLockerCatalogRequest {
        connection: writer,
        case_root: context.case_root,
        source: &input.source.source,
        identity: &input.identity,
        plaintext: input.plaintext,
        input_lease: &lease,
        work_key: &key,
        cancel: context.cancel,
        deadline_unix_ms: context.request.resource_policy.deadline_unix_ms,
        validate_publication: &|connection| {
            context
                .require_running_activity(connection, activity)
                .map_err(owner_error)?;
            validate_registered_input(&input.source, &input.identity, registry)
                .map_err(publication_error)
        },
    })
    .map_err(catalog_error)
}

pub(super) fn restore(
    operation: &BitLockerCatalogOperation,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    let parameters = validate_activity(operation, activity, context)?;
    let Some(NativeActivityResult::UnlockedCatalog(result)) = &output.native else {
        return Err(RuntimeError::InvalidOutput);
    };
    if result.catalog.identity.selection() != parameters.selection {
        return Err(RuntimeError::InvalidOutput);
    }
    let (preview, registry) = operation.readers.runtime()?;
    let capture = &parameters.selection.capture;
    let case = CaseId(capture.source.case_id.clone());
    let id = DataSourceId(capture.source.source_id.clone());
    let _read = preview
        .begin_session(&case, &id)
        .map_err(|error| service_error(error.into()))?;
    let source = open_source_read_only(
        &context.connection,
        context.case_root,
        &capture.source,
        parameters.selection.partition_index,
    )
    .map_err(service_error)?;
    validate_registered_input(&source, &result.catalog.identity, registry).map_err(service_error)
}

fn seal_output(
    result: UnlockedCatalogResult,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    let payload = serde_json::to_value(&result).map_err(|_| RuntimeError::InvalidOutput)?;
    let required = serde_json::to_vec(&payload)
        .map_err(|_| RuntimeError::InvalidOutput)?
        .len() as u64;
    if required > context.request.resource_policy.page_bytes {
        return Err(RuntimeError::Target(
            domain::structure::TargetFailure::ResourceLimit {
                resource: domain::structure::ResourceKind::Bytes,
                required,
                limit: context.request.resource_policy.page_bytes,
            },
        ));
    }
    let proof = SnapshotAnalysisSession::acquire(
        context.case_root,
        &result.source_capture().source,
        activity
            .subject
            .identity()
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        activity.work.input_capability_versions.clone(),
        StructureAttemptRef {
            attempt_id: context.owner.attempt_id.clone(),
            owner: context.owner.owner_id.clone(),
        },
        activity.work.adapter_id.clone(),
        activity.work.policy_version.clone(),
    )?
    .seal(&payload)?;
    Ok(ActivityOutput {
        capabilities: vec![result.capability(&activity.scope_id, &proof)?],
        proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
        target_results: vec![],
        analysis: None,
        read_plan: None,
        native: Some(NativeActivityResult::UnlockedCatalog(Box::new(result))),
    })
}

fn owner_error(error: RuntimeError) -> BitLockerCatalogError {
    match error {
        RuntimeError::LostOwner => BitLockerCatalogError::LostOwner,
        RuntimeError::Database(error) => BitLockerCatalogError::Database(error),
        error => BitLockerCatalogError::Io(std::io::Error::other(error)),
    }
}

fn publication_error(error: BitLockerServiceError) -> BitLockerCatalogError {
    match error {
        BitLockerServiceError::CatalogUpdate(error) => error,
        BitLockerServiceError::Database(error) => BitLockerCatalogError::Database(error),
        BitLockerServiceError::InvalidWindow(error)
        | BitLockerServiceError::EvidenceOpen(error) => BitLockerCatalogError::Io(error),
        BitLockerServiceError::Runtime(
            evidence_access::bitlocker_runtime::BitLockerRuntimeError::Locked,
        ) => BitLockerCatalogError::DecryptionMaterial,
        error => BitLockerCatalogError::Io(std::io::Error::other(error)),
    }
}

fn service_error(error: BitLockerServiceError) -> RuntimeError {
    use domain::structure::{CapabilityKind, EvidenceRequirement, TargetFailure};
    match error {
        BitLockerServiceError::CatalogUpdate(error) => catalog_error(error),
        BitLockerServiceError::Database(error) => RuntimeError::Database(error),
        BitLockerServiceError::InvalidWindow(error)
        | BitLockerServiceError::EvidenceOpen(error)
        | BitLockerServiceError::PlaintextValidation(error) => {
            match structure_runtime::structure_runtime::classify_input_error(&error) {
                Some(failure) => RuntimeError::Target(failure),
                None => RuntimeError::Io(error),
            }
        }
        BitLockerServiceError::UnsupportedSourceKind { .. }
        | BitLockerServiceError::UnsupportedFilesystem(_) => {
            RuntimeError::Target(TargetFailure::UnsupportedFeature {
                capability: CapabilityKind::Namespace,
            })
        }
        BitLockerServiceError::Runtime(
            evidence_access::bitlocker_runtime::BitLockerRuntimeError::Locked,
        ) => RuntimeError::Target(TargetFailure::MissingEvidence {
            requirement: EvidenceRequirement::DecryptionMaterial,
        }),
        error => {
            let error = std::io::Error::other(error);
            match structure_runtime::structure_runtime::classify_input_error(&error) {
                Some(failure) => RuntimeError::Target(failure),
                None => RuntimeError::Io(error),
            }
        }
    }
}
