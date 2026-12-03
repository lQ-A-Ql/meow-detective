use std::sync::Arc;

use domain::structure::{SourceCaptureRef, StructureAttemptRef};
use evidence_access::datasource_service::{FrozenCollectionSource, ImageCollectionPlan};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;
use source_kernel::source_runtime::verification::VerificationBatch;

use super::super::{
    ActivityDefinition, ActivityOutput, ActivityProof, ExecutionContext, NativeActivityResult,
    RuntimeError,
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
    let writer = persistence_sqlite::open_existing(&context.case_root.join("app.db"))?;
    context.require_running_activity(&writer, activity)?;
    let scope = super::probe::observation_scope(&writer, context.case_root, capture)?;
    let frozen = load_input(&writer, &input, activity, context)?;
    let (probe, observations) = observe(&frozen, &writer, context)?;
    let result = NativeObservationResult {
        kind: NativeObservationKind::Probe,
        capture: capture.clone(),
        inputs: vec![input],
        probe,
        observations,
        plans: vec![],
    };
    let proof = SnapshotAnalysisSession::acquire_for_scope(
        scope,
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
    .seal(&serde_json::to_value(&result).map_err(|_| RuntimeError::InvalidOutput)?)?;
    let capabilities =
        super::probe::expected_capabilities(&result, &activity.subject, &activity.scope_id)?;
    context.require_running_activity(&writer, activity)?;
    let output = ActivityOutput {
        proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
        capabilities,
        target_results: vec![],
        analysis: None,
        read_plan: None,
        native: Some(NativeActivityResult::Observation(result)),
    };
    operation.store(activity, &output, frozen, &writer)?;
    Ok(output)
}

fn observe(
    frozen: &FrozenCollectionSource,
    connection: &rusqlite::Connection,
    context: &ExecutionContext<'_>,
) -> Result<(serde_json::Value, Vec<domain::structure::NativeObservation>), RuntimeError> {
    let native = ImageCollectionPlan::probe_frozen(frozen.clone(), context.cancel)
        .map_err(super::validation::collection_error)?;
    let mut probe = super::probe::project_probe(&native);
    let metrics = frozen.read_metrics();
    probe["mappedReadMetrics"] = serde_json::json!({
        "storedReads": metrics.stored_reads, "storedBytes": metrics.stored_bytes,
        "decodedChunks": metrics.decoded_chunks, "decodedBytes": metrics.decoded_bytes,
    });
    probe["collectionInputIdentitySha256"] = frozen
        .identity_sha256()
        .map_err(super::validation::collection_error)?
        .into();
    probe["collectionInput"] =
        serde_json::to_value(frozen.identity()).map_err(|_| RuntimeError::InvalidOutput)?;
    let batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: context.owner.attempt_id.clone(),
        owner: context.owner.owner_id.clone(),
    }))?;
    if let Some(receipt) = frozen
        .verify_read_ranges(connection, context.case_root, &batch, context.cancel)
        .map_err(super::validation::collection_error)?
    {
        receipt.validate()?;
        probe["mappedReadReceipt"] =
            serde_json::to_value(receipt.receipt()).map_err(|_| RuntimeError::InvalidOutput)?;
    }
    Ok((probe, native.observations))
}

fn load_input(
    connection: &rusqlite::Connection,
    input: &NativeInputBinding,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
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
        }
        domain::DataSourceKind::MdRaid | domain::DataSourceKind::LvmLogicalVolume => {
            if !context.request.source_scope.contains(capture) {
                super::inputs::validate_proofs(std::slice::from_ref(input), activity, context)?;
            }
            FrozenCollectionSource::derived(connection, context.case_root, capture, context.cancel)
        }
        _ => return Err(RuntimeError::InvalidDefinition),
    }
    .map_err(super::validation::collection_error)?;
    Ok(frozen)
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
    connection: &rusqlite::Connection,
    root: &std::path::Path,
) -> Result<(), RuntimeError> {
    use evidence_access::source_runtime::collection_input::CollectionInput;
    let identity: CollectionInput = serde_json::from_value(result.probe["collectionInput"].clone())
        .map_err(|_| RuntimeError::InvalidOutput)?;
    identity
        .validate_revision(connection, &result.capture.source)
        .map_err(super::inputs::identity_error)?;
    if result.probe["collectionInputIdentitySha256"].as_str()
        != Some(
            identity
                .identity_sha256()
                .map_err(|_| RuntimeError::InvalidOutput)?
                .as_str(),
        )
    {
        return Err(RuntimeError::InvalidOutput);
    }
    if let CollectionInput::MappedVersion(input) = identity {
        let receipt: domain::structure::VerificationReceipt =
            serde_json::from_value(result.probe["mappedReadReceipt"].clone())
                .map_err(|_| RuntimeError::InvalidOutput)?;
        let scope = super::probe::observation_scope(connection, root, &result.capture)?;
        if receipt.source_revision != result.capture.source
            || receipt.target_fingerprint != input.version.mapping_sha256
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
