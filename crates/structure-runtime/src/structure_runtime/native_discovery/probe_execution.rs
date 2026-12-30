use domain::structure::{SourceCaptureRef, StructureAttemptRef};
use evidence_access::datasource_service::FrozenCollectionSource;
use evidence_access::datasource_service::ImageCollectionPlan;
use evidence_access::source_runtime::CollectionInput;
use persistence_sqlite::repositories::DataSourceRepo;
use source_kernel::source_runtime::VerificationBatch;

use super::super::{
    ActivityDefinition, ActivityOutput, ExecutionContext, NativeActivityResult, RuntimeError,
};
use super::{
    probe::ProbeOperation, NativeInputBinding, NativeObservationKind, NativeObservationResult,
};

pub(super) fn execute(
    operation: &ProbeOperation,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    let input: NativeInputBinding = serde_json::from_value(activity.parameters["input"].clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let capture = &input.capture;
    if activity.subject.source() != Some(capture) {
        return Err(RuntimeError::InvalidDefinition);
    }
    super::validation::bindings(
        std::slice::from_ref(&input),
        &activity.work.input_capability_versions,
    )?;
    let connection = &context.connection;
    context.require_running_activity(connection, activity)?;
    let scope = super::probe::observation_scope(connection, context.case_root, capture)?;
    let frozen = load_input(connection, &input, activity, context, &scope)?;
    let (mut probe, observations, probed) = observe(&frozen, connection, context)?;
    if matches!(frozen.identity().base(), CollectionInput::Virtual(_)) {
        probe["catalogRegistered"] = true.into();
    }
    if probe["catalogContent"] == "bluestore_metadata"
        && frozen.identity().windows().is_empty()
        && context.request.adapter_hints.contains("native-ceph-source")
    {
        let published = import_core::catalog::published_catalog_result(
            connection,
            context.case_root,
            capture,
            context.cancel,
        )
        .map_err(super::validation::native_error)?;
        if published.content != import_core::catalog::CatalogContent::BlueStoreInventory {
            return Err(super::validation::conflict());
        }
        probe["publishedInventory"] = published.publication.manifest.immutable_data_digest.into();
    }
    let result = NativeObservationResult {
        kind: NativeObservationKind::Probe,
        capture: capture.clone(),
        inputs: vec![input],
        probe,
        observations,
        plans: vec![],
    };
    let output =
        context.native_snapshot(activity, scope, NativeActivityResult::Observation(result))?;
    context.require_running_activity(connection, activity)?;
    operation.store(activity, &output, frozen, Some(probed))?;
    Ok(output)
}

fn observe(
    frozen: &FrozenCollectionSource,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    context: &ExecutionContext<'_>,
) -> Result<
    (
        serde_json::Value,
        Vec<domain::structure::NativeObservation>,
        evidence_access::datasource_service::ProbedCollectionSource,
    ),
    RuntimeError,
> {
    let native = ImageCollectionPlan::probe_frozen(frozen.clone(), context.cancel)
        .map_err(super::validation::collection_error)?;
    let mut probe = super::probe::project_probe(&native);
    probe["readRanges"] = serde_json::to_value(
        frozen
            .read_ranges()
            .map_err(super::validation::collection_error)?,
    )?;
    let metrics = frozen.read_metrics();
    probe["mappedReadMetrics"] = serde_json::json!({
        "storedReads": metrics.stored_reads, "storedBytes": metrics.stored_bytes,
        "decodedChunks": metrics.decoded_chunks, "decodedBytes": metrics.decoded_bytes,
    });
    probe["collectionInputIdentityBlake3"] = frozen
        .identity_blake3()
        .map_err(super::validation::collection_error)?
        .into();
    probe["collectionInput"] = serde_json::to_value(frozen.identity())?;
    if matches!(frozen.identity().base(), CollectionInput::MappedVersion(_)) {
        let batch = VerificationBatch::new(Some(StructureAttemptRef {
            attempt_id: context.owner.attempt_id.clone(),
            owner: context.owner.owner_id.clone(),
        }))?;
        if let Some(receipt) = frozen
            .verify_read_ranges(connection, context.case_root, &batch, context.cancel)
            .map_err(super::validation::collection_error)?
        {
            receipt.validate()?;
            probe["mappedReadReceipt"] = serde_json::to_value(receipt.receipt())?;
        }
    }
    Ok((probe, native.observations, native.probed))
}

fn load_input(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    input: &NativeInputBinding,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    scope: &source_kernel::source_runtime::SourceReadScope,
) -> Result<FrozenCollectionSource, RuntimeError> {
    let capture = &input.capture;
    let kind = DataSourceRepo::new(connection)
        .source_kind(&domain::DataSourceId(capture.source.source_id.clone()))?;
    let frozen = match kind {
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01 => {
            require_root_or_proof(capture, context)?;
            FrozenCollectionSource::registered(
                connection,
                context.case_root,
                capture,
                context.cancel,
            )
            .and_then(|frozen| frozen.with_read_tracking(scope.clone(), context.cancel))
        }
        domain::DataSourceKind::MdRaid
        | domain::DataSourceKind::LvmLogicalVolume
        | domain::DataSourceKind::CephRbd
        | domain::DataSourceKind::NestedRange => {
            if !context.request.source_scope.contains(capture) {
                super::inputs::validate_proofs(std::slice::from_ref(input), activity, context)?;
            }
            if matches!(
                kind,
                domain::DataSourceKind::CephRbd | domain::DataSourceKind::NestedRange
            ) {
                FrozenCollectionSource::virtual_disk(
                    connection,
                    context.case_root,
                    capture,
                    context.cancel,
                )
                .and_then(|frozen| frozen.with_read_tracking(scope.clone(), context.cancel))
            } else {
                FrozenCollectionSource::derived(
                    connection,
                    context.case_root,
                    capture,
                    context.cancel,
                )
            }
        }
        _ => return Err(RuntimeError::InvalidDefinition),
    }
    .map_err(super::validation::collection_error)?;
    restrict(frozen, context, capture)
}

pub(super) fn restrict(
    frozen: FrozenCollectionSource,
    context: &ExecutionContext<'_>,
    capture: &SourceCaptureRef,
) -> Result<FrozenCollectionSource, RuntimeError> {
    match context
        .request
        .version_selection
        .storage()
        .and_then(|selection| selection.windows.get(&capture.source.source_id))
    {
        Some(windows) => frozen
            .restrict(windows)
            .map_err(super::validation::collection_error),
        None => Ok(frozen),
    }
}

fn require_root_or_proof(
    capture: &SourceCaptureRef,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    if !context.request.source_scope.contains(capture)
        && !context
            .input_proofs
            .values()
            .any(|proof| proof.source_revision() == &capture.source)
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    Ok(())
}

pub(super) fn validate_input_result(
    result: &NativeObservationResult,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
) -> Result<(), RuntimeError> {
    let identity: CollectionInput =
        serde_json::from_value(result.probe["collectionInput"].clone())?;
    identity
        .validate_revision(connection, &result.capture.source)
        .map_err(super::inputs::identity_error)?;
    let ranges: Option<domain::structure::ByteRangeSet> =
        serde_json::from_value(result.probe["readRanges"].clone())?;
    if ranges.as_ref().is_some_and(|ranges| {
        ranges.target_size() != identity.logical_size()
            || ranges
                .ranges()
                .iter()
                .any(|range| !identity.permits(*range))
    }) {
        return Err(RuntimeError::InvalidOutput);
    }
    if result.probe["collectionInputIdentityBlake3"].as_str()
        != Some(
            identity
                .identity_blake3()
                .map_err(|_| RuntimeError::InvalidOutput)?
                .as_str(),
        )
    {
        return Err(RuntimeError::InvalidOutput);
    }
    if let CollectionInput::MappedVersion(input) = identity.base() {
        let receipt: domain::structure::VerificationReceipt =
            serde_json::from_value(result.probe["mappedReadReceipt"].clone())?;
        let scope = super::probe::observation_scope(connection, root, &result.capture)?;
        if receipt.source_revision != result.capture.source
            || receipt.target_fingerprint != input.version.mapping_digest
            || receipt.dependency_revisions != input.dependency_revisions
            || receipt.scope_fingerprint != scope.fingerprint()
            || receipt.generation_identity != scope.generation_identity()
            || receipt.bytes_verified != receipt.ranges.covered_bytes()
            || receipt.ranges.target_size() != input.logical_size
            || receipt.verification != domain::structure::ReadVerification::ContentDigest
            || receipt.expected_sha256.is_some()
        {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    Ok(())
}
