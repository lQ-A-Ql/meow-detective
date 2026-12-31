use std::{collections::BTreeSet, sync::Arc};

use domain::structure::{
    canonical_blake3, ActivitySubject, CapabilityIntegrity, CapabilityKind, CapabilityRef,
};
use evidence_access::datasource_service::{
    FrozenCollectionSource, ImageCollectionCatalogSnapshot, ImageCollectionPlan,
    ImageFilesystemProbe,
};
use serde::Deserialize;
use source_kernel::source_runtime::SnapshotAnalysisProof;

use super::super::{
    frontier::CapabilityEntry, ActivityDefinition, ActivityProof, BindingContext, ExecutionContext,
    RuntimeError,
};
use super::{NativeInputBinding, NativeObservationKind, NativeObservationResult};

const PARENT_ROLE: &str = "native-catalog-parent:";

pub struct NativeCatalogProbeInput {
    pub probe: ImageFilesystemProbe,
    pub collection_plan: Option<Arc<ImageCollectionPlan>>,
    pub member_index: Option<usize>,
}

pub fn catalog_input_bindings(
    context: &BindingContext<'_>,
) -> Result<Vec<NativeInputBinding>, RuntimeError> {
    let mut inputs = Vec::new();
    for role in &context.changed.native_roles {
        let Some(id) = role.strip_prefix(PARENT_ROLE) else {
            continue;
        };
        let entry = context
            .capabilities
            .get(id)?
            .ok_or(RuntimeError::InvalidDefinition)?;
        let capture = context
            .source_capture_for_view(&entry.capability.view_id)?
            .ok_or(RuntimeError::InvalidDefinition)?;
        if entry.scope_id != context.changed.scope_id
            || capture.source.revision != entry.capability.revision
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        inputs.push(NativeInputBinding {
            capture: capture.clone(),
            capability: entry.capability.clone(),
        });
    }
    Ok(inputs)
}

pub fn load_catalog_probe(
    input: &NativeInputBinding,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<Option<NativeCatalogProbeInput>, RuntimeError> {
    let Some(proof) = context.input_proofs.get(&input.capability.id) else {
        return Ok(None);
    };
    let ActivityProof::Snapshot(proof) = proof.as_ref() else {
        return Ok(None);
    };
    if !matches!(
        proof.receipt().verifier_id.as_str(),
        "native-probe-physical" | "native-probe-derived" | "native-collection"
    ) {
        return Ok(None);
    }
    let result = read_observation(proof, context)?;
    let expected = match result.kind {
        NativeObservationKind::Probe => {
            let subject = ActivitySubject::Source {
                capture: result.capture.clone(),
            };
            super::probe::expected_capabilities(&result, &subject, &activity.scope_id)?
        }
        NativeObservationKind::Collection => collection_candidates(&result, &activity.scope_id)?,
    };
    if !expected
        .iter()
        .any(|entry| entry.capability == input.capability)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    result.validate_stored(&context.connection, context.case_root, context.cancel)?;
    let (probe, collection_plan, member_index) = match result.kind {
        NativeObservationKind::Probe => (
            ImageFilesystemProbe::deserialize(&result.probe["nativeProbe"])
                .map_err(|_| RuntimeError::InvalidOutput)?,
            None,
            None,
        ),
        NativeObservationKind::Collection => {
            super::inputs::validate_proofs(&result.inputs, activity, context)?;
            let snapshot = result.collection_snapshot()?;
            let index = result
                .inputs
                .iter()
                .position(|member| member.capture == input.capture)
                .ok_or(RuntimeError::InvalidOutput)?;
            let probe = snapshot
                .probes
                .get(index)
                .ok_or(RuntimeError::InvalidOutput)?
                .clone();
            let inputs = frozen_inputs(&snapshot, &result.inputs, context)?;
            (
                probe,
                Some(Arc::new(
                    ImageCollectionPlan::restore_catalog_snapshot(snapshot, inputs, context.cancel)
                        .map_err(super::validation::collection_error)?,
                )),
                Some(index),
            )
        }
    };
    Ok(Some(NativeCatalogProbeInput {
        probe,
        collection_plan,
        member_index,
    }))
}

fn read_observation(
    proof: &SnapshotAnalysisProof,
    context: &ExecutionContext<'_>,
) -> Result<NativeObservationResult, RuntimeError> {
    proof
        .validate()
        .map_err(super::super::proof_state::classify)?;
    let source = &proof.receipt().source_revision;
    let kind = persistence_sqlite::repositories::DataSourceRepo::new(&context.connection)
        .source_kind(&domain::DataSourceId(source.source_id.clone()))?;
    let stored = persistence_source::analysis_results::read_analysis_result_with_scope(
        context.case_root,
        source,
        &proof.receipt().id,
        if matches!(
            kind,
            domain::DataSourceKind::Raw | domain::DataSourceKind::E01
        ) {
            persistence_source::analysis_results::AnalysisResultScope::VerifiedPhysical
        } else {
            persistence_source::analysis_results::AnalysisResultScope::PublishedGeneration
        },
    )?;
    if stored.receipt != *proof.receipt() {
        return Err(RuntimeError::InvalidOutput);
    }
    serde_json::from_value(stored.output).map_err(|_| RuntimeError::InvalidOutput)
}

fn frozen_inputs(
    snapshot: &ImageCollectionCatalogSnapshot,
    inputs: &[NativeInputBinding],
    context: &ExecutionContext<'_>,
) -> Result<Vec<FrozenCollectionSource>, RuntimeError> {
    let mut frozen = Vec::with_capacity(inputs.len());
    for (index, (source, input)) in snapshot.sources.iter().zip(inputs).enumerate() {
        frozen.push(
            if matches!(
                source.source_kind,
                domain::DataSourceKind::Raw | domain::DataSourceKind::E01
            ) {
                FrozenCollectionSource::registered(
                    &context.connection,
                    context.case_root,
                    &input.capture,
                    context.cancel,
                )
            } else if matches!(
                source.source_kind,
                domain::DataSourceKind::CephRbd | domain::DataSourceKind::NestedRange
            ) {
                FrozenCollectionSource::virtual_disk(
                    &context.connection,
                    context.case_root,
                    &input.capture,
                    context.cancel,
                )
            } else {
                FrozenCollectionSource::restore_derived(
                    &context.connection,
                    context.case_root,
                    &input.capture,
                    snapshot
                        .content_manifests
                        .get(index)
                        .ok_or(RuntimeError::InvalidOutput)?,
                    context.cancel,
                )
            }
            .map_err(super::validation::collection_error)?,
        );
    }
    Ok(frozen)
}

pub(super) fn collection_candidates(
    result: &NativeObservationResult,
    scope: &str,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let snapshot = result.collection_snapshot()?;
    let witness_blake3 = canonical_blake3("native-collection-catalog-probe-v1", result)?;
    let mut entries = Vec::new();
    for (index, (source, probe)) in snapshot.sources.iter().zip(&snapshot.probes).enumerate() {
        let physical = matches!(
            source.source_kind,
            domain::DataSourceKind::Raw | domain::DataSourceKind::E01
        );
        let role = if probe.is_exclusively_bluestore_probe() {
            super::BLUESTORE_CANDIDATE_ROLE
        } else if physical && probe.candidates.is_empty() && probe.unsupported_volumes.is_empty() {
            super::FILESYSTEM_CANDIDATE_ROLE
        } else {
            continue;
        };
        let input = result
            .inputs
            .get(index)
            .ok_or(RuntimeError::InvalidOutput)?;
        let subject = ActivitySubject::Source {
            capture: input.capture.clone(),
        };
        let mut roles = BTreeSet::from([role.into()]);
        roles.extend(
            result
                .inputs
                .iter()
                .map(|input| format!("{PARENT_ROLE}{}", input.capability.id)),
        );
        entries.push(CapabilityEntry {
            capability: CapabilityRef::new(
                subject
                    .identity()
                    .map_err(|_| RuntimeError::InvalidOutput)?,
                input.capability.view_id.clone(),
                if physical {
                    CapabilityKind::AcquiredBytes
                } else {
                    CapabilityKind::BlockRange
                },
                input.capture.source.revision,
                CapabilityIntegrity::NativeVerified {
                    verifier_id: "native-collection".into(),
                    witness_digest: witness_blake3.clone(),
                },
                input.capability.coverage.clone(),
            )
            .map_err(|_| RuntimeError::InvalidOutput)?,
            scope_id: scope.into(),
            native_roles: roles,
        });
    }
    Ok(entries)
}
